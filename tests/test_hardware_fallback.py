import sys
from pathlib import Path
from types import ModuleType

import pytest

from vinowhisper import config, devices, failures


def test_llm_candidates_skips_failed_devices_in_auto_mode(monkeypatch, tmp_path):
    if "requests" not in sys.modules:
        try:
            import requests  # noqa: F401
        except ImportError:
            stub = ModuleType("requests")
            stub.Session = object  # type: ignore[attr-defined]
            monkeypatch.setitem(sys.modules, "requests", stub)

    from vinowhisper import llm

    inventory = [
        devices.Device("NPU", "NPU"),
        devices.Device("GPU.0", "GPU"),
        devices.Device("CPU", "CPU"),
    ]
    monkeypatch.setattr(devices, "available", lambda: inventory)
    monkeypatch.setattr(config, "FAILED_DEVICES_FILE", tmp_path / "failed.json")

    assert llm._candidates("auto") == ["NPU", "GPU.0", "CPU"]

    failures.record("NPU", "compile error")
    assert llm._candidates("auto") == ["GPU.0", "CPU"]
    # Explicit device is still tried even if recorded failed.
    assert llm._candidates("NPU") == ["NPU"]


def test_doctor_respects_saved_device(monkeypatch, tmp_path):
    pytest.importorskip("numpy")
    from vinowhisper import doctor

    inventory = [
        devices.Device("NPU", "NPU"),
        devices.Device("GPU.0", "GPU"),
        devices.Device("CPU", "CPU"),
    ]
    server_file = tmp_path / "server.json"
    monkeypatch.setattr(config, "SERVER_FILE", server_file)
    monkeypatch.setattr(devices, "available", lambda: inventory)

    config.save_device("GPU")
    result = doctor._selected_device(inventory)
    assert result.detail.startswith("GPU.0")


def test_canary_target_respects_saved_device(monkeypatch, tmp_path):
    pytest.importorskip("numpy")
    from vinowhisper import canary

    inventory = [
        devices.Device("NPU", "NPU"),
        devices.Device("GPU.0", "GPU"),
        devices.Device("CPU", "CPU"),
    ]
    server_file = tmp_path / "server.json"
    monkeypatch.setattr(config, "SERVER_FILE", server_file)
    monkeypatch.setattr(devices, "available", lambda: inventory)

    config.save_device("GPU")
    _, directory = canary._target()
    assert directory == config.CANARY_FP16_MODEL_DIR


def test_server_load_speech_model_falls_back_in_process(monkeypatch, tmp_path):
    pytest.importorskip("flask")
    pytest.importorskip("numpy")
    from vinowhisper import server
    from vinowhisper.transcriber import BaseTranscriber

    inventory = [
        devices.Device("NPU", "NPU"),
        devices.Device("GPU.0", "GPU"),
        devices.Device("CPU", "CPU"),
    ]
    monkeypatch.setattr(devices, "available", lambda: inventory)
    monkeypatch.setattr(config, "FAILED_DEVICES_FILE", tmp_path / "failed.json")

    tried: list[str] = []

    class FakeTranscriber(BaseTranscriber):
        def _default_model_dir(self, kind: str) -> Path:
            return tmp_path

        def _check_export(self, kind: str, model_dir: Path) -> None:
            pass

        def _build(self, selection: devices.Selection, model_dir: Path) -> None:
            tried.append(selection.device.name)
            if selection.device.name != "CPU":
                raise RuntimeError(f"{selection.device.name} compile failed")
            self._pipeline = object()

    fake = FakeTranscriber(device="auto")
    monkeypatch.setattr(server, "transcriber", fake)

    assert server._load_speech_model(config.WHISPER_MODEL) is True
    assert tried == ["NPU", "GPU.0", "CPU"]
    assert fake.device == "CPU"


def test_reload_after_reset_loops_through_all_remaining_fallbacks(monkeypatch, tmp_path):
    pytest.importorskip("numpy")
    from vinowhisper.transcriber import BaseTranscriber

    inventory = [
        devices.Device("NPU", "NPU"),
        devices.Device("GPU.0", "GPU"),
        devices.Device("CPU", "CPU"),
    ]
    monkeypatch.setattr(devices, "available", lambda: inventory)
    monkeypatch.setattr(config, "FAILED_DEVICES_FILE", tmp_path / "failed.json")

    tried: list[str] = []

    class FakeTranscriber(BaseTranscriber):
        def _default_model_dir(self, kind: str) -> Path:
            return tmp_path

        def _check_export(self, kind: str, model_dir: Path) -> None:
            pass

        def _build(self, selection: devices.Selection, model_dir: Path) -> None:
            tried.append(selection.device.name)
            if selection.device.name != "CPU":
                raise RuntimeError(f"{selection.device.name} failed")
            self._pipeline = object()

    fake = FakeTranscriber(device="auto")
    fake.selection = devices.select("auto", inventory=inventory)
    fake._reload_after_reset("ZE_RESULT_ERROR_DEVICE_LOST")

    assert tried == ["NPU", "GPU.0", "CPU"]
    assert fake.device == "CPU"
