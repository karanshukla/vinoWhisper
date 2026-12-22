import argparse
import collections
import json
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from collections.abc import Callable, Iterator
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path
from typing import IO, Protocol

import numpy as np
import requests

from . import audio, bundle, config, distro, session, speakers, summary, vad
from .client import TranscriptionClient
from .dictate import clean
from .integrity import sha256_and_size
from .paragraphs import PARAGRAPH_SILENCE_S, ParagraphBreaker
from .version import VERSION

FRAME_SAMPLES = config.SAMPLE_RATE_HZ // 10
_FRAME_BYTES = FRAME_SAMPLES * audio.BYTES_PER_SAMPLE
_PAUSE_FRAMES = max(1, round(config.SEGMENT_PAUSE_S * 10))
_PAD_FRAMES = max(1, round(config.TRIM_PAD_S * 10))
# Both pads come off the gap the transcript sees between two pieces.
_NOT_SPEECH_SCALE = 1e-4
_BREAK_FRAMES = round((PARAGRAPH_SILENCE_S + 2 * config.TRIM_PAD_S) * 10)
_HALF_FRAME_S = FRAME_SAMPLES / config.SAMPLE_RATE_HZ / 2
_EMPTY = np.zeros(0, dtype=np.float32)

PIECE_ATTEMPTS = 3
PIECE_RETRY_PAUSE_S = 2.0

FFMPEG = "ffmpeg"
GSTREAMER = "gst-launch-1.0"

SPEAKER_STAGE = "speakers"
SPEAKER_PROGRESS_EVERY_S = 10.0


class TranscribeError(Exception):
    pass


class _Client(Protocol):
    heard_language: str

    def wait_ready(self) -> dict: ...
    def transcribe(
        self, samples: np.ndarray, background: bool = False
    ) -> tuple[str, float | None]: ...


@dataclass(frozen=True)
class Piece:
    start_s: float
    end_s: float
    samples: np.ndarray
    speaker: int | None = None


def decoder_argv(path: Path, which: Callable[[str], str | None] = shutil.which) -> list[str] | None:
    if which(FFMPEG):
        return [
            FFMPEG, "-nostdin", "-v", "error",
            # file: so a name with a colon is never read as a protocol.
            "-i", f"file:{path}",
            "-map", "0:a:0", "-vn", "-sn", "-dn",
            "-ac", "1", "-ar", str(config.SAMPLE_RATE_HZ), "-f", "f32le", "-",
        ]  # fmt: skip
    if which(GSTREAMER):
        caps = f"audio/x-raw,format=F32LE,channels=1,rate={config.SAMPLE_RATE_HZ}"
        return [
            GSTREAMER, "-q", "filesrc", f"location={path}",
            "!", "decodebin", "!", "audioconvert", "!", "audioresample",
            "!", caps, "!", "fdsink", "fd=1",
        ]  # fmt: skip
    return None


def no_decoder_message(path: Path) -> str:
    lines = [
        f"{path.name} needs ffmpeg or GStreamer to decode, and neither is installed "
        f"(only 16-bit {config.SAMPLE_RATE_HZ} Hz WAV files are read without them)",
        *distro.remediation(distro.MEDIA_DECODER).lines(),
    ]
    return "\n".join(lines)


def probe_duration_s(path: Path, which: Callable[[str], str | None] = shutil.which) -> float | None:
    if not which("ffprobe"):
        return _wav_duration_s(path)
    try:
        result = subprocess.run(
            [
                "ffprobe",
                "-v",
                "error",
                "-show_entries",
                "format=duration",
                "-of",
                "default=nw=1:nk=1",
                f"file:{path}",
            ],  # fmt: skip
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        seconds = float(result.stdout.strip())
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return None
    return seconds if seconds > 0 else None


def _wav_duration_s(path: Path) -> float | None:
    import wave

    try:
        with wave.open(str(path), "rb") as handle:
            return handle.getnframes() / handle.getframerate()
    except (OSError, EOFError, wave.Error, ZeroDivisionError):
        return None


def _wav_frames(path: Path) -> Iterator[np.ndarray]:
    import wave

    try:
        handle = wave.open(str(path), "rb")  # noqa: SIM115
    except (OSError, EOFError, wave.Error) as exc:
        raise TranscribeError(no_decoder_message(path)) from exc
    with handle:
        channels = handle.getnchannels()
        if handle.getframerate() != config.SAMPLE_RATE_HZ or handle.getsampwidth() != 2:
            raise TranscribeError(no_decoder_message(path))
        while True:
            raw = handle.readframes(FRAME_SAMPLES)
            if not raw:
                return
            pcm = np.frombuffer(raw, dtype="<i2").astype(np.float32) / 32768.0
            yield pcm.reshape(-1, channels).mean(axis=1) if channels > 1 else pcm


def _piped_frames(path: Path, argv: list[str]) -> Iterator[np.ndarray]:
    with tempfile.TemporaryFile() as errors:
        try:
            process = subprocess.Popen(
                argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=errors
            )
        except OSError as exc:
            raise TranscribeError(f"could not run {argv[0]}: {exc}") from exc
        stdout: IO[bytes] = process.stdout  # type: ignore[assignment]
        try:
            while True:
                raw = stdout.read(_FRAME_BYTES)
                usable = len(raw) - len(raw) % audio.BYTES_PER_SAMPLE
                if usable:
                    yield np.frombuffer(raw[:usable], dtype="<f4").astype(np.float32)
                if len(raw) < _FRAME_BYTES:
                    break
            status = process.wait()
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
            stdout.close()
        if status != 0:
            errors.seek(0)
            said = errors.read().decode("utf-8", "replace").strip().splitlines()
            # gst-launch's first ERROR line has the cause; ffmpeg's last line does.
            named = [line.rsplit(": ", 1)[-1] for line in said if line.startswith("ERROR: from")]
            reason = (named or said[-1:] or [f"{argv[0]} exited with status {status}"])[0]
            raise TranscribeError(f"could not decode {path.name}: {reason}")


def frames(path: Path, which: Callable[[str], str | None] = shutil.which) -> Iterator[np.ndarray]:
    argv = decoder_argv(path, which)
    if argv is None:
        return _wav_frames(path)
    return _piped_frames(path, argv)


# Pieces of at most max_s, each cut at the quietest pause past min_s and wherever the speaker
# changes: no overlap, no stitching.
class Segmenter:
    def __init__(
        self,
        min_s: float = config.FILE_PIECE_MIN_S,
        max_s: float = config.MAX_WINDOW_S,
        speech: Callable[[np.ndarray], float] | None = None,
        say: Callable[[str], None] = lambda line: None,
        turns: list[speakers.Turn] | None = None,
    ) -> None:
        self.limit(min_s, max_s)
        self._turns = collections.deque(turns or [])
        self._speaker: int | None = None
        self._speech = speech
        self._say = say
        self._frames: list[np.ndarray] = []
        self._levels: list[float] = []
        self._held = 0
        self._start = 0
        self._quiet_run = 0

    def limit(self, min_s: float, max_s: float) -> None:
        self._max_frames = int(max_s * 10)
        self._min_frames = min(int(min_s * 10), self._max_frames)

    def add(self, chunk: np.ndarray) -> list[Piece]:
        out = self._change_speaker()
        level = audio.rms(chunk)
        # A dog or bells between two talks is loud, and still nobody speaking (#180). Scaled,
        # not zeroed: a tie at zero cuts at the earliest pause and makes pieces short.
        if self._not_speech(chunk):
            level *= _NOT_SPEECH_SCALE
        self._frames.append(chunk)
        self._levels.append(level)
        self._held += chunk.size
        self._quiet_run = 0 if level >= config.SILENCE_RMS_THRESHOLD else self._quiet_run + 1
        # A pause that starts a paragraph ends the piece, so the transcript sees it between two.
        if _BREAK_FRAMES <= self._quiet_run < len(self._levels):
            out.append(self._take(len(self._frames)))
        while self._held >= self._max_frames * FRAME_SAMPLES and len(self._frames) > 1:
            out.append(self._take(self._cut_index()))
        return out

    def _change_speaker(self) -> list[Piece]:
        out: list[Piece] = []
        now_s = (self._start + self._held) / config.SAMPLE_RATE_HZ
        while self._turns and self._turns[0].start_s <= now_s + _HALF_FRAME_S:
            speaker = self._turns.popleft().speaker
            if self._frames and speaker != self._speaker:
                out.append(self._take(len(self._frames)))
            self._speaker = speaker
        return out

    def _not_speech(self, chunk: np.ndarray) -> bool:
        if self._speech is None:
            return False
        try:
            return self._speech(chunk) < vad.SPEECH_PROBABILITY
        except Exception as exc:  # noqa: BLE001 — the file still imports, breaking on silence
            self._speech = None
            reason = (str(exc).strip().splitlines() or [type(exc).__name__])[0]
            at_s = (self._start + self._held) / config.SAMPLE_RATE_HZ
            self._say(
                f"the speech detector stopped at {_clock(at_s)} "
                f"({reason}); the rest of this file breaks paragraphs on silence only"
            )
            return False

    def finish(self) -> list[Piece]:
        out: list[Piece] = []
        while self._held >= self._max_frames * FRAME_SAMPLES and len(self._frames) > 1:
            out.append(self._take(self._cut_index()))
        if self._frames:
            out.append(self._take(len(self._frames)))
        return out

    def _cut_index(self) -> int:
        # No further than the limit: it may have shrunk under a buffer already longer.
        levels = self._levels[: self._max_frames]
        last = len(levels) - _PAUSE_FRAMES
        first = min(self._min_frames, last)
        best, best_level = len(levels), float("inf")
        for index in range(first, last + 1):
            level = sum(levels[index : index + _PAUSE_FRAMES])
            if level < best_level:
                best, best_level = index + (_PAUSE_FRAMES + 1) // 2, level
        return max(1, min(best, len(levels) - 1))

    def _take(self, count: int) -> Piece:
        head, self._frames = self._frames[:count], self._frames[count:]
        levels, self._levels = self._levels[:count], self._levels[count:]
        taken = sum(frame.size for frame in head)
        start, self._start = self._start, self._start + taken
        self._held -= taken
        rate = config.SAMPLE_RATE_HZ
        loud = [i for i, level in enumerate(levels) if level >= config.SILENCE_RMS_THRESHOLD]
        if not loud:
            return Piece(start / rate, (start + taken) / rate, _EMPTY, self._speaker)
        first = max(0, loud[0] - _PAD_FRAMES)
        last = min(len(head), loud[-1] + 1 + _PAD_FRAMES)
        skipped = sum(frame.size for frame in head[:first])
        kept = np.concatenate(head[first:last])
        begin = start + skipped
        return Piece(begin / rate, (begin + kept.size) / rate, kept, self._speaker)


@dataclass
class _Paragraph:
    at_s: float
    speaker: int | None
    words: list[str]


class Transcript:
    def __init__(self, started: datetime, source: str, device: str) -> None:
        self._header = session.transcript_header(started, source, device)
        self._paragraphs: list[_Paragraph] = []
        self._breaker = ParagraphBreaker()
        self._quiet_from_s = 0.0
        self.words = 0

    def piece(self, piece: Piece, words: list[str]) -> None:
        if not words:
            return
        self._breaker.silence(piece.start_s - self._quiet_from_s)
        if self._paragraphs and piece.speaker != self._paragraphs[-1].speaker:
            self._breaker.silence(PARAGRAPH_SILENCE_S)
        self._quiet_from_s = piece.end_s
        span = piece.end_s - piece.start_s
        for index, word in enumerate(words):
            if self._breaker.word(word) or not self._paragraphs:
                # No word times: a break inside a piece is stamped by its place among the words.
                at_s = piece.start_s + span * index / len(words)
                self._paragraphs.append(_Paragraph(at_s, piece.speaker, []))
            self._paragraphs[-1].words.append(word)
            self.words += 1

    def speakers(self) -> list[int]:
        heard = (p.speaker for p in self._paragraphs if p.speaker is not None)
        return list(dict.fromkeys(heard))

    # (pinned by `test_transcribe.py::test_one_speaker_is_not_labelled`,
    # `test_transcribe.py::test_two_speakers_are_numbered_in_the_order_they_speak`)
    def text(self) -> str:
        order = self.speakers()
        labels = {who: speakers.label(n) for n, who in enumerate(order, 1)}
        if len(order) < 2:
            labels = {}
        return (
            self._header
            + "\n\n".join(
                session.stamp(p.at_s)
                + (labels.get(p.speaker, "") if p.speaker is not None else "")
                + " ".join(p.words)
                for p in self._paragraphs
            )
            + "\n"
        )


def model_id_for(health: dict) -> str:
    return config.served_model_id(
        str(health.get("model") or ""),
        str(health.get("language") or ""),
        str(health.get("task") or ""),
    )


def check_server(health: dict, model: str | None, language: str | None, task: str | None) -> None:
    running = {
        "model": str(health.get("model") or config.DEFAULT_MODEL),
        "language": str(health.get("language") or config.DEFAULT_LANGUAGE),
        "task": str(health.get("task") or config.DEFAULT_TASK),
    }
    asked = {"model": model, "language": language, "task": task}
    differing = [
        f"--{name} {value}" for name, value in asked.items() if value not in (None, running[name])
    ]
    if not differing:
        return
    now = f"{running['model']}, {running['language']}, {running['task']}"
    raise TranscribeError(
        f"the server is running {now}, not {' '.join(differing)}; it holds one speech model "
        "at a time.\n"
        "  switch it under Settings → Speech (or `vinowhisper-setup --language … --model …`), "
        "then run this again"
    )


def _same_speech(health: dict, now: dict) -> bool:
    return all(health.get(key) == now.get(key) for key in ("model", "language", "task"))


# A long import should survive the server restarting or one request failing.
def _decode_piece(client: _Client, samples: np.ndarray, health: dict) -> str:
    for attempt in range(PIECE_ATTEMPTS):
        try:
            return client.transcribe(samples, background=True)[0]
        except requests.RequestException as exc:
            if attempt == PIECE_ATTEMPTS - 1:
                if isinstance(exc, requests.HTTPError):
                    raise TranscribeError(
                        f"the server failed on a piece {PIECE_ATTEMPTS} times ({exc}); "
                        "nothing was saved\n"
                        f"  {config.SERVER_LOG} has the reason"
                    ) from exc
                raise
            time.sleep(PIECE_RETRY_PAUSE_S)
            # Blocks while a restarted server loads its model.
            if not _same_speech(health, client.wait_ready()):
                raise TranscribeError(
                    "the server's speech model or language changed during the import; "
                    "nothing was saved\n"
                    "  run it again to transcribe the whole file one way"
                ) from exc
    raise AssertionError("unreachable")


# Shorter pieces while captions or dictation are in use, so neither waits long behind one.
def _pace(segmenter: Segmenter, client: _Client) -> None:
    try:
        busy = bool(client.wait_ready().get("live_active"))
    except requests.RequestException:
        return
    if busy:
        segmenter.limit(config.FILE_PIECE_BUSY_MIN_S, config.FILE_PIECE_BUSY_MAX_S)
    else:
        segmenter.limit(config.FILE_PIECE_MIN_S, config.MAX_WINDOW_S)


def _free_bundle_path(directory: Path, started: datetime) -> Path:
    stem = started.strftime("%Y-%m-%d-%H%M%S")
    path = directory / f"{stem}{bundle.SUFFIX}"
    count = 1
    while path.exists() or path.with_suffix(".txt").exists():
        count += 1
        path = directory / f"{stem}-{count}{bundle.SUFFIX}"
    return path


def _warn(line: str) -> None:
    print(f"[vinowhisper] WARNING: {line}", file=sys.stderr, flush=True)


UNKNOWN_DEVICE = "?"


def _announce_ready(
    emit: Callable[[dict], None], health: dict, device: str, warnings: list[str], notes: list[str]
) -> None:
    emit(
        {
            "event": "Ready",
            "device": device,
            "degraded": bool(health.get("degraded", False)),
            "warnings": warnings + notes,
        }
    )
    # A record of its own for the sessions window, which shows these and not Ready's.
    for note in notes:
        emit({"event": "Warning", "message": note})


def _most_heard(words_per_language: collections.Counter[str]) -> str | None:
    return words_per_language.most_common(1)[0][0] if words_per_language else None


def transcribe_file(
    path: Path,
    client: _Client,
    emit: Callable[[dict], None],
    *,
    directory: Path | None = None,
    model: str | None = None,
    language: str | None = None,
    task: str | None = None,
    now: Callable[[], datetime] = datetime.now,
    which: Callable[[str], str | None] = shutil.which,
    speech: Callable[[np.ndarray], float] | None = None,
    detector: Callable[[Callable[[str], None]], Callable[[np.ndarray], float] | None] | None = None,
    finder: Callable[[Callable[[str], None]], speakers.SpeakerFinder | None] | None = None,
    warn: Callable[[str], None] = _warn,
) -> Path:
    if not path.is_file():
        raise TranscribeError(f"{path} is not a file")
    health = client.wait_ready()
    check_server(health, model, language, task)
    device = str(health.get("device", UNKNOWN_DEVICE))
    warnings = [str(warning) for warning in health.get("warnings", [])]
    # After the checks: its first run downloads, which a mistyped path must not start.
    notes: list[str] = []
    if speech is None and detector is not None:
        speech = detector(notes.append)
    voices = finder(notes.append) if finder is not None else None
    _announce_ready(emit, health, device, warnings, notes)

    def warn_midway(line: str) -> None:
        warn(line)
        emit({"event": "Warning", "message": line})

    started = now().astimezone()
    # Before the decode: the file may be moved or deleted while a long one runs.
    digest, size = sha256_and_size(path)
    duration_s = probe_duration_s(path, which)
    name = " ".join(path.name.split())
    transcript = Transcript(started, name, device)
    working_since = time.monotonic()
    turns: list[speakers.Turn] = []
    if voices is not None:
        turns = _find_turns(path, which, voices, warn_midway, duration_s, emit)
    segmenter = Segmenter(speech=speech, say=warn_midway, turns=turns)
    if health.get("live_active"):
        segmenter.limit(config.FILE_PIECE_BUSY_MIN_S, config.FILE_PIECE_BUSY_MAX_S)
    heard: collections.Counter[str] = collections.Counter()

    def decode(pieces: list[Piece]) -> None:
        for piece in pieces:
            if piece.samples.size:
                samples, _ = audio.normalize(piece.samples, config.TARGET_RMS, config.MAX_GAIN)
                text = _decode_piece(client, samples, health)
                words = clean(text).split()
                if client.heard_language:
                    heard[client.heard_language] += len(words)
                transcript.piece(piece, words)
                _pace(segmenter, client)
            elapsed_s = time.monotonic() - working_since
            emit(progress_record(piece.end_s, duration_s, elapsed_s, transcript.words))

    total = 0
    for frame in frames(path, which):
        total += frame.size
        decode(segmenter.add(frame))
    decode(segmenter.finish())

    nothing = nothing_to_save(path.name, total, transcript.words)
    if nothing is not None:
        raise TranscribeError(nothing)

    attestation = bundle.new_attestation(
        started,
        int(total / config.SAMPLE_RATE_HZ),
        name,
        str(health.get("language") or "") or None,
        str(health.get("task") or "") or None,
        None if device == UNKNOWN_DEVICE else device,
        model_id_for(health),
        file={"name": path.name, "sha256": digest, "bytes": size},
        heard_language=_most_heard(heard),
        speakers=len(transcript.speakers()) or None,
    )
    target = _free_bundle_path(directory or config.TRANSCRIPT_DIR, started)
    bundle.write(bundle.Bundle(target, transcript.text(), attestation))
    emit(done_record(target, transcript.words, total, time.monotonic() - working_since))
    return target


# A pass of its own: who is who is only known once every voice has been heard.
def _find_turns(
    path: Path,
    which: Callable[[str], str | None],
    finder: speakers.SpeakerFinder,
    warn: Callable[[str], None],
    duration_s: float | None,
    emit: Callable[[dict], None],
) -> list[speakers.Turn]:
    since = time.monotonic()
    position = 0
    reported_s = 0.0
    try:
        for frame in frames(path, which):
            finder.add(frame)
            position += frame.size
            at_s = position / config.SAMPLE_RATE_HZ
            if at_s - reported_s >= SPEAKER_PROGRESS_EVERY_S:
                reported_s = at_s
                record = progress_record(at_s, duration_s, time.monotonic() - since, 0)
                emit({**record, "stage": SPEAKER_STAGE})
        return finder.finish()
    except TranscribeError:
        raise
    except Exception as exc:  # noqa: BLE001 — the file still imports, without labels
        reason = (str(exc).strip().splitlines() or [type(exc).__name__])[0]
        warn(f"could not tell the speakers apart ({reason}); they are not labelled")
        return []


def progress_record(
    position_s: float, duration_s: float | None, elapsed_s: float, words: int
) -> dict:
    return {
        "event": "Progress",
        "position_s": round(position_s, 1),
        "duration_s": None if duration_s is None else round(duration_s, 1),
        "elapsed_s": round(elapsed_s, 1),
        "words": words,
    }


def done_record(target: Path, words: int, samples: int, elapsed_s: float) -> dict:
    return {
        "event": "Done",
        "path": str(target),
        "words": words,
        "audio_s": round(samples / config.SAMPLE_RATE_HZ, 1),
        "elapsed_s": round(elapsed_s, 1),
    }


def nothing_to_save(name: str, samples: int, words: int) -> str | None:
    if samples == 0:
        return f"{name} has no audio in it"
    if words == 0:
        return f"no speech found in {name}; nothing was saved"
    return None


def _clock(seconds: float) -> str:
    whole = int(seconds)
    if whole >= 3600:
        return f"{whole // 3600}:{whole % 3600 // 60:02d}:{whole % 60:02d}"
    return f"{whole // 60}:{whole % 60:02d}"


class _Human:
    def __init__(self, stream: IO[str]) -> None:
        self._stream = stream
        self._tty = stream.isatty()
        self._last_line_at = 0.0

    def __call__(self, record: dict) -> None:
        event = record["event"]
        if event == "Ready":
            print(f"[vinowhisper] transcribing on {record['device']}", file=self._stream)
            for warning in record["warnings"]:
                print(f"[vinowhisper] WARNING: {warning}", file=self._stream)
        elif event == "Progress":
            self._progress(record)
        elif event == "Done":
            if self._tty:
                print(file=self._stream)
            speed = record["audio_s"] / record["elapsed_s"] if record["elapsed_s"] else 0.0
            print(
                f"[vinowhisper] {_clock(record['audio_s'])} of audio, {record['words']} words, "
                f"in {_clock(record['elapsed_s'])} ({speed:.1f}x real time)",
                file=self._stream,
            )

    def _progress(self, record: dict) -> None:
        total = record["duration_s"]
        text = _clock(record["position_s"])
        if record.get("stage") == SPEAKER_STAGE:
            text = f"finding speakers: {text}"
        if total:
            share = min(100, int(100 * record["position_s"] / total))
            text = f"{text} / {_clock(total)} ({share}%)"
        if self._tty:
            print(f"\r[vinowhisper] {text}  ", end="", file=self._stream, flush=True)
        elif time.monotonic() - self._last_line_at >= 10:
            self._last_line_at = time.monotonic()
            print(f"[vinowhisper] {text}", file=self._stream, flush=True)


def _json_lines(record: dict) -> None:
    print(json.dumps(record), flush=True)


def _interrupt(signum: int, frame: object) -> None:
    raise KeyboardInterrupt


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="vinowhisper-transcribe",
        description="Transcribe an audio or video file into a saved session (.vwsession).",
    )
    parser.add_argument("file", type=Path, help="audio or video file to transcribe")
    parser.add_argument(
        "--model",
        choices=config.MODELS,
        help="require the running server to use this speech model",
    )
    parser.add_argument(
        "--language", metavar="LANGUAGE", help="require the running server to use this language"
    )
    parser.add_argument("--task", choices=config.TASKS, help="require the server to use this task")
    parser.add_argument(
        "-o",
        "--output",
        type=Path,
        metavar="DIR",
        help=f"output directory (default: {config.TRANSCRIPT_DIR})",
    )
    parser.add_argument(
        "--speakers",
        action="store_true",
        help="tell the voices apart and label them Speaker 1, Speaker 2, …",
    )
    parser.add_argument("--json", action="store_true", help="emit progress as JSON lines on stdout")
    parser.add_argument("--version", action="version", version=f"vinowhisper {VERSION}")
    args = parser.parse_args(argv)

    emit: Callable[[dict], None] = _json_lines if args.json else _Human(sys.stderr)
    signal.signal(signal.SIGTERM, _interrupt)
    # absolute(), not resolve(): a link is named as the user named it.
    path = args.file.expanduser().absolute()
    directory = args.output.expanduser() if args.output is not None else None
    try:
        saved = transcribe_file(
            path,
            TranscriptionClient(language=True),
            emit,
            directory=directory,
            model=args.model,
            language=args.language,
            task=args.task,
            detector=vad.detector,
            finder=speakers.finder if args.speakers else None,
        )
    except KeyboardInterrupt:
        return _fail(args.json, "cancelled; nothing was saved", 130)
    except requests.RequestException as exc:
        return _fail(
            args.json,
            f"the transcription server is not reachable at {config.server_address()} ({exc})\n"
            "  run vinowhisper-doctor to see what is missing",
        )
    except (TranscribeError, bundle.BundleError, OSError) as exc:
        return _fail(args.json, str(exc))
    if not args.json:
        print(saved)
    if directory is None:
        summary.queue_auto()
    return 0


def _fail(as_json: bool, message: str, status: int = 1) -> int:
    if as_json:
        _json_lines({"event": "Error", "message": message.splitlines()[0]})
    for line in message.splitlines():
        print(line if line.startswith("  ") else f"[vinowhisper] {line}", file=sys.stderr)
    return status


if __name__ == "__main__":
    sys.exit(main())
