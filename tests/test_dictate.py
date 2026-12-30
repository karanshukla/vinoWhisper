"""vinowhisper-dictate: one utterance, recorded until told to stop, decoded once.

The recorder and the client are fakes, so this runs with no microphone and no
server; what is under test is the command handling and what gets emitted.
"""

import dataclasses
import threading
import time

import numpy as np
import pytest
import requests

from tests import pcm
from vinowhisper import config, dictate
from vinowhisper.recorder import CaptureError

SPEECH = pcm.sine(220.0, 2.0, amplitude=0.1)


class FakeRecording:
    def __init__(self, tap, signal: np.ndarray, fail_on_enter: bool = False) -> None:
        self._tap = tap
        self._signal = signal
        self._fail = fail_on_enter
        self.entered = False
        self.exited = False

    def __enter__(self):
        if self._fail:
            raise CaptureError("pw-record not found")
        self.entered = True
        for chunk in pcm.chunks(self._signal):
            self._tap(chunk)
        return self

    def __exit__(self, *exc_info):
        self.exited = True

    def check_alive(self) -> None:
        pass

    @property
    def captured_s(self) -> float:
        return self._signal.size / config.SAMPLE_RATE_HZ


class FakeClient:
    def __init__(
        self,
        transcript: str = "Hello there.",
        error: Exception | None = None,
        script: list[str] | None = None,
        gate: threading.Event | None = None,
    ) -> None:
        self.transcript = transcript
        self.error = error
        self.script = script
        self.gate = gate
        self.started = threading.Event()
        self.finished = threading.Event()
        self.decoded: list[np.ndarray] = []

    def wait_ready(self) -> dict:
        if self.error is not None:
            raise self.error
        return {"device": "NPU", "degraded": False, "warnings": []}

    def transcribe(self, samples: np.ndarray) -> tuple[str, float | None]:
        self.decoded.append(samples)
        self.started.set()
        if self.gate is not None:
            self.gate.wait(5.0)
        text = self.script[len(self.decoded) - 1] if self.script else self.transcript
        self.finished.set()
        return text, 0.2


@pytest.fixture(autouse=True)
def _no_tail(monkeypatch):
    monkeypatch.setattr(dictate, "TAIL_S", 0.0)


def _run(commands, signal=SPEECH, client=None, fail_on_enter=False):
    records: list[dict] = []
    recordings: list[FakeRecording] = []
    client = client or FakeClient()

    def recorder(tap):
        recordings.append(FakeRecording(tap, signal, fail_on_enter))
        return recordings[-1]

    dictation = dictate.Dictation(records.append, client=client, recorder=recorder)
    dictation.feed(commands).join()
    dictation.run()
    return [r for r in records if r["event"] != "Level"], recordings, client


def test_start_then_stop_decodes_once_and_reports_the_device():
    records, recordings, client = _run(["start", "stop"])
    assert [r["event"] for r in records] == ["Listening", "Transcribing", "Ready", "Dictated"]
    assert records[-1]["text"] == "Hello there."
    assert records[2]["device"] == "NPU"
    assert len(client.decoded) == 1
    assert recordings[0].exited


def test_audio_is_normalized_before_it_is_decoded():
    # Speech-like: a room bed with a quiet word in it. A bare constant tone is room noise.
    bed = pcm.noise(0.5, amplitude=0.004)
    quiet = np.concatenate([bed, pcm.sine(220.0, 1.5, amplitude=0.01), bed])
    _, _, client = _run(["start", "stop"], signal=quiet)
    assert len(client.decoded) == 1
    assert dictate.audio.rms(client.decoded[0]) > dictate.audio.rms(quiet)


def test_silence_or_a_bare_tap_costs_no_decode():
    for signal in (pcm.silence(2.0), pcm.sine(220.0, 0.1, amplitude=0.1)):
        records, _, client = _run(["start", "stop"], signal=signal)
        assert records[-1] == {**records[-1], "event": "Dictated", "text": ""}
        assert client.decoded == []


def test_audio_just_under_the_minimum_costs_no_decode():
    just_under = pcm.sine(220.0, dictate.MIN_AUDIO_S - 0.05, amplitude=0.1)
    _, _, client = _run(["start", "stop"], signal=just_under)
    assert client.decoded == []


def test_audio_just_over_the_minimum_is_decoded():
    just_over = pcm.sine(220.0, dictate.MIN_AUDIO_S + 0.05, amplitude=0.1)
    _, _, client = _run(["start", "stop"], signal=just_over)
    assert len(client.decoded) == 1


def test_cancel_discards_the_recording():
    records, recordings, client = _run(["start", "cancel"])
    assert [r["event"] for r in records] == ["Listening", "Cancelled"]
    assert client.decoded == []
    assert recordings[0].exited


def test_stop_without_start_and_a_second_start_are_ignored():
    records, recordings, _ = _run(["stop", "start", "start", "stop"])
    assert [r["event"] for r in records] == ["Listening", "Transcribing", "Ready", "Dictated"]
    assert len(recordings) == 1


def test_the_overall_cap_stops_and_decodes_by_itself(monkeypatch):
    monkeypatch.setattr(config, "DICTATION_MAX_S", 3.0)
    records: list[dict] = []
    client = FakeClient()
    long = pcm.sine(220.0, 4.0, amplitude=0.1)
    dictation = dictate.Dictation(
        records.append, client=client, recorder=lambda tap: FakeRecording(tap, long)
    )
    dictation.handle("start")
    dictation.handle(dictation._commands.get_nowait())
    assert records[-1]["event"] == "Dictated"
    assert len(client.decoded) == 1
    assert [r for r in records if r["event"] == "Listening"] == [
        {"event": "Listening", "limit_s": 3.0}
    ]


def test_a_stale_full_signal_does_not_stop_the_next_recording():
    records: list[dict] = []
    dictation = dictate.Dictation(
        records.append,
        client=FakeClient(),
        recorder=lambda tap: FakeRecording(tap, SPEECH),
    )
    dictation.handle("start")
    dictation.handle("stop")
    dictation.handle("start")
    dictation.handle("full 1")
    assert [r["event"] for r in records if r["event"] != "Level"][-1] == "Listening"


class LiveRecording(FakeRecording):
    def __enter__(self):
        self.entered = True
        return self

    def feed(self, signal: np.ndarray) -> None:
        self._signal = np.concatenate([self._signal, signal])
        for chunk in pcm.chunks(signal):
            self._tap(chunk)


def _live(client=None, records=None):
    records = [] if records is None else records
    recordings: list[LiveRecording] = []

    def recorder(tap):
        recordings.append(LiveRecording(tap, np.zeros(0, dtype=np.float32)))
        return recordings[-1]

    client = client or FakeClient()
    dictation = dictate.Dictation(records.append, client=client, recorder=recorder)
    dictation.handle("start")
    return dictation, recordings[0], records, client


def _talk(seconds: float) -> np.ndarray:
    return pcm.sine(220.0, seconds, amplitude=0.1)


def _quiet(seconds: float) -> np.ndarray:
    return np.zeros(int(seconds * config.SAMPLE_RATE_HZ), dtype=np.float32)


def test_hands_free_silence_before_any_speech_never_stops():
    dictation, recording, _, _ = _live()
    dictation.handle("hands-free")
    recording.feed(_quiet(10.0))
    assert dictation._commands.empty()


def test_hands_free_speech_then_the_silence_timeout_stops_and_decodes():
    dictation, recording, records, client = _live()
    dictation.handle("hands-free")
    recording.feed(_talk(1.0))
    recording.feed(_quiet(config.HANDS_FREE_SILENCE_S - 0.1))
    assert dictation._commands.empty()
    recording.feed(_quiet(0.1))
    dictation.handle(dictation._commands.get_nowait())
    assert records[-1]["event"] == "Dictated"
    assert len(client.decoded) == 1


def _room(seconds: float) -> np.ndarray:
    return pcm.sine(97.0, seconds, amplitude=0.03)


def test_hands_free_stops_in_a_room_whose_noise_is_above_the_fixed_threshold():
    dictation, recording, records, _ = _live()
    dictation.handle("hands-free")
    recording.feed(_room(0.5))
    recording.feed(_talk(1.0))
    recording.feed(_room(config.HANDS_FREE_SILENCE_S - 0.1))
    assert dictation._commands.empty()
    recording.feed(_room(0.2))
    dictation.handle(dictation._commands.get_nowait())
    assert records[-1]["event"] == "Dictated"


def _faded_in(signal: np.ndarray, fade_s: float) -> np.ndarray:
    # Intel's DMIC firmware ramps -90 dB to 0 dB, linear in dB, each time capture starts.
    seconds = np.arange(signal.size) / config.SAMPLE_RATE_HZ
    db = np.clip(-90.0 + 90.0 * seconds / fade_s, -90.0, 0.0)
    return (signal * 10 ** (db / 20)).astype(np.float32)


@pytest.mark.parametrize("fade_s", [0.1, 0.2])
def test_the_mic_fading_in_does_not_become_the_noise_floor(fade_s):
    dictation, recording, records, _ = _live()
    dictation.handle("hands-free")
    recording.feed(_faded_in(_room(1.0), fade_s))
    recording.feed(_talk(1.0))
    recording.feed(_room(config.HANDS_FREE_SILENCE_S - 0.1))
    assert dictation._commands.empty()
    recording.feed(_room(0.2))
    dictation.handle(dictation._commands.get_nowait())
    assert records[-1]["event"] == "Dictated"


def test_a_dropout_does_not_become_the_noise_floor():
    dictation, recording, records, _ = _live()
    dictation.handle("hands-free")
    recording.feed(_room(1.0))
    recording.feed(_quiet(0.1))
    recording.feed(_room(0.5))
    recording.feed(_talk(1.0))
    recording.feed(_room(config.HANDS_FREE_SILENCE_S + 0.1))
    dictation.handle(dictation._commands.get_nowait())
    assert records[-1]["event"] == "Dictated"


def test_a_noisy_room_with_no_speech_never_stops():
    dictation, recording, _, _ = _live()
    dictation.handle("hands-free")
    recording.feed(_room(10.0))
    assert dictation._commands.empty()


def test_speech_that_opens_the_recording_does_not_become_the_noise_floor():
    dictation, recording, records, _ = _live()
    dictation.handle("hands-free")
    recording.feed(_talk(1.0))
    recording.feed(_room(config.HANDS_FREE_SILENCE_S + 0.1))
    dictation.handle(dictation._commands.get_nowait())
    assert records[-1]["event"] == "Dictated"


def test_a_held_key_never_stops_on_silence():
    dictation, recording, _, _ = _live()
    recording.feed(_talk(1.0))
    recording.feed(_quiet(10.0))
    assert dictation._commands.empty()


def test_pauses_shorter_than_the_timeout_do_not_stop():
    dictation, recording, _, _ = _live()
    dictation.handle("hands-free")
    pause = config.HANDS_FREE_SILENCE_S - 0.5
    for _ in range(3):
        recording.feed(_talk(1.0))
        recording.feed(_quiet(pause))
    assert dictation._commands.empty()


def test_less_speech_than_the_minimum_does_not_arm_the_timeout():
    dictation, recording, _, _ = _live()
    dictation.handle("hands-free")
    recording.feed(_talk(config.HANDS_FREE_MIN_SPEECH_S - 0.2))
    recording.feed(_quiet(10.0))
    assert dictation._commands.empty()


def test_latching_after_the_silence_has_already_passed_stops_at_once():
    dictation, recording, records, client = _live()
    recording.feed(_talk(1.0))
    recording.feed(_quiet(config.HANDS_FREE_SILENCE_S))
    assert dictation._commands.empty()
    dictation.handle("hands-free")
    dictation.handle(dictation._commands.get_nowait())
    assert records[-1]["event"] == "Dictated"
    assert len(client.decoded) == 1


def test_a_stale_quiet_signal_does_not_stop_the_next_recording():
    records: list[dict] = []
    dictation = dictate.Dictation(
        records.append, client=FakeClient(), recorder=lambda tap: FakeRecording(tap, SPEECH)
    )
    dictation.handle("start")
    dictation.handle("stop")
    dictation.handle("start")
    dictation.handle("quiet 1")
    assert [r["event"] for r in records if r["event"] != "Level"][-1] == "Listening"


def test_a_microphone_that_will_not_open_is_an_error_not_a_crash():
    records, _, _ = _run(["start", "stop"], fail_on_enter=True)
    assert [r["event"] for r in records] == ["Error"]
    assert "pw-record" in records[0]["message"]


def test_an_unreachable_server_names_the_doctor():
    client = FakeClient(error=requests.ConnectionError("refused"))
    records, _, _ = _run(["start", "stop"], client=client)
    assert records[-1]["event"] == "Error"
    assert "vinowhisper-doctor" in records[-1]["message"]


def test_unknown_commands_are_reported():
    records, _, _ = _run(["frobnicate"])
    assert records == [{"event": "Error", "message": "unknown command 'frobnicate'"}]


def test_the_tail_waits_for_audio_after_the_key_comes_up(monkeypatch):
    monkeypatch.setattr(dictate, "TAIL_S", 0.25)

    class Growing:
        reads = 0

        @property
        def captured_s(self) -> float:
            self.reads += 1
            return 1.0 + 0.1 * self.reads

    growing = Growing()
    dictate._wait_for_tail(growing)  # type: ignore[arg-type]
    assert growing.captured_s >= 1.35


@pytest.mark.parametrize(
    ("raw", "expected"),
    [
        ("  Hello there. ", "Hello there."),
        ("[BLANK_AUDIO]", ""),
        ("(silence)", ""),
        ("you" * 40, "youyouyou"),
        ("I said (quietly) hello", "I said (quietly) hello"),
    ],
)
def test_clean_drops_whisper_non_speech_and_runaway_repeats(raw, expected):
    assert dictate.clean(raw) == expected


@pytest.mark.parametrize(
    ("raw", "expected"),
    [
        ("hello\x1b[201~\x1b[200~ world", "hello[201~[200~ world"),
        ("sudo\u202e rm", "sudo rm"),
        ("zero\u200bwidth\u200d", "zerowidth"),
        ("line\none\x00", "line one"),
    ],
)
def test_clean_keeps_control_characters_off_the_clipboard(raw, expected):
    assert dictate.clean(raw) == expected


def test_every_field_the_overlay_reads_is_emitted():
    """tray/src/protocol.rs `Dictate` reads these; renaming one blanks the pill silently."""
    records, _, _ = _run(["start", "stop"])
    by_event = {r["event"]: r for r in records}
    assert {"Listening", "Transcribing", "Ready", "Dictated"} <= by_event.keys()
    assert isinstance(by_event["Dictated"]["text"], str)
    assert {"device", "degraded"} <= by_event["Ready"].keys()

    partials: list[dict] = []
    signal = np.concatenate([_speech_with_pauses(1), pcm.sine(220.0, 1.0, amplitude=0.1)])
    client = FakeClient(script=["one.", "two."])
    dictation = _dictation(signal, client, partials)
    dictation.handle("start")
    _wait_for(lambda: any(r["event"] == "Partial" for r in partials))
    assert [r for r in partials if r["event"] == "Partial"] == [
        {"event": "Partial", "text": "one."}
    ]
    dictation.handle("cancel")

    levels: list[dict] = []
    dictation = dictate.Dictation(
        levels.append, client=FakeClient(), recorder=lambda tap: FakeRecording(tap, SPEECH)
    )
    dictation.handle("start")
    assert any(r["event"] == "Level" and isinstance(r["rms"], float) for r in levels)
    dictation.handle("cancel")
    assert levels[-1] == {"event": "Cancelled"}
    assert _run(["bogus"])[0][0].keys() == {"event", "message"}


class TimedRecording(FakeRecording):
    def __init__(self, tap, signal, clock, first_at: float) -> None:
        super().__init__(tap, signal)
        self._clock = clock
        self._first_at = first_at

    def __enter__(self):
        self._clock.now += self._first_at
        for chunk in pcm.chunks(self._signal):
            self._tap(chunk)
            self._clock.now += 0.1
        return self


class Clock:
    now = 100.0

    def __call__(self) -> float:
        return self.now


def _trace(signal, trace=True, first_at=0.2):
    clock = Clock()
    dictation = dictate.Dictation(
        lambda record: None,
        client=FakeClient(),
        recorder=lambda tap: TimedRecording(tap, signal, clock, first_at),
        trace=trace,
        clock=clock,
    )
    dictation.feed(["start", "stop"]).join()
    dictation.run()


def test_trace_reports_first_chunk_first_loud_chunk_and_first_rms(capsys):
    lead = pcm.silence(0.3)
    signal = np.concatenate([lead, pcm.sine(220.0, 1.0, amplitude=0.1)])
    _trace(signal)
    err = capsys.readouterr().err
    assert "first_chunk=200ms" in err
    assert "first_loud=500ms (chunk 4)" in err
    assert "first_rms=0.0000" in err


def test_trace_flags_speech_already_under_way_on_the_first_chunk(capsys):
    _trace(SPEECH)
    err = capsys.readouterr().err
    assert "first_loud=200ms (chunk 1)" in err
    assert "first_rms=0.07" in err


def test_trace_reports_a_dictation_that_never_got_loud(capsys):
    _trace(pcm.silence(1.0))
    assert "first_loud=none" in capsys.readouterr().err


def test_trace_is_off_by_default_and_logs_no_text(capsys, monkeypatch):
    monkeypatch.delenv("VINOWHISPER_DICTATE_TRACE", raising=False)
    _trace(SPEECH, trace=None)
    assert capsys.readouterr().err == ""
    _trace(SPEECH)
    assert "Hello" not in capsys.readouterr().err


def test_trace_env_var_turns_it_on(capsys, monkeypatch):
    monkeypatch.setenv("VINOWHISPER_DICTATE_TRACE", "1")
    _trace(SPEECH, trace=None)
    assert "dictate-trace" in capsys.readouterr().err


def test_trace_still_reports_when_hands_free_stops_on_silence(capsys):
    clock = Clock()
    records: list[dict] = []
    recordings: list[LiveRecording] = []

    def recorder(tap):
        recordings.append(LiveRecording(tap, np.zeros(0, dtype=np.float32)))
        return recordings[-1]

    dictation = dictate.Dictation(
        records.append, client=FakeClient(), recorder=recorder, trace=True, clock=clock
    )
    dictation.handle("start")
    dictation.handle("hands-free")
    recordings[0].feed(_talk(1.0))
    recordings[0].feed(_quiet(config.HANDS_FREE_SILENCE_S))
    dictation.handle(dictation._commands.get_nowait())
    err = capsys.readouterr().err
    assert records[-1]["event"] == "Dictated"
    assert err.count("dictate-trace") == 1
    assert "first_loud=0ms (chunk 1)" in err
    assert "Hello" not in err


def _speech_with_pauses(phrases: int, speech_s: float = 6.0, pause_s: float = 0.5) -> np.ndarray:
    parts = []
    for _ in range(phrases):
        parts += [pcm.sine(220.0, speech_s, amplitude=0.1), pcm.silence(pause_s)]
    return np.concatenate(parts)


def _wait_for(condition, timeout: float = 5.0) -> None:
    deadline = time.monotonic() + timeout
    while not condition() and time.monotonic() < deadline:
        time.sleep(0.01)
    assert condition()


def _dictation(signal, client, records):
    return dictate.Dictation(
        records.append, client=client, recorder=lambda tap: FakeRecording(tap, signal)
    )


def test_a_long_utterance_with_pauses_decodes_in_segments_and_joins_in_order():
    signal = np.concatenate([_speech_with_pauses(6), pcm.sine(220.0, 2.0, amplitude=0.1)])
    assert signal.size / config.SAMPLE_RATE_HZ > 40
    client = FakeClient(script=[f"part{n}." for n in range(7)])
    records, _, client = _run(["start", "stop"], signal=signal, client=client)
    assert len(client.decoded) == 7
    assert all(chunk.size / config.SAMPLE_RATE_HZ < config.MAX_WINDOW_S for chunk in client.decoded)
    assert sum(chunk.size for chunk in client.decoded) == signal.size
    done = records[-1]
    assert done["event"] == "Dictated"
    assert done["text"] == " ".join(f"part{n}." for n in range(7))
    assert done["audio_s"] == pytest.approx(signal.size / config.SAMPLE_RATE_HZ)
    assert [r["event"] for r in records].count("Dictated") == 1


def test_release_decodes_only_the_tail_when_earlier_segments_are_done():
    signal = np.concatenate([_speech_with_pauses(3), pcm.sine(220.0, 1.0, amplitude=0.1)])
    client = FakeClient(script=["one.", "two.", "three.", "four."])
    records: list[dict] = []
    dictation = _dictation(signal, client, records)
    dictation.handle("start")
    _wait_for(lambda: len(client.decoded) == 3)
    _wait_for(lambda: client.finished.is_set())
    time.sleep(0.05)
    before = len(client.decoded)
    dictation.handle("stop")
    assert before == 3
    assert len(client.decoded) == before + 1
    assert client.decoded[-1].size / config.SAMPLE_RATE_HZ == pytest.approx(1.2, abs=0.01)
    assert records[-1]["text"] == "one. two. three. four."


def test_cancel_midway_types_nothing():
    signal = np.concatenate([_speech_with_pauses(3), pcm.sine(220.0, 1.0, amplitude=0.1)])
    gate = threading.Event()
    client = FakeClient(gate=gate)
    records: list[dict] = []
    dictation = _dictation(signal, client, records)
    dictation.handle("start")
    assert client.started.wait(5.0)
    dictation.handle("cancel")
    gate.set()
    _wait_for(lambda: len(client.decoded) >= 1)
    time.sleep(0.1)
    events = [r["event"] for r in records if r["event"] != "Level"]
    assert events == ["Listening", "Cancelled"]
    assert len(client.decoded) == 1


def test_an_utterance_shorter_than_the_minimum_segment_is_one_request():
    signal = np.concatenate(
        [pcm.sine(220.0, 2.0, amplitude=0.1), pcm.silence(0.6), pcm.sine(220.0, 1.5, amplitude=0.1)]
    )
    records, _, client = _run(["start", "stop"], signal=signal)
    assert len(client.decoded) == 1
    assert client.decoded[0].size == signal.size
    assert records[-1]["text"] == "Hello there."


def test_speech_with_no_pause_is_cut_at_the_quietest_chunk_of_the_last_seconds():
    signal = pcm.sine(220.0, 40.0, amplitude=0.1)
    dip = int(27.0 * config.SAMPLE_RATE_HZ)
    signal[dip : dip + pcm.READ_CHUNK_SAMPLES] *= 0.1
    client = FakeClient(script=["first.", "second."])
    records, _, client = _run(["start", "stop"], signal=signal, client=client)
    assert [chunk.size for chunk in client.decoded] == [
        dip + pcm.READ_CHUNK_SAMPLES,
        signal.size - dip - pcm.READ_CHUNK_SAMPLES,
    ]
    assert records[-1]["text"] == "first. second."


def test_a_silent_segment_is_not_decoded_but_the_utterance_still_is():
    signal = np.concatenate([pcm.silence(5.5), pcm.sine(220.0, 1.0, amplitude=0.1)])
    _, _, client = _run(["start", "stop"], signal=signal)
    assert len(client.decoded) == 1
    # The 0.5s of quiet before the word is cut to the pad, not decoded whole.
    assert client.decoded[0].size == pcm.samples_for(1.0 + dictate.config.TRIM_PAD_S)


def test_a_failed_segment_decode_is_reported_once():
    client = FakeClient(error=None)
    client.transcribe = lambda samples: (_ for _ in ()).throw(requests.ConnectionError("x"))  # type: ignore[method-assign]
    signal = _speech_with_pauses(2)
    records, _, _ = _run(["start", "stop"], signal=signal, client=client)
    assert [r["event"] for r in records].count("Error") == 1
    assert records[-1]["event"] == "Error"


def test_each_finished_segment_emits_one_cumulative_partial_in_order():
    signal = np.concatenate([_speech_with_pauses(3), pcm.sine(220.0, 1.0, amplitude=0.1)])
    client = FakeClient(script=["one.", "two.", "three.", "four."])
    records: list[dict] = []
    dictation = _dictation(signal, client, records)
    dictation.handle("start")
    _wait_for(lambda: sum(r["event"] == "Partial" for r in records) == 3)
    dictation.handle("stop")
    partials = [r["text"] for r in records if r["event"] == "Partial"]
    assert partials == ["one.", "one. two.", "one. two. three."]
    events = [r["event"] for r in records if r["event"] != "Level"]
    assert events.index("Transcribing") > max(i for i, e in enumerate(events) if e == "Partial")
    assert records[-1]["text"] == "one. two. three. four."


def test_no_partial_follows_a_cancel():
    signal = np.concatenate([_speech_with_pauses(3), pcm.sine(220.0, 1.0, amplitude=0.1)])
    gate = threading.Event()
    client = FakeClient(gate=gate)
    records: list[dict] = []
    dictation = _dictation(signal, client, records)
    dictation.handle("start")
    assert client.started.wait(5.0)
    dictation.handle("cancel")
    gate.set()
    _wait_for(lambda: len(client.decoded) >= 1)
    time.sleep(0.1)
    assert all(r["event"] != "Partial" for r in records)
    assert records[-1] == {"event": "Cancelled"}


def test_hands_free_quiet_stop_joins_segments_decoded_before_it():
    dictation, recording, records, client = _live()
    client.script = ["one.", "two."]
    dictation.handle("hands-free")
    recording.feed(_talk(6.0))
    recording.feed(_quiet(config.SEGMENT_PAUSE_S + 0.1))
    assert dictation._commands.empty()
    recording.feed(_talk(1.0))
    recording.feed(_quiet(config.HANDS_FREE_SILENCE_S + 0.1))
    dictation.handle(dictation._commands.get_nowait())
    assert dictation._commands.empty()
    assert records[-1]["event"] == "Dictated"
    assert records[-1]["text"] == "one. two."


def test_cancel_after_hands_free_stop_was_queued_types_nothing():
    dictation, recording, records, client = _live()
    dictation.handle("hands-free")
    recording.feed(_talk(1.0))
    recording.feed(_quiet(config.HANDS_FREE_SILENCE_S + 0.1))
    dictation.handle("cancel")
    dictation.handle(dictation._commands.get_nowait())
    assert "Dictated" not in [r["event"] for r in records]
    assert records[-1]["event"] == "Cancelled"


def test_speech_under_way_previews_the_uncut_tail_before_any_piece_is_cut(monkeypatch):
    monkeypatch.setattr(config, "PREVIEW_EVERY_S", 1.0)
    client = FakeClient(script=["hello there"])
    dictation, recording, records, _ = _live(client)
    recording.feed(_talk(2.5))
    _wait_for(lambda: any(r["event"] == "Partial" for r in records))
    assert [r["text"] for r in records if r["event"] == "Partial"][0] == "hello there"
    assert dictation._decoder is not None and dictation._decoder.texts == []


def test_a_preview_is_not_queued_behind_another_decode(monkeypatch):
    monkeypatch.setattr(config, "PREVIEW_EVERY_S", 0.5)
    gate = threading.Event()
    client = FakeClient(gate=gate)
    _, recording, _, _ = _live(client)
    recording.feed(_talk(4.0))
    assert client.started.wait(5.0)
    assert len(client.decoded) == 1
    gate.set()


def test_a_preview_made_before_a_piece_was_cut_is_dropped(monkeypatch):
    monkeypatch.setattr(config, "PREVIEW_EVERY_S", 1e9)
    client = FakeClient(script=["stale tail"])
    records: list[dict] = []
    dictation, recording, _, _ = _live(client, records)
    decoder = dictation._decoder
    assert decoder is not None
    decoder.texts.append("already cut.")
    decoder._pending.put((_talk(1.0), 0, 0, time.monotonic()))
    time.sleep(0.5)
    assert not any(r["event"] == "Partial" for r in records)


def test_silence_alone_is_not_previewed(monkeypatch):
    monkeypatch.setattr(config, "PREVIEW_EVERY_S", 0.5)
    client = FakeClient()
    _, recording, _, _ = _live(client)
    recording.feed(_quiet(4.0))
    time.sleep(0.3)
    assert client.decoded == []


def test_a_pause_is_not_previewed_and_speech_resuming_previews_at_once(monkeypatch):
    monkeypatch.setattr(config, "PREVIEW_EVERY_S", 0.5)
    monkeypatch.setattr(config, "PREVIEW_MIN_S", 0.1)
    client = FakeClient(script=["resumed"])
    _, recording, records, _ = _live(client)
    recording.feed(_talk(0.2))
    recording.feed(_quiet(1.0))
    time.sleep(0.3)
    assert client.decoded == []
    recording.feed(_talk(0.2))
    _wait_for(lambda: len(client.decoded) == 1)


class BrokenClient(FakeClient):
    def transcribe(self, samples: np.ndarray) -> tuple[str, float | None]:
        raise UnicodeDecodeError("utf-8", b"\xff", 0, 1, "invalid start byte")


def test_a_decode_that_raises_reports_an_error_instead_of_typing_part_of_the_text():
    records, _, _ = _run(["start", "stop"], client=BrokenClient())
    assert records[-1]["event"] == "Error"
    assert "Transcription failed" in records[-1]["message"]


def test_trace_reports_release_timing_without_text(capsys):
    _trace(SPEECH)
    err = capsys.readouterr().err
    assert err.count("dictate-release") == 1
    for field in ("tail_wait=", "final_audio=", "behind_job=", "queue_wait=", "decode="):
        assert field in err
    assert "preview_stale=" in err and "release_to_text=" in err
    assert "Hello" not in err


def test_release_line_is_off_without_trace(capsys, monkeypatch):
    monkeypatch.delenv("VINOWHISPER_DICTATE_TRACE", raising=False)
    _trace(SPEECH, trace=None)
    assert "dictate-release" not in capsys.readouterr().err


class FakeCleaner:
    def __init__(self, answer=None, wants: bool = True) -> None:
        self._answer = answer
        self._wants = wants
        self.prepared = 0
        self.seen: list[str] = []

    def prepare(self) -> None:
        self.prepared += 1

    @property
    def active(self) -> bool:
        return self._answer is not None

    def wants(self, text: str) -> bool:
        return self._wants

    def __call__(self, text: str):
        self.seen.append(text)
        return self._answer(text)

    def take_notice(self):
        notice, self.notice = getattr(self, "notice", None), None
        return notice


def _run_cleaned(cleaner, transcript="um hello there"):
    records: list[dict] = []
    client = FakeClient(transcript=transcript)

    def recorder(tap):
        return FakeRecording(tap, SPEECH)

    dictation = dictate.Dictation(records.append, client=client, recorder=recorder, cleaner=cleaner)
    dictation.feed(["start", "stop"]).join()
    dictation.run()
    return [r for r in records if r["event"] != "Level"]


def _outcome(text, cleaned=True, reason=None):
    return dictate.cleanup.Outcome(text, cleaned, reason, 0.1)


def test_cleanup_announces_itself_then_types_the_cleaned_text():
    cleaner = FakeCleaner(lambda text: _outcome("Hello there."))
    records = _run_cleaned(cleaner)
    events = [r["event"] for r in records]
    assert events == ["Listening", "Transcribing", "Ready", "Cleaning", "Dictated"]
    assert records[-1]["text"] == "Hello there."
    assert records[-1]["cleaned"] is True
    assert cleaner.prepared == 1


def test_a_refused_cleanup_types_the_raw_transcript():
    cleaner = FakeCleaner(lambda text: _outcome(text, cleaned=False, reason="timed out"))
    records = _run_cleaned(cleaner)
    assert records[-1]["text"] == "um hello there"
    assert records[-1]["cleaned"] is False


def test_cleanup_sees_the_text_before_replacements_and_replacements_still_apply(monkeypatch):
    monkeypatch.setattr(dictate.replacements, "load", lambda: {"hello": "HELLO"})
    cleaner = FakeCleaner(lambda text: _outcome("hello there"))
    records = _run_cleaned(cleaner)
    assert cleaner.seen == ["um hello there"]
    assert records[-1]["text"] == "HELLO there"


def test_the_vocabulary_corrects_spelling_before_replacements_run(monkeypatch):
    """A replacement keyed on the listed spelling has to see it, so correction goes first."""
    monkeypatch.setattr(dictate.vocabulary, "load", lambda: ["Hellow"])
    monkeypatch.setattr(dictate.replacements, "load", lambda: {"hellow": "HELLOW!"})
    cleaner = FakeCleaner(lambda text: _outcome(text), wants=False)
    records = _run_cleaned(cleaner)
    assert records[-1]["text"] == "um HELLOW! there"


def test_an_inactive_cleaner_costs_no_event_and_no_call():
    cleaner = FakeCleaner(None)
    records = _run_cleaned(cleaner)
    assert "Cleaning" not in [r["event"] for r in records]
    assert records[-1]["cleaned"] is False
    assert cleaner.seen == []


def test_a_transcript_with_nothing_to_fix_skips_the_request_and_the_pill_state():
    cleaner = FakeCleaner(lambda text: _outcome(text), wants=False)
    records = _run_cleaned(cleaner)
    assert "Cleaning" not in [r["event"] for r in records]
    assert records[-1]["text"] == "um hello there"
    assert cleaner.seen == []


def test_a_cleanup_that_turns_itself_off_says_so_after_the_text():
    cleaner = FakeCleaner(lambda text: _outcome(text, cleaned=False, reason="http 401"))
    notice = "LLM cleanup off: the API key was rejected (http 401). Fix it in Settings."
    cleaner.notice = notice
    records = _run_cleaned(cleaner)
    assert [r["event"] for r in records[-2:]] == ["Dictated", "Notice"]
    assert records[-2]["text"] == "um hello there"
    assert records[-1]["message"] == notice
    assert (
        _run_cleaned(FakeCleaner(lambda text: _outcome("hello there")))[-1]["event"] == "Dictated"
    )


SET = dictate.cleanup.Settings(budget_s=0.5, mode="always")


def _file_cleaner(transport, clock=lambda: 0.0, load=lambda: SET):
    loaded = [load]
    cleaner = dictate._FileCleaner(
        load=lambda: loaded[0](),
        transport=transport,
        breaker=dictate.cleanup.Breaker(clock),
        warm=lambda: None,
    )
    return cleaner, loaded


def _press(cleaner):
    cleaner.prepare()
    if not cleaner.active:
        return None
    return cleaner("um hello there")


@pytest.mark.usefixtures("whisper_default")
def test_a_missing_model_stops_cleanup_until_it_is_downloaded():
    """#87: a setup failure cost every dictation a round trip, and said nothing."""
    calls = []

    def answer(settings, text):
        calls.append(text)
        return "hello there"

    cleaner, loaded = _file_cleaner(
        answer, load=lambda: dataclasses.replace(SET, model_ready=False)
    )
    assert _press(cleaner).reason == "model missing"
    assert "isn't downloaded" in cleaner.take_notice()
    assert _press(cleaner) is None and _press(cleaner) is None
    assert cleaner.take_notice() is None
    assert calls == []
    loaded[0] = lambda: SET
    assert _press(cleaner).cleaned
    assert calls == ["um hello there"]


def test_a_model_that_cleans_as_it_decodes_needs_no_cleanup_model(monkeypatch, tmp_path):
    path = tmp_path / "language.json"
    monkeypatch.setattr(dictate.config, "LANGUAGE_FILE", path)
    missing = dataclasses.replace(SET, model_ready=False)
    for model, runs in ((dictate.config.COHERE_MODEL, False), (dictate.config.CANARY_MODEL, True)):
        dictate.config.save_language("en", "transcribe", path, model=model)
        cleaner, _ = _file_cleaner(lambda s, t: t, load=lambda: missing)
        cleaner.prepare()
        assert cleaner.active is runs
        assert cleaner.take_notice() is None


def test_the_server_saying_the_model_is_missing_also_stops_cleanup():
    def missing(settings, text):
        raise dictate.cleanup.ModelNotReady("the cleanup model isn't downloaded")

    cleaner, _ = _file_cleaner(missing)
    assert _press(cleaner).reason == "model missing"
    assert cleaner.take_notice() is not None
    assert _press(cleaner) is None


def test_the_key_press_warms_the_model_only_when_cleanup_can_run():
    warmed = []
    for settings, expect in ((SET, 1), (dataclasses.replace(SET, model_ready=False), 0)):
        warmed.clear()
        cleaner = dictate._FileCleaner(
            load=lambda settings=settings: settings,
            transport=lambda s, t: t,
            warm=lambda: warmed.append(1),
        )
        cleaner.prepare()
        assert cleaner.active is (expect == 1) or not settings.model_ready
        for _ in range(100):
            if len(warmed) == expect:
                break
            time.sleep(0.01)
        assert len(warmed) == expect


def test_repeated_timeouts_pause_cleanup_then_one_request_probes():
    now = [0.0]
    calls = []

    def down(settings, text):
        calls.append(now[0])
        raise requests.ConnectionError("refused")

    cleaner, _ = _file_cleaner(down, clock=lambda: now[0])
    for _ in range(dictate.cleanup.STRIKES - 1):
        _press(cleaner)
        assert cleaner.take_notice() is None
    _press(cleaner)
    assert cleaner.take_notice() == "LLM cleanup paused for 10 min (unreachable)"
    assert _press(cleaner) is None
    now[0] = dictate.cleanup.COOLDOWN_S
    _press(cleaner)
    assert cleaner.take_notice() is not None, "one failed probe turns it straight back off"
    assert _press(cleaner) is None
    assert len(calls) == dictate.cleanup.STRIKES + 1


def test_a_refused_answer_is_not_a_service_error():
    cleaner, _ = _file_cleaner(lambda settings, text: "something else entirely")
    for _ in range(dictate.cleanup.STRIKES + 1):
        assert _press(cleaner).reason == "output changed words"
        assert cleaner.take_notice() is None


def test_a_success_clears_the_strikes():
    replies = iter(
        [requests.ConnectionError("x"), requests.ConnectionError("x"), "hello there"] * 2
    )

    def flaky(settings, text):
        reply = next(replies)
        if isinstance(reply, Exception):
            raise reply
        return reply

    cleaner, _ = _file_cleaner(flaky)
    for _ in range(6):
        assert _press(cleaner) is not None
        assert cleaner.take_notice() is None


def _fed(segmenter, signal):
    pieces = []
    for chunk in pcm.chunks(signal):
        cut = segmenter.add(chunk)
        if cut is not None:
            pieces.append(cut)
    return pieces, segmenter.finish()


def test_trailing_quiet_is_not_sent_to_the_decoder():
    """Reported 2026-10-11: a final decode of speech plus 2.5s of room added a sentence.

    Whisper writes text for noise. The piece keeps TRIM_PAD_S of context and no more.
    """
    speech = pcm.sine(220.0, 1.0, amplitude=0.1)
    room = pcm.noise(2.5, amplitude=0.004)
    _, final = _fed(dictate._Segmenter(), np.concatenate([speech, room]))
    seconds = final.size / config.SAMPLE_RATE_HZ
    assert 1.0 <= seconds <= 1.0 + config.TRIM_PAD_S + 0.2


def test_leading_quiet_is_trimmed_too():
    room = pcm.noise(1.5, amplitude=0.004)
    speech = pcm.sine(220.0, 1.0, amplitude=0.1)
    _, final = _fed(dictate._Segmenter(), np.concatenate([room, speech]))
    seconds = final.size / config.SAMPLE_RATE_HZ
    assert seconds <= 1.0 + config.TRIM_PAD_S + 0.2


def test_a_pause_inside_the_speech_is_kept():
    word = pcm.sine(220.0, 0.6, amplitude=0.1)
    gap = pcm.noise(0.8, amplitude=0.004)
    signal = np.concatenate([word, gap, word])
    _, final = _fed(dictate._Segmenter(), signal)
    assert final.size >= signal.size - 2 * int(0.3 * config.SAMPLE_RATE_HZ) - 1600


def test_characterization_a_recording_of_only_room_noise_is_not_decoded():
    """characterization: reported 2026-10-11, noise typed as sentences.

    Held key, nobody talking: 4s of ambient 0.011-0.028 rms. The fixed 0.002 gate
    called it speech, normalize() lifted it x2.7, and both Whisper models wrote a
    different sentence for every slice of it. A recording that never rises above its own
    quietest stretch is room noise and is not decoded. If this is "fixed" back to an
    absolute level, a quiet room's hiss is typed as words.
    """
    swing = np.concatenate(
        [pcm.noise(0.1, amplitude=a, seed=i + 1) for i, a in enumerate([0.02, 0.05] * 20)]
    )
    segmenter = dictate._Segmenter()
    pieces, final = _fed(segmenter, swing)
    assert segmenter.stationary
    assert final.size == 0
    assert pieces == []


def test_audio_is_kept_only_when_asked_and_never_crashes_a_dictation(monkeypatch, tmp_path):
    signal = pcm.sine(220.0, 1.0, amplitude=0.1)
    _run(["start", "stop"], signal=signal)
    assert not list(tmp_path.iterdir())
    monkeypatch.setenv("VINOWHISPER_DICTATE_AUDIO_DIR", str(tmp_path / "kept"))
    records, _, _ = _run(["start", "stop"], signal=signal)
    assert records[-1]["event"] == "Dictated"
    names = sorted(p.name.split("-", 2)[-1] for p in (tmp_path / "kept").iterdir())
    assert names == ["decoded.wav", "full.wav", "raw.wav"]
    monkeypatch.setenv("VINOWHISPER_DICTATE_AUDIO_DIR", "/proc/forbidden/kept")
    records, _, _ = _run(["start", "stop"], signal=signal)
    assert records[-1]["event"] == "Dictated"


def test_kept_audio_is_private_and_only_the_newest_are_kept(monkeypatch, tmp_path):
    """A recording of the user's voice: owner-only, and not an ever-growing archive."""
    import stat

    kept = tmp_path / "kept"
    monkeypatch.setenv("VINOWHISPER_DICTATE_AUDIO_DIR", str(kept))
    monkeypatch.setattr(dictate, "_KEPT_PIECES", 2)
    stamps = iter(f"20261011-0000{n:02d}" for n in range(10))
    monkeypatch.setattr(dictate.time, "strftime", lambda fmt: next(stamps))
    for _ in range(5):
        _run(["start", "stop"], signal=pcm.sine(220.0, 1.0, amplitude=0.1))
    files = sorted(kept.iterdir())
    assert len(files) == 6
    assert stat.S_IMODE(kept.stat().st_mode) == 0o700
    assert all(stat.S_IMODE(f.stat().st_mode) == 0o600 for f in files)
    assert files[-1].name.startswith("20261011-000004")


def test_characterization_a_quiet_remnant_after_a_cut_is_not_decoded():
    """characterization: reported 2026-10-11, 'Hello, my name's Jim.' typed with 'you'.

    0.34s of room after the last word (rms 0.016, over the fixed gate) decoded to
    "you" as a second piece. Whisper writes text for noise. Once a piece has been cut,
    a remainder with nothing above the noise floor is dropped, not decoded. A first
    and only piece is untouched: a soft speaker has nothing else to fall back on.
    """
    segmenter = dictate._Segmenter()
    speech = np.concatenate([pcm.sine(220.0, 5.2, amplitude=0.1), pcm.noise(0.4, amplitude=0.004)])
    pieces, final = _fed(segmenter, speech)
    assert len(pieces) == 1
    segmenter2 = dictate._Segmenter()
    tail = pcm.noise(0.34, amplitude=0.004)
    pieces2, final2 = _fed(segmenter2, np.concatenate([speech, tail]))
    assert len(pieces2) == 1
    assert final2.size == 0


def _room_noise(seconds: float, seed: int = 11) -> np.ndarray:
    """Machine-generated room noise that swings the way a real room does.

    A recorded room (2026-10-11) read 0.011-0.028 rms in 100ms steps, a 2.5x swing, and
    Whisper wrote a sentence for it. Uniform noise has rms amplitude / sqrt(3), so the
    per-100ms amplitude is drawn from 0.019-0.048 to land in that band. Nothing here is a
    recording of anyone.
    """
    state = seed
    steps = int(round(seconds * 10))
    out = []
    for step in range(steps):
        state = (1664525 * state + 1013904223) % 2**32
        amplitude = 0.019 + (state >> 8) % 1000 / 1000 * 0.029
        out.append(pcm.noise(0.1, amplitude=amplitude, seed=step + 1 + seed))
    return np.concatenate(out)


def test_characterization_room_noise_that_became_sentences_is_not_decoded():
    """characterization: reported 2026-10-11, a quiet room typed as sentences.

    4s of ambient noise (0.011-0.028 rms, no speech) that whisper-small.en and
    whisper-small each turned into a different sentence on every decode ("When you do
    back your leg...", "you"). The noise here is synthetic with the same swing; nothing
    in this repo is a recording of a person.
    """
    segmenter = dictate._Segmenter()
    pieces, final = _fed(segmenter, _room_noise(4.2))
    assert segmenter.stationary
    assert pieces == []
    assert final.size == 0


@pytest.mark.parametrize("seconds", [4.2, 0.34])
def test_that_room_noise_after_real_speech_is_still_dropped_and_the_speech_is_kept(seconds):
    speech = pcm.sine(220.0, 5.2, amplitude=0.1)
    gap = pcm.noise(0.4, amplitude=0.004)
    segmenter = dictate._Segmenter()
    pieces, final = _fed(segmenter, np.concatenate([speech, gap, _room_noise(seconds)]))
    assert len(pieces) == 1
    assert pieces[0].size >= pcm.samples_for(5.0)
    assert final.size == 0, segmenter.note()


def test_continuous_loud_speech_is_not_mistaken_for_room_noise():
    # No pause at all: the quietest stretch is itself speech, so a floor test alone fails.
    syllables = np.concatenate(
        [pcm.sine(200.0 + 40 * i, 0.25, amplitude=a) for i, a in enumerate([0.15, 0.2] * 8)]
    )
    segmenter = dictate._Segmenter()
    _, final = _fed(segmenter, syllables)
    assert not segmenter.stationary
    assert final.size > 0


def test_a_second_sentence_after_a_pause_is_decoded():
    first = pcm.sine(220.0, 5.2, amplitude=0.1)
    gap = pcm.noise(0.5, amplitude=0.004)
    second = pcm.sine(300.0, 1.5, amplitude=0.1)
    segmenter = dictate._Segmenter()
    pieces, final = _fed(segmenter, np.concatenate([first, gap, second]))
    assert len(pieces) == 1
    assert final.size >= second.size


@pytest.mark.parametrize(
    "command, action",
    [
        ("start", "start"),
        ("stop", "stop"),
        ("cancel", "cancel"),
        ("hands-free", "hands-free"),
        ("", "ignore"),
        ("typo", "unknown"),
    ],
)
def test_each_stdin_command_has_one_action(command, action):
    assert dictate.command_action(command, generation=3) == action


@pytest.mark.parametrize("signal", ["full", "quiet"])
def test_a_stop_the_recording_sent_itself_only_counts_for_its_own_recording(signal):
    assert dictate.command_action(f"{signal} 3", generation=3) == "stop"
    assert dictate.command_action(f"{signal} 2", generation=3) == "ignore"


def test_audio_is_too_little_to_decode_under_the_minimum_length_and_not_at_it():
    loud = config.SILENCE_RMS_THRESHOLD * 2
    assert dictate.too_little_to_decode(dictate.MIN_AUDIO_S - 0.01, loud)
    assert not dictate.too_little_to_decode(dictate.MIN_AUDIO_S, loud)


def test_audio_is_too_little_to_decode_under_the_silence_threshold_and_not_at_it():
    assert dictate.too_little_to_decode(2.0, config.SILENCE_RMS_THRESHOLD * 0.99)
    assert not dictate.too_little_to_decode(2.0, config.SILENCE_RMS_THRESHOLD)


def test_a_preview_is_due_at_the_interval_and_not_one_sample_before():
    interval = int(config.PREVIEW_EVERY_S * config.SAMPLE_RATE_HZ)
    assert dictate.preview_due(interval, quiet_s=0.0)
    assert not dictate.preview_due(interval - 1, quiet_s=0.0)


def test_no_preview_starts_in_a_pause():
    interval = int(config.PREVIEW_EVERY_S * config.SAMPLE_RATE_HZ)
    assert dictate.preview_due(interval, quiet_s=config.PREVIEW_QUIET_S - 0.01)
    assert not dictate.preview_due(interval, quiet_s=config.PREVIEW_QUIET_S)


def test_a_tail_is_worth_previewing_at_the_minimum_length_and_not_under_it():
    enough = pcm.sine(220.0, config.PREVIEW_MIN_S, amplitude=0.1)
    threshold = config.SILENCE_RMS_THRESHOLD
    assert dictate.worth_previewing(enough, threshold)
    assert not dictate.worth_previewing(enough[:-1], threshold)
    assert not dictate.worth_previewing(pcm.silence(config.PREVIEW_MIN_S), threshold)


def test_the_opening_is_scored_only_once_the_noise_floor_is_known():
    count = dictate.SilenceCount()
    count.hold(1600, 0.1)
    count.hold(1600, 0.001)
    assert (count.speech, count.quiet) == (0, 0)
    count.score(threshold=0.01)
    assert (count.speech, count.quiet) == (1600, 1600)
    count.score(threshold=0.01)
    assert (count.speech, count.quiet) == (1600, 1600)


def test_speech_resets_the_quiet_count():
    count = dictate.SilenceCount()
    count.hold(1600, 0.001)
    count.hold(1600, 0.1)
    count.score(threshold=0.01)
    assert (count.speech, count.quiet) == (1600, 0)


def test_hands_free_needs_the_minimum_speech_and_then_the_full_silence():
    heard = int(config.HANDS_FREE_MIN_SPEECH_S * config.SAMPLE_RATE_HZ)
    silence = int(config.HANDS_FREE_SILENCE_S * config.SAMPLE_RATE_HZ)

    def count(speech: int, quiet: int) -> bool:
        counted = dictate.SilenceCount()
        counted.hold(speech, 0.1)
        counted.hold(quiet, 0.0)
        counted.score(threshold=0.01)
        return counted.speech_then_silence

    assert count(heard, silence)
    assert not count(heard - 1, silence)
    assert not count(heard, silence - 1)


def test_a_replacement_phrase_split_across_two_pieces_still_matches(monkeypatch):
    monkeypatch.setattr(dictate.replacements, "load", lambda: {"new line": "NEWLINE"})
    signal = np.concatenate([_speech_with_pauses(1), pcm.sine(220.0, 2.0, amplitude=0.1)])
    client = FakeClient(script=["first new", "line second"])
    records, _, client = _run(["start", "stop"], signal=signal, client=client)
    assert len(client.decoded) == 2
    assert records[-1]["text"] == "first NEWLINE second"


def test_a_decode_that_raises_is_a_transcription_error_and_a_dead_server_names_the_doctor():
    assert dictate._decode_error(ValueError("boom"))["message"] == "Transcription failed: boom"
    unreachable = dictate._decode_error(requests.ConnectionError("refused"))
    assert "vinowhisper-doctor" in unreachable["message"]
