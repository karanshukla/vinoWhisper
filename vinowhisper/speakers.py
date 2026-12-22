import itertools
import json
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

import numpy as np
import requests

from . import audio, config, source

PINS_PATH = Path(__file__).resolve().parent / "speaker_models.json"
MODEL_DIR = config.MODEL_ROOT / "speakers"

RATE = config.SAMPLE_RATE_HZ
WINDOW_SAMPLES = 10 * RATE
HOP_SAMPLES = 5 * RATE
WINDOWS_OVER_EACH_MOMENT = WINDOW_SAMPLES // HOP_SAMPLES
# The segmentation model's output frames: one every 270 samples, each seeing 991.
_FRAME_STEP = 270
_FRAME_FIELD = 991
_VOICES_PER_WINDOW = 3
# What each of the model's seven classes says: which of the window's voices are talking.
_CLASSES = np.array(
    [[0, 0, 0], [1, 0, 0], [0, 1, 0], [0, 0, 1], [1, 1, 0], [1, 0, 1], [0, 1, 1]], dtype=bool
)

_MIN_VOICE_SAMPLES = RATE // 4
_MIN_ALONE_SAMPLES = RATE // 2

# Cosine distance. Tuned on AMI IS1009a, checked on TS3003a and ES2004a (#235, 2026-12-22).
SAME_VOICE_DISTANCE = 0.6
_NEVER_MERGE = 9.0
# A voice with less talk than this joins the nearest speaker, or one meeting came out as 53 (#235).
MIN_SPEAKER_S = 10.0
MIN_SPEAKER_SHARE = 0.1
# Clustering holds a square matrix of voices: 400 MB here, at about seven hours of talk.
MAX_VOICES = 10_000

GRID_SAMPLES = RATE // 10
_GRID_S = GRID_SAMPLES / RATE
MIN_TURN_S = 1.0
_SNAP_CELLS = 3
NOBODY = -1


def label(number: int) -> str:
    return f"Speaker {number}: "


class SpeakerError(RuntimeError):
    pass


@dataclass(frozen=True)
class Turn:
    start_s: float
    speaker: int


def pinned(path: Path | None = None) -> dict[str, source.Source]:
    try:
        raw = json.loads((path or PINS_PATH).read_text(encoding="utf-8"))
        return {
            role: source.Source(
                model_id=str(entry["repo"]),
                revision=str(entry["revision"]),
                recorded=str(raw.get("recorded", "")),
                sha256={str(entry["file"]): str(entry["sha256"])},
                sizes={str(entry["file"]): int(entry["size"])},
            )
            for role, entry in raw["models"].items()
        }
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as exc:
        raise SpeakerError(f"{PINS_PATH} is missing or unreadable; reinstall vinowhisper") from exc


def model_paths(
    directory: Path | None = None, session: requests.Session | None = None
) -> dict[str, Path]:
    found = {}
    for role, pin in pinned().items():
        target = (directory or MODEL_DIR) / role
        (name,) = pin.sha256
        if not target.is_dir() or source.problems(pin, target):
            try:
                source.fetch(pin, target, session=session, say=lambda line: None)
            except (requests.RequestException, OSError, source.SourceError) as exc:
                raise SpeakerError(f"could not fetch the speaker models ({exc})") from exc
        found[role] = target / name
    return found


def _mel_banks(count: int = 80, fft: int = 512, low_hz: float = 20.0) -> np.ndarray:
    def mel(hz: np.ndarray | float) -> np.ndarray:
        return 1127 * np.log(1 + np.asarray(hz) / 700)

    edges = np.linspace(mel(low_hz), mel(RATE / 2), count + 2)
    bins = mel(np.arange(fft // 2) * RATE / fft)
    up = (bins - edges[:-2, None]) / (edges[1:-1] - edges[:-2])[:, None]
    down = (edges[2:, None] - bins) / (edges[2:] - edges[1:-1])[:, None]
    return np.maximum(0, np.minimum(up, down)).astype(np.float32)


_BANKS = _mel_banks()
_HAMMING = np.hamming(400).astype(np.float32)


# Kaldi's filterbank, mean-normalised: what WeSpeaker was trained on.
def filterbank(samples: np.ndarray) -> np.ndarray:
    frames = np.lib.stride_tricks.sliding_window_view(samples * 32768, 400)[::160].copy()
    frames -= frames.mean(1, keepdims=True)
    emphasised = np.concatenate([frames[:, :1] * 0.03, frames[:, 1:] - 0.97 * frames[:, :-1]], 1)
    power = np.abs(np.fft.rfft(emphasised * _HAMMING, 512)[:, :256]) ** 2
    # Not @: BLAS wakes every core for it, at four times the CPU time (2026-12-22).
    energies = np.einsum("ij,kj->ik", power, _BANKS)
    features = np.log(np.maximum(energies, 1.2e-7))
    return (features - features.mean(0)).astype(np.float32)


# Average linkage on cosine distance, keeping each row's nearest so it stays quadratic.
def cluster(voices: np.ndarray, windows: np.ndarray, limit: float) -> np.ndarray:
    count = len(voices)
    distance = 1 - voices @ voices.T
    # Two voices the model told apart in one window are two people.
    distance[np.equal.outer(windows, windows)] = _NEVER_MERGE
    np.fill_diagonal(distance, np.inf)
    size = np.ones(count)
    labels = np.arange(count)
    nearest = distance.argmin(1)
    gap = distance[np.arange(count), nearest]
    for _ in range(count - 1):
        kept = int(gap.argmin())
        if gap[kept] > limit:
            break
        gone = int(nearest[kept])
        both = size[kept] + size[gone]
        merged = (distance[kept] * size[kept] + distance[gone] * size[gone]) / both
        merged[kept] = np.inf
        distance[kept], distance[:, kept] = merged, merged
        distance[gone], distance[:, gone] = np.inf, np.inf
        size[kept] = both
        labels[labels == gone] = kept
        gap[gone] = np.inf
        alive = labels == np.arange(count)
        for row in np.flatnonzero(alive & ((nearest == kept) | (nearest == gone))):
            nearest[row] = distance[row].argmin()
            gap[row] = distance[row, nearest[row]]
    return np.unique(labels, return_inverse=True)[1]


# (pinned by `test_speakers.py::test_a_voice_heard_too_little_joins_the_nearest_speaker`,
# `test_speakers.py::test_in_a_short_clip_a_few_seconds_make_a_speaker`)
def fold_small(labels: np.ndarray, voices: np.ndarray, talk_s: np.ndarray) -> np.ndarray:
    totals = np.bincount(labels, weights=talk_s)
    floor = min(MIN_SPEAKER_S, MIN_SPEAKER_SHARE * float(totals.sum()))
    real = np.flatnonzero(totals >= floor)
    if not real.size:
        real = np.array([totals.argmax()])
    centres = np.stack([voices[labels == label].mean(0) for label in real])
    centres /= np.linalg.norm(centres, axis=1, keepdims=True)
    position = {int(label): index for index, label in enumerate(real)}
    return np.array(
        [
            position.get(int(label), int((centres @ voice).argmax()))
            for label, voice in zip(labels, voices, strict=True)
        ]
    )


def _runs(cells: np.ndarray) -> list[tuple[int, int, int]]:
    edges = [0, *(np.flatnonzero(np.diff(cells)) + 1).tolist(), len(cells)]
    return [(a, b, int(cells[a])) for a, b in itertools.pairwise(edges) if b > a]


# One speaker at a time, silence and short interjections going to whoever holds the floor.
def turns(talking: np.ndarray, levels: np.ndarray, min_turn_s: float = MIN_TURN_S) -> list[Turn]:
    leader = np.where(talking.max(1) > 0, talking.argmax(1), NOBODY)
    spoken = [run for run in _runs(leader) if run[2] != NOBODY]
    joined: list[tuple[int, int, int]] = []
    for start, end, who in spoken:
        if joined and joined[-1][2] == who:
            joined[-1] = (joined[-1][0], end, who)
            continue
        if (end - start) * _GRID_S < min_turn_s:
            continue
        joined.append((start, end, who))
    if not joined and spoken:
        joined = [max(spoken, key=lambda run: run[1] - run[0])]
    return [
        Turn((_quietest(levels, start) if index else 0) * _GRID_S, who)
        for index, (start, _end, who) in enumerate(joined)
    ]


def _quietest(levels: np.ndarray, cell: int) -> int:
    first = max(1, cell - _SNAP_CELLS)
    around = levels[first : cell + _SNAP_CELLS + 1]
    return first + int(around.argmin()) if around.size else cell


class SpeakerFinder:
    def __init__(self, paths: dict[str, Path]) -> None:
        import openvino as ov

        core = ov.Core()
        # Two threads: four are 10% faster, and captions may be running (2026-12-22).
        options = {"INFERENCE_NUM_THREADS": 2}
        self._segment = core.compile_model(str(paths["segmentation"]), "CPU", options)
        self._embed = core.compile_model(str(paths["voice"]), "CPU", options)
        self._held = np.zeros(0, dtype=np.float32)
        self._start = 0
        self._total = 0
        self._levels: list[float] = []
        self._voices: list[np.ndarray] = []
        self._windows: list[int] = []
        self._active: list[np.ndarray] = []

    def add(self, chunk: np.ndarray) -> None:
        self._levels.append(audio.rms(chunk))
        self._total += chunk.size
        self._held = np.concatenate([self._held, chunk])
        while self._held.size >= WINDOW_SAMPLES:
            self._window(self._held[:WINDOW_SAMPLES])
            self._advance()

    def _advance(self) -> None:
        self._held = self._held[HOP_SAMPLES:]
        self._start += HOP_SAMPLES

    def _window(self, samples: np.ndarray) -> None:
        if len(self._voices) >= MAX_VOICES:
            raise SpeakerError("it is too long to tell its speakers apart")
        scores = np.asarray(self._segment(samples[None, None])[0])[0]
        talking = _CLASSES[scores.argmax(-1)]
        alone = talking & (talking.sum(1, keepdims=True) == 1)
        for voice in range(_VOICES_PER_WINDOW):
            on = talking[:, voice]
            if on.sum() * _FRAME_STEP < _MIN_VOICE_SAMPLES:
                continue
            clean = alone[:, voice]
            use = clean if clean.sum() * _FRAME_STEP >= _MIN_ALONE_SAMPLES else on
            heard = samples[_samples_of(use)]
            embedding = np.asarray(self._embed(filterbank(heard)[None])[0])[0]
            self._voices.append(embedding / np.linalg.norm(embedding))
            self._windows.append(self._start)
            self._active.append(on)

    def finish(self) -> list[Turn]:
        # The tail the last whole window left uncovered, or a file shorter than one.
        if self._total > self._start + (HOP_SAMPLES if self._start else 0):
            self._window(np.pad(self._held, (0, WINDOW_SAMPLES - self._held.size)))
        if not self._voices:
            return []
        voices = np.stack(self._voices)
        windows = np.array(self._windows)
        talk_s = np.array([on.sum() for on in self._active]) * _FRAME_STEP / RATE
        labels = cluster(voices, windows, SAME_VOICE_DISTANCE)
        labels = fold_small(labels, voices, talk_s / WINDOWS_OVER_EACH_MOMENT)
        return turns(self._talking(labels), np.array(self._levels))

    def _talking(self, labels: np.ndarray) -> np.ndarray:
        cells = max(1, len(self._levels))
        votes = np.zeros((cells, int(labels.max()) + 1), dtype=np.float32)
        middle = (np.arange(cells) + 0.5) * GRID_SAMPLES
        for label, start, on in zip(labels, self._windows, self._active, strict=True):
            frame = np.round((middle - start - _FRAME_FIELD // 2) / _FRAME_STEP).astype(int)
            inside = np.flatnonzero((frame >= 0) & (frame < len(on)))
            votes[inside, label] += on[frame[inside]]
        return votes


def _samples_of(frames: np.ndarray) -> np.ndarray:
    mask = np.zeros(WINDOW_SAMPLES, dtype=bool)
    for frame in np.flatnonzero(frames):
        middle = _FRAME_FIELD // 2 + frame * _FRAME_STEP
        mask[middle - _FRAME_STEP // 2 : middle + _FRAME_STEP // 2 + 1] = True
    return mask


def finder(say: Callable[[str], None]) -> SpeakerFinder | None:
    try:
        return SpeakerFinder(model_paths())
    except (SpeakerError, RuntimeError, ImportError, OSError) as exc:
        say(f"{exc}; speakers are not labelled")
        return None
