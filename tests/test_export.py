"""The model export as an optional extra, and the wizard's way into it.

Only the one-time export uses optimum and transformers, and optimum brings
torch. Until 2026-09-12 they were runtime dependencies, so every install
carried torch and resolved transformers 5.5.4, whose NPU export fails at
generate(), which made `vinowhisper-setup` fail at the model step on a fresh
machine.
"""

import sys
import tomllib
from pathlib import Path

import pytest

from vinowhisper import config, devices, wizard

ROOT = Path(__file__).resolve().parent.parent


def _project() -> dict:
    return tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))["project"]


def test_optimum_is_not_a_runtime_dependency():
    assert not [
        dep for dep in _project()["dependencies"] if dep.startswith(("optimum", "transformers"))
    ]


def test_characterization_the_export_extra_holds_transformers_below_5_4():
    """characterization: transformers is held back, on purpose, in the export extra.

    Bisected on hardware 2026-09-04: from 5.4.0 on, the decoder graph no longer
    names the internal cache_position tensor that the NPU static pipeline looks
    up, so the export builds and generate() fails. Removing the cap makes a
    fresh `vinowhisper-setup` export a model the digest check calls known_bad.
    Lift it when a transformers release exports a working decoder again.
    """
    extra = _project()["optional-dependencies"]["export"]
    assert "optimum[openvino]" in extra
    assert "transformers<5.4" in extra


def use_cpu(monkeypatch, tmp_path):
    cpu = devices.Device(name="CPU", kind="CPU", full_name="fake")
    monkeypatch.setattr(devices, "available", lambda: [cpu])
    monkeypatch.setattr(config, "STATEFUL_MODEL_DIR", tmp_path / "stateful")


@pytest.mark.usefixtures("whisper_default")
def test_a_missing_optimum_offers_the_extra_instead_of_a_doomed_export(
    monkeypatch, tmp_path, capsys
):
    use_cpu(monkeypatch, tmp_path)
    monkeypatch.setattr(wizard, "optimum_cli", lambda: None)
    outcome = wizard.Wizard(dry_run=True).check_model()
    out = capsys.readouterr().out
    assert outcome.ok is None
    assert "export" in outcome.summary
    assert "vinowhisper[export]" in out or "--extra export" in out
    assert "optimum-cli export" not in out


@pytest.mark.usefixtures("whisper_default")
def test_the_export_runs_the_optimum_cli_it_found(monkeypatch, tmp_path, capsys):
    use_cpu(monkeypatch, tmp_path)
    monkeypatch.setattr(wizard, "optimum_cli", lambda: "/venv/bin/optimum-cli")
    wizard.Wizard(dry_run=True).check_model()
    assert "/venv/bin/optimum-cli export openvino" in capsys.readouterr().out


def test_a_checkout_installs_the_extra_with_uv_sync(monkeypatch, tmp_path):
    script = tmp_path / "convert_model.sh"
    script.write_text("")
    monkeypatch.setattr(config, "CONVERT_SCRIPT", script)
    monkeypatch.setattr(wizard.shutil, "which", lambda name: f"/usr/bin/{name}")
    assert wizard.export_extra_argv()[1:4] == ["sync", "--extra", "export"]


def test_a_wheel_install_pins_the_extra_to_this_version(monkeypatch, tmp_path):
    monkeypatch.setattr(config, "CONVERT_SCRIPT", tmp_path / "absent.sh")
    monkeypatch.setattr(wizard, "_has_pip", lambda: True)
    argv = wizard.export_extra_argv()
    assert argv[:4] == [sys.executable, "-m", "pip", "install"]
    assert argv[-1] == f"vinowhisper[export]=={wizard.package_version()}"


def test_a_wheel_install_takes_cpu_torch(monkeypatch, tmp_path):
    """PyPI's Linux torch pulls in CUDA, a few GB the CPU-side export never uses."""
    monkeypatch.setattr(config, "CONVERT_SCRIPT", tmp_path / "absent.sh")
    monkeypatch.setattr(wizard.shutil, "which", lambda name: f"/usr/bin/{name}")
    monkeypatch.setattr(wizard, "_has_pip", lambda: True)
    assert "https://download.pytorch.org/whl/cpu" in wizard.export_extra_argv()
    monkeypatch.setattr(wizard, "_has_pip", lambda: False)
    argv = wizard.export_extra_argv()
    assert argv[argv.index("--torch-backend") + 1] == "cpu"


def test_a_venv_without_pip_goes_through_uv(monkeypatch, tmp_path):
    """uv-created venvs have no pip, and `python -m pip` would just fail."""
    monkeypatch.setattr(config, "CONVERT_SCRIPT", tmp_path / "absent.sh")
    monkeypatch.setattr(wizard, "_has_pip", lambda: False)
    monkeypatch.setattr(wizard.shutil, "which", lambda name: f"/usr/bin/{name}")
    argv = wizard.export_extra_argv()
    assert argv[1:5] == ["pip", "install", "--python", sys.executable]


def test_optimum_cli_is_found_beside_the_interpreter_before_path(monkeypatch, tmp_path):
    """A symlinked vinowhisper-setup runs without the venv's bin/ on PATH."""
    (tmp_path / "python").write_text("")
    (tmp_path / "optimum-cli").write_text("")
    monkeypatch.setattr(wizard.sys, "executable", str(tmp_path / "python"))
    monkeypatch.setattr(wizard.shutil, "which", lambda name: None)
    assert wizard.optimum_cli() == str(tmp_path / "optimum-cli")


def test_the_export_writes_its_temporary_files_off_tmp(monkeypatch, tmp_path):
    """optimum writes a full-size intermediate to $TMPDIR; on tmpfs /tmp that is RAM (#124)."""
    monkeypatch.setattr(config, "EXPORT_TMP_ROOT", tmp_path / "export-tmp")
    seen = {}

    def execute(argv, env=None):
        seen["env"] = env
        seen["existed"] = Path(env["TMPDIR"]).is_dir()
        return True

    w = wizard.Wizard(dry_run=True)
    monkeypatch.setattr(w, "execute", execute)
    assert w.export(["optimum-cli"])
    tmpdir = Path(seen["env"]["TMPDIR"])
    assert tmpdir.parent == tmp_path / "export-tmp"
    assert seen["existed"]
    assert not tmpdir.exists()
    assert seen["env"]["HF_HUB_OFFLINE"] == "1"


def test_the_temporary_directory_is_removed_when_the_export_fails(monkeypatch, tmp_path):
    monkeypatch.setattr(config, "EXPORT_TMP_ROOT", tmp_path / "export-tmp")
    w = wizard.Wizard(dry_run=True)
    monkeypatch.setattr(w, "execute", lambda argv, env=None: False)
    assert not w.export(["optimum-cli"])
    assert list((tmp_path / "export-tmp").iterdir()) == []


@pytest.mark.usefixtures("whisper_default")
def test_the_dry_run_says_where_temporary_files_go(monkeypatch, tmp_path, capsys):
    use_cpu(monkeypatch, tmp_path)
    monkeypatch.setattr(config, "EXPORT_TMP_ROOT", tmp_path / "export-tmp")
    monkeypatch.setattr(wizard, "optimum_cli", lambda: "/venv/bin/optimum-cli")
    wizard.Wizard(dry_run=True).check_model()
    assert f"TMPDIR={tmp_path / 'export-tmp'}" in capsys.readouterr().out


def test_the_memory_cap_is_a_user_scope_below_available_memory(monkeypatch):
    monkeypatch.setattr(wizard, "_has_systemd", lambda: True)
    monkeypatch.setattr(wizard.shutil, "which", lambda name: f"/usr/bin/{name}")
    argv = wizard.memory_cap_argv()
    if argv:
        assert argv[:4] == ["systemd-run", "--user", "--scope", "--quiet"]
        assert any(arg.startswith("MemoryMax=") for arg in argv)


def test_no_systemd_means_no_memory_cap(monkeypatch):
    monkeypatch.setattr(wizard, "_has_systemd", lambda: False)
    assert wizard.memory_cap_argv() == []


def test_the_convert_script_sets_tmpdir_off_tmp():
    script = (ROOT / "scripts" / "convert_model.sh").read_text(encoding="utf-8")
    assert 'TMPDIR="$EXPORT_TMP"' in script
    assert "trap 'rm -rf \"$EXPORT_TMP\"' EXIT" in script
