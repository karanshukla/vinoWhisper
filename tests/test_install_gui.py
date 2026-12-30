"""install.sh's --gui and --no-gui, run for real from a file:// release into a scratch home.
uv is a stub that installs stub commands; the stub vinowhisper-setup logs its arguments."""

import hashlib
import os
import shutil
import subprocess
from pathlib import Path

import pytest

from vinowhisper import wizard

ROOT = Path(__file__).resolve().parent.parent

pytestmark = [
    pytest.mark.skipif(shutil.which("bash") is None, reason="needs bash"),
    # install.sh refuses uid 0 on purpose ("run this as yourself, not root").
    pytest.mark.skipif(os.geteuid() == 0, reason="install.sh refuses to run as root"),
]

UV = """#!/bin/sh
[ "$1 $2" = "tool install" ] || exit 0
mkdir -p "$HOME/.local/bin"
cat > "$HOME/.local/bin/vinowhisper-setup" <<'SETUP'
#!/bin/sh
echo "$*" >> "$HOME/setup.log"
for a in "$@"; do
    [ "$a" = --gui ] || continue
    for b in tray gui; do
        printf '#!/bin/sh\\n' > "$HOME/.local/bin/vinowhisper-$b"
        chmod +x "$HOME/.local/bin/vinowhisper-$b"
    done
done
SETUP
printf '#!/bin/sh\\n' > "$HOME/.local/bin/vinowhisper-server"
chmod +x "$HOME/.local/bin/vinowhisper-setup" "$HOME/.local/bin/vinowhisper-server"
"""


class Install:
    def __init__(self, tmp_path: Path):
        self.home = tmp_path / "home"
        self.release = tmp_path / "release"
        self.stubs = tmp_path / "stubs"
        for path in (self.home, self.release, self.stubs):
            path.mkdir()
        (self.stubs / "uv").write_text(UV, encoding="utf-8")
        (self.stubs / "uv").chmod(0o755)
        (self.release / "vinowhisper-9.9.9-py3-none-any.whl").write_text("wheel")
        shutil.copy(ROOT / "install.sh", self.release / "install.sh")
        sums = [
            f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n"
            for p in sorted(self.release.iterdir())
        ]
        (self.release / "SHA256SUMS").write_text("".join(sums))

    def __call__(self, *args: str) -> list[str]:
        """Run install.sh; returns what vinowhisper-setup was called with."""
        log = self.home / "setup.log"
        log.unlink(missing_ok=True)
        done = subprocess.run(
            ["bash", str(ROOT / "install.sh"), *args],
            env={
                "HOME": str(self.home),
                "PATH": f"{self.stubs}{os.pathsep}/usr/bin{os.pathsep}/bin",
                "VINOWHISPER_RELEASE_BASE": f"file://{self.release}",
            },
            capture_output=True,
            text=True,
        )
        assert done.returncode == 0, done.stderr
        return log.read_text().splitlines() if log.exists() else []

    @property
    def windows(self) -> list[str]:
        found = (self.home / ".local/bin").glob("vinowhisper-*")
        return sorted(p.name for p in found if p.name in ("vinowhisper-gui", "vinowhisper-tray"))


@pytest.fixture
def install(tmp_path):
    return Install(tmp_path)


BOTH = ["vinowhisper-gui", "vinowhisper-tray"]


def test_a_new_install_gets_the_overlay_and_then_the_rest_of_setup(install):
    assert install("--yes") == ["--gui --yes", "--yes --no-gui"]
    assert install.windows == BOTH


def test_a_new_dry_run_changes_nothing_for_the_overlay_either(install):
    assert install("--dry-run") == ["--gui --yes --dry-run", "--dry-run --no-gui"]


def test_a_new_no_gui_install_tells_setup_to_skip_the_overlay(install):
    assert install("--no-gui", "--yes") == ["--yes --no-gui"]
    assert install.windows == []


def test_an_upgrade_keeps_the_overlay_or_its_absence(install):
    install("--no-gui")
    assert install() == []
    assert install.windows == []
    assert install("--gui") == ["--gui --yes"]
    assert install() == ["--gui --yes"]
    assert install.windows == BOTH


def test_no_gui_removes_the_overlay_and_its_entries(install):
    install("--gui")
    entry = install.home / ".local/share/applications/io.github.karanshukla.vinowhisper.desktop"
    login = install.home / ".config/autostart/io.github.karanshukla.vinowhisper.desktop"
    for path in (entry, login):
        path.parent.mkdir(parents=True)
        path.touch()
    assert install("--no-gui") == []
    assert install.windows == []
    assert not entry.exists() and not login.exists()


@pytest.mark.parametrize(("gui", "offered"), [(True, True), (False, False)])
def test_setup_offers_the_overlay_unless_no_gui(monkeypatch, gui, offered):
    monkeypatch.setenv("WAYLAND_DISPLAY", "wayland-0")
    monkeypatch.setattr(wizard.devices, "hardware", lambda: [])
    setup = wizard.Wizard(dry_run=True, gui=gui)
    setup.flatpak = False
    steps: list[str] = []
    monkeypatch.setattr(setup, "step", lambda name, *_args, **_kw: steps.append(name))
    monkeypatch.setattr(setup, "_report", lambda: 0)
    setup.run_all()
    assert ("Desktop overlay (optional)" in steps) is offered


@pytest.mark.parametrize("exported", [False, True])
def test_the_checkout_installer_keeps_the_export_tools_but_never_adds_them(tmp_path, exported):
    checkout, stubs = tmp_path / "checkout", tmp_path / "stubs"
    (checkout / ".git").mkdir(parents=True)
    stubs.mkdir()
    (stubs / "uv").write_text("#!/bin/sh\n")
    (stubs / "uv").chmod(0o755)
    if exported:
        optimum = checkout / ".venv/bin/optimum-cli"
        optimum.parent.mkdir(parents=True)
        optimum.touch(0o755)
    done = subprocess.run(
        ["bash", str(ROOT / "scripts/install.sh"), "--dry-run", "--no-gui", "--no-setup"]
        + ["--ref", "main", "--dir", str(checkout)],
        env={"HOME": str(tmp_path), "PATH": f"{stubs}{os.pathsep}/usr/bin{os.pathsep}/bin"},
        capture_output=True,
        text=True,
    )
    assert done.returncode == 0, done.stderr
    [sync] = [line for line in done.stdout.splitlines() if "uv sync --locked" in line]
    assert ("--extra export" in sync) is exported
