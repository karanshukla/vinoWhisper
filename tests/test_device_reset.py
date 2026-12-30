"""An NPU reset (ZE_RESULT_ERROR_DEVICE_LOST) mid-request: reload, and if the
device doesn't come back, fall back rather than retry it on every request."""

import sys
import time
from types import ModuleType

import numpy as np
import pytest

from vinowhisper import config, devices, failures
from vinowhisper.transcriber import WhisperTranscriber

LOST = "Exception from src/plugins/intel_npu: L0 zeFenceHostSynchronize result: ZE_RESULT_ERROR_DEVICE_LOST"
INVENTORY = [devices.Device("NPU", "NPU"), devices.Device("CPU", "CPU")]


@pytest.fixture
def world(monkeypatch, tmp_path):
    """A fake openvino_genai: `down` devices fail to build a pipeline, and the
    first generate on the NPU loses the device."""
    state = {"down": set(), "built": [], "lose_next": True}

    class Pipeline:
        def __init__(self, model_dir, device, **kwargs):
            if device in state["down"]:
                raise RuntimeError(f"{device}: {LOST}")
            self.device = device
            state["built"].append(device)

        def generate(self, samples, streamer, **kwargs):
            if self.device == "NPU" and state["lose_next"]:
                state["lose_next"] = False
                raise RuntimeError(LOST)
            streamer(f"hello from {self.device}")

    genai = ModuleType("openvino_genai")
    genai.WhisperPipeline = Pipeline
    monkeypatch.setitem(sys.modules, "openvino_genai", genai)
    monkeypatch.setattr(devices, "available", lambda: INVENTORY)
    monkeypatch.setattr(config, "FAILED_DEVICES_FILE", tmp_path / "failed-devices.json")
    monkeypatch.setattr(config, "model_dir", lambda kind, multilingual: tmp_path)
    monkeypatch.setattr(WhisperTranscriber, "_check_export", lambda self, kind, model_dir: None)
    return state


def transcribe(t):
    return "".join(t.transcribe_stream(np.zeros(16000, dtype=np.float32)))


def test_a_reset_reloads_on_the_same_device_and_marks_nothing(world):
    t = WhisperTranscriber(device="auto")
    t.load()
    assert transcribe(t) == "hello from NPU"
    assert world["built"] == ["NPU", "NPU"]
    assert failures.load() == {}


def test_a_device_that_does_not_come_back_falls_back_for_this_run(world):
    t = WhisperTranscriber(device="auto")
    t.load()
    world["down"].add("NPU")
    assert transcribe(t) == "hello from CPU"
    # The next request goes straight to the fallback, no NPU retry.
    assert transcribe(t) == "hello from CPU"
    assert world["built"] == ["NPU", "CPU"]
    # A reset says nothing about the NPU working: the next start tries it.
    assert failures.load() == {}


def test_a_picked_device_that_stays_gone_falls_back(world, capsys):
    t = WhisperTranscriber(device="NPU")
    t.load()
    world["down"].add("NPU")
    assert transcribe(t) == "hello from CPU"
    assert "You picked NPU" in t.selection.warnings[0]
    assert "WARNING: You picked NPU" in capsys.readouterr().err
    assert failures.load() == {}


def test_a_reset_with_nothing_to_fall_back_to_raises_the_load_error(world):
    t = WhisperTranscriber(device="NPU")
    t.load()
    world["down"].update({"NPU", "CPU"})
    with pytest.raises(RuntimeError, match="DEVICE_LOST"):
        transcribe(t)


@pytest.fixture
def endless(world, monkeypatch):
    """A model that generates until the streamer tells it to stop, or 500 pieces."""
    said = []

    def generate(self, samples, streamer, **kwargs):
        for n in range(500):
            said.append(n)
            if streamer(f"{n} "):
                return
            time.sleep(0.001)

    monkeypatch.setattr(sys.modules["openvino_genai"].WhisperPipeline, "generate", generate)
    return said


def test_a_client_that_hangs_up_stops_the_model(endless):
    t = WhisperTranscriber(device="auto")
    t.load()
    pieces = t.transcribe_stream(np.zeros(16000, dtype=np.float32))
    assert next(pieces) == "0 "
    pieces.close()

    assert len(endless) < 500
    assert not t._lock.locked()


def test_a_client_that_stays_gets_every_piece(endless):
    t = WhisperTranscriber(device="auto")
    t.load()
    assert transcribe(t).split() == [str(n) for n in range(500)]


@pytest.fixture
def looping(world, monkeypatch):
    """A model stuck on one phrase until the streamer tells it to stop, or 200 pieces."""
    said = []

    def generate(self, samples, streamer, **kwargs):
        for _ in range(200):
            said.append("thank you ")
            if streamer(said[-1]):
                return

    monkeypatch.setattr(sys.modules["openvino_genai"].WhisperPipeline, "generate", generate)
    return said


def test_a_looping_decode_is_cut_off_for_captions(looping):
    t = WhisperTranscriber(device="auto")
    t.load()
    heard = "".join(t.transcribe_stream(np.zeros(16000, dtype=np.float32), stop_loops=True))
    assert len(looping) < 20
    assert heard == "".join(looping)


# Dictation and files hear each piece once, so words after the loop would be lost for good.
def test_a_looping_decode_runs_on_for_dictation_and_files(looping):
    t = WhisperTranscriber(device="auto")
    t.load()
    transcribe(t)
    assert len(looping) == 200
