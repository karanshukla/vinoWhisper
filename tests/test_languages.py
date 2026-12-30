"""French, German and Spanish: the multilingual model, picked by --language.

Checked 2026-10-06 on the CPU device with OpenVINO/whisper-small-int8-ov and
synthetic (espeak-ng) speech: the pipeline transcribes fr/de/es, takes a forced
language, auto-detects it, and its translate task turns them into English. None
of that touched an NPU, and the NPU export of the multilingual model has never
been built, so export_checks.json has no entry for it yet.
"""

import sys
from types import ModuleType, SimpleNamespace

import numpy as np
import pytest

from vinowhisper import config, devices, doctor, integrity, wizard
from vinowhisper import source as model_source
from vinowhisper.transcriber import WhisperTranscriber


def test_english_keeps_the_english_only_model():
    assert not config.is_multilingual("en")
    assert config.model_dir("NPU") == config.MODEL_DIR
    assert config.model_dir("CPU") == config.STATEFUL_MODEL_DIR
    assert config.model_id() == config.MODEL_ID


@pytest.mark.parametrize("language", ["fr", "de", "es", "auto"])
def test_any_other_language_needs_the_multilingual_model(language):
    assert config.is_multilingual(language)
    assert config.model_dir("NPU", True) == config.MULTILINGUAL_MODEL_DIR
    assert config.model_dir("GPU", True) == config.MULTILINGUAL_STATEFUL_MODEL_DIR
    assert config.MULTILINGUAL_MODEL_DIR != config.MODEL_DIR


def test_the_multilingual_exports_never_share_a_directory_with_the_english_ones():
    dirs = {
        config.MODEL_DIR,
        config.STATEFUL_MODEL_DIR,
        config.MULTILINGUAL_MODEL_DIR,
        config.MULTILINGUAL_STATEFUL_MODEL_DIR,
    }
    assert len(dirs) == 4


@pytest.mark.parametrize(
    ("language", "task"),
    [("xx", "transcribe"), ("fr", "summarise"), ("en", "translate")],
)
def test_nonsense_choices_are_refused(language, task):
    with pytest.raises(ValueError):
        config.check_language(language, task)


@pytest.mark.parametrize("language", ["fr", "de", "es", "auto"])
def test_translate_is_allowed_from_any_foreign_language(language):
    config.check_language(language, "translate")


def test_the_english_model_gets_no_language_or_task_tokens():
    # whisper-small.en has neither, and the pipeline refuses them.
    assert WhisperTranscriber(language="en").generate_options() == {}


def test_a_named_language_is_forced_with_its_whisper_token():
    options = WhisperTranscriber(language="fr").generate_options()
    assert options == {"task": "transcribe", "language": "<|fr|>"}


def test_auto_leaves_detection_to_the_model():
    assert WhisperTranscriber(language="auto").generate_options() == {"task": "transcribe"}


def test_translate_is_passed_through():
    options = WhisperTranscriber(language="de", task="translate").generate_options()
    assert options == {"task": "translate", "language": "<|de|>"}


def test_the_transcriber_loads_the_multilingual_export_and_names_it_when_missing(tmp_path):
    transcriber = WhisperTranscriber(language="es")
    with pytest.raises(FileNotFoundError) as excinfo:
        transcriber._check_export("CPU", tmp_path / "absent")
    message = str(excinfo.value)
    assert "no stateful model export" in message
    assert config.export_command("stateful", multilingual=True) in message


@pytest.mark.parametrize(
    "language, expected", [("auto", "de"), ("fr", ""), (config.DEFAULT_LANGUAGE, "")]
)
def test_only_auto_mode_reports_the_language_whisper_heard(
    monkeypatch, tmp_path, language, expected
):
    """Measured 2026-11-13 on the NPU (StaticWhisperPipeline, OpenVINO GenAI 2026.4.1):
    result.language is the bare code ("de"), with or without a streamer, and under
    translate too. A forced language comes back as itself, so it says nothing."""

    class Pipeline:
        def __init__(self, model_dir, device, **kwargs):
            pass

        def generate(self, samples, streamer, **kwargs):
            streamer("Guten Tag")
            return SimpleNamespace(language="de" if language == "auto" else language)

    genai = ModuleType("openvino_genai")
    genai.WhisperPipeline = Pipeline
    monkeypatch.setitem(sys.modules, "openvino_genai", genai)
    monkeypatch.setattr(config, "FAILED_DEVICES_FILE", tmp_path / "failed-devices.json")
    monkeypatch.setattr(config, "model_dir", lambda kind, multilingual: tmp_path)
    monkeypatch.setattr(WhisperTranscriber, "_check_export", lambda self, kind, model_dir: None)
    monkeypatch.setattr(devices, "available", lambda: [devices.Device("CPU", "CPU")])
    transcriber = WhisperTranscriber(language=language)
    transcriber.select_device()
    transcriber.load()

    heard: list[str] = []
    samples = np.zeros(config.SAMPLE_RATE_HZ, dtype=np.float32)
    assert "".join(transcriber.transcribe_stream(samples, heard=heard.append)) == "Guten Tag"
    assert heard == ([expected] if expected else [])


def test_describe_reports_the_language_and_task():
    info = WhisperTranscriber(language="fr", task="translate").describe()
    assert (info["language"], info["task"]) == ("fr", "translate")


def test_the_token_cap_has_more_room_for_multilingual_speech_and_stays_below_the_limit():
    english = config.max_new_tokens(config.WINDOW_S)
    foreign = config.max_new_tokens(config.WINDOW_S, multilingual=True)
    assert foreign > english
    assert foreign < config.WHISPER_MAX_TOKENS / 2
    assert config.max_new_tokens(config.MAX_WINDOW_S, True) <= config.WHISPER_MAX_TOKENS


@pytest.mark.usefixtures("whisper_default")
def test_the_server_takes_language_and_task(monkeypatch, tmp_path):
    # Flask is a runtime dependency, not a dev one, so CI has no server module.
    server = pytest.importorskip("vinowhisper.server")
    monkeypatch.setattr(config, "LANGUAGE_FILE", tmp_path / "absent.json")
    args = server._parse_args(["--language", "de", "--task", "translate"])
    assert (args.language, args.task) == ("de", "translate")
    defaults = server._parse_args([])
    assert (defaults.language, defaults.task) == ("en", "transcribe")


def test_the_server_rejects_translating_english(capsys):
    server = pytest.importorskip("vinowhisper.server")
    with pytest.raises(SystemExit):
        server._parse_args(["--language", "en", "--task", "translate"])
    assert "translate" in capsys.readouterr().err


def test_the_language_file_round_trips(tmp_path):
    path = tmp_path / "vinowhisper/language.json"
    config.save_language("fr", "translate", path)
    assert config.load_language(path) == ("fr", "translate", "whisper-small")


@pytest.mark.parametrize(
    "text",
    ["", "not json", "[]", '{"language": "xx"}', '{"language": "en", "task": "translate"}'],
)
def test_a_missing_or_bad_language_file_means_english_not_a_dead_server(tmp_path, text):
    path = tmp_path / "language.json"
    if text:
        path.write_text(text)
    assert config.load_language(path) == ("en", "transcribe", config.DEFAULT_MODEL)


def test_a_new_install_runs_cohere(tmp_path):
    path = tmp_path / "language.json"
    assert config.load_language(path) == ("en", "transcribe", config.COHERE_MODEL)
    assert wizard.Wizard(assume_yes=True).model == config.COHERE_MODEL


@pytest.mark.parametrize(
    "export",
    [
        "MODEL_DIR",
        "STATEFUL_MODEL_DIR",
        "MULTILINGUAL_MODEL_DIR",
        "MULTILINGUAL_STATEFUL_MODEL_DIR",
    ],
)
def test_characterization_an_exported_whisper_outranks_the_default(tmp_path, export):
    """characterization: with no model saved, a Whisper export on disk wins over the default.

    Setup and the tray only write language.json when a choice is made, so an install from
    before Cohere was the default often has no file, or one with no model in it. Reading
    either as Cohere would stop its captions on a model it never downloaded, and drop a
    saved translate that Cohere cannot do.
    """
    directory = getattr(config, export)
    directory.mkdir(parents=True)
    path = tmp_path / "language.json"
    assert config.load_language(path)[2] == config.COHERE_MODEL, "an empty directory is no export"
    (directory / "openvino_encoder_model.xml").touch()
    assert config.load_language(path) == ("en", "transcribe", config.WHISPER_MODEL)
    path.write_text('{"language": "fr", "task": "translate"}')
    assert config.load_language(path) == ("fr", "translate", config.WHISPER_MODEL)
    config.save_language("fr", "transcribe", path, model=config.COHERE_MODEL)
    assert config.load_language(path)[2] == config.COHERE_MODEL, "a saved choice wins"


def test_flags_beat_the_file(monkeypatch, tmp_path):
    path = tmp_path / "language.json"
    config.save_language("fr", "translate", path)
    monkeypatch.setattr(config, "LANGUAGE_FILE", path)
    assert config.resolve_language(None, None) == ("fr", "translate", "whisper-small")
    assert config.resolve_language("de", None) == ("de", "transcribe", "whisper-small")
    assert config.resolve_language(None, "transcribe") == ("fr", "transcribe", "whisper-small")
    assert config.resolve_language("en", None) == ("en", "transcribe", "whisper-small")


def test_the_server_reads_the_saved_choice(monkeypatch, tmp_path):
    server = pytest.importorskip("vinowhisper.server")
    path = tmp_path / "language.json"
    config.save_language("es", "translate", path)
    monkeypatch.setattr(config, "LANGUAGE_FILE", path)
    args = server._parse_args([])
    assert (args.language, args.task) == ("es", "translate")


def test_setup_writes_the_language_only_when_asked(monkeypatch, tmp_path):
    path = tmp_path / "language.json"
    monkeypatch.setattr(config, "LANGUAGE_FILE", path)
    assert wizard.Wizard(assume_yes=True).save_language().ok is True
    assert not path.exists()
    explicit = wizard.Wizard(
        assume_yes=True, language="de", task="translate", model=config.WHISPER_MODEL
    )
    assert explicit.save_language().ok is True
    assert config.load_language(path) == ("de", "translate", "whisper-small")
    assert explicit.multilingual


def test_a_plain_rerun_keeps_what_the_tray_chose(monkeypatch, tmp_path):
    path = tmp_path / "language.json"
    config.save_language("fr", "transcribe", path)
    monkeypatch.setattr(config, "LANGUAGE_FILE", path)
    rerun = wizard.Wizard()
    assert (rerun.language, rerun.multilingual) == ("fr", True)


def test_the_wizard_exports_the_multilingual_model_for_a_foreign_language(tmp_path):
    argv = wizard.export_argv("npu", multilingual=True)
    assert config.MULTILINGUAL_MODEL_ID in argv
    assert str(config.MULTILINGUAL_MODEL_DIR) == argv[-1]
    assert "--disable-stateful" in argv
    stateful = wizard.export_argv("stateful", multilingual=True)
    assert stateful[-1] == str(config.MULTILINGUAL_STATEFUL_MODEL_DIR)


def test_the_english_export_command_is_unchanged():
    english = wizard.export_argv("npu")
    assert config.MODEL_ID in english
    assert english[-1] == str(config.MODEL_DIR)


def test_the_multilingual_source_is_pinned_like_the_english_one():
    source = model_source.load(config.MULTILINGUAL_MODEL_ID)
    assert source is not None
    assert len(source.revision) == 40
    assert "model.safetensors" in source.sha256
    assert all(len(digest) == 64 for digest in source.sha256.values())


def test_an_unchecked_multilingual_export_is_flagged_not_failed(tmp_path):
    # Nobody has exported it on the NPU yet (see the module docstring).
    result = integrity.verify(tmp_path, "npu", config.MULTILINGUAL_MODEL_ID)
    assert result.status == integrity.UNCHECKED
    assert not result.severe


def test_the_doctor_ignores_an_export_nobody_made(monkeypatch, tmp_path):
    monkeypatch.setattr(config, "MULTILINGUAL_MODEL_DIR", tmp_path / "a")
    monkeypatch.setattr(config, "MULTILINGUAL_STATEFUL_MODEL_DIR", tmp_path / "b")
    labels = [result.label for result in doctor._models()]
    assert not [label for label in labels if "multilingual" in label]


def test_saving_the_language_replaces_the_file_rather_than_rewriting_it(tmp_path):
    # The server can start mid-save; a torn file would read as English.
    path = tmp_path / "language.json"
    config.save_language("fr", "transcribe", path)
    before = path.stat().st_ino
    config.save_language("de", "translate", path)
    assert path.stat().st_ino != before
    assert config.load_language(path) == ("de", "translate", "whisper-small")
    assert [p.name for p in tmp_path.iterdir()] == ["language.json"]


def test_saving_the_language_through_a_symlink_keeps_the_link(tmp_path):
    real = tmp_path / "dotfiles/language.json"
    config.save_language("fr", "transcribe", real)
    link = tmp_path / "language.json"
    link.symlink_to(real)
    config.save_language("es", "transcribe", link)
    assert link.is_symlink()
    assert config.load_language(real) == ("es", "transcribe", "whisper-small")


def test_a_failed_language_save_leaves_no_partial_file(tmp_path, monkeypatch):
    path = tmp_path / "language.json"
    config.save_language("fr", "transcribe", path)

    def refuse(*_args):
        raise OSError("disk full")

    monkeypatch.setattr(config.os, "replace", refuse)
    with pytest.raises(OSError):
        config.save_language("de", "transcribe", path)
    assert [p.name for p in tmp_path.iterdir()] == ["language.json"]
    assert config.load_language(path) == ("fr", "transcribe", "whisper-small")
