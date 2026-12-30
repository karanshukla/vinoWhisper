import argparse
import importlib.util
import os
import shutil
import subprocess
import sys
import tempfile
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

import requests

from . import (
    capture,
    config,
    devices,
    distro,
    integrity,
    launch,
    overlay,
    ovfetch,
    sandbox,
    style,
)
from . import source as model_source
from .version import VERSION, package_version

BIN_DIR = Path.home() / ".local/bin"
COMPLETION_DIR = Path.home() / ".local/share/bash-completion/completions"
COMMANDS = (
    "caption",
    "dictate",
    "server",
    "replay",
    "doctor",
    "setup",
    "cleanup",
    "session",
    "canary",
    "cohere",
    "whisper",
    "transcribe",
)

# Keep in step with scripts/convert_model.sh.
EXPORT_TASK = "automatic-speech-recognition-with-past"
# Offline, so nothing fetches around the checked snapshot; CI=true is the converter's
# telemetry switch, since optimum-cli is another process (SECURITY.md).
_EXPORT_ENV = {"HF_HUB_OFFLINE": "1", "CI": "true"}


@dataclass
class Outcome:
    ok: bool | None
    summary: str


class Wizard:
    def __init__(
        self,
        assume_yes: bool = False,
        dry_run: bool = False,
        device: str | None = None,
        language: str | None = None,
        task: str | None = None,
        model: str | None = None,
        gui: bool = True,
    ):
        self.assume_yes = assume_yes
        self.gui = gui
        self.dry_run = dry_run
        # Only an explicit choice is written; a plain re-run keeps the saved one.
        self.explicit_device = device is not None
        self.device = device or config.load_device()
        # Only an explicit choice is written; a plain re-run keeps what the tray chose.
        self.explicit_language = language is not None or task is not None or model is not None
        self.language, self.task, self.model = config.resolve_language(language, task, model)
        self.multilingual = config.is_multilingual(self.language, self.task)
        self.distro = distro.detect()
        self.flatpak = sandbox.flatpak_id() is not None
        self.failed: list[str] = []
        self.skipped: list[str] = []

    def say(self, text: str = "") -> None:
        style.emit(style.styled_line(text))

    def confirm(self, prompt: str) -> bool:
        if self.dry_run:
            return False
        if self.assume_yes:
            return True
        if not sys.stdin.isatty():
            self.say("  (non-interactive stdin without --yes; skipping)")
            return False
        try:
            style.emit("  ", (prompt, style.LABEL), (" [y/N] ", style.MUTED), end="")
            answer = input().strip().lower()
        except EOFError:
            return False
        return answer in ("y", "yes")

    def run(self, argv: list[str], why: str) -> bool:
        self.say(f"  $ {' '.join(argv)}")
        if not self.confirm(why):
            return False
        return self.execute(argv)

    def execute(self, argv: list[str], env: dict[str, str] | None = None) -> bool:
        try:
            subprocess.run(argv, check=True, env={**os.environ, **env} if env else None)
        except FileNotFoundError:
            self.say(f"  ✗ {argv[0]} not found")
            return False
        except subprocess.CalledProcessError as exc:
            self.say(f"  ✗ exited {exc.returncode}")
            return False
        return True

    def install_export_extra(self) -> bool:
        commands = export_extra_commands()
        for argv in commands:
            self.say(f"  $ {' '.join(argv)}")
        if not self.confirm("install it?"):
            return False
        return all(self.execute(argv) for argv in commands)

    def step(self, title: str, action: Callable[[], Outcome], optional: bool = False) -> None:
        style.emit()
        style.emit(("── ", style.MUTED), (title, style.HEADING))
        outcome = action()
        marker, color = {
            True: ("✓", style.OK),
            False: ("✗", style.FAIL),
            None: ("…", style.WARN),
        }[outcome.ok]
        style.emit(
            "  ", (marker, color), " ", (outcome.summary, color if outcome.ok is False else "")
        )
        if outcome.ok is False:
            self.failed.append(title)
        elif outcome.ok is None and not optional:
            self.skipped.append(title)

    def check_python(self) -> Outcome:
        version = sys.version_info
        text = f"{version.major}.{version.minor}.{version.micro}"
        if version[:2] == (3, 14):
            return Outcome(False, f"Python {text} cannot export the model; use 3.13 or older")
        return Outcome(True, f"Python {text} at {sys.executable}")

    def check_audio(self) -> Outcome:
        backends = capture.available_backends()
        if backends:
            active = backends[0]
            extra = "" if active.supports_app_capture else " (no per-application capture)"
            return Outcome(True, f"{active.record} found ({active.name} backend{extra})")

        self.say("  No capture tool installed. PipeWire is preferred; PulseAudio also works.")
        command = distro.install_command(distro.AUDIO_PIPEWIRE, self.distro)
        if command is None:
            for line in distro.remediation(distro.AUDIO_PIPEWIRE, self.distro).lines():
                self.say(line)
            return Outcome(None, "install a capture tool manually, then re-run")
        if self.run(command.split(), "install it?"):
            if distro.install_needs_reboot(self.distro):
                return Outcome(None, "capture tool added to the next boot; reboot, then re-run")
            return Outcome(True, "capture tool installed")
        return Outcome(None, "no capture tool installed (required for captions)")

    def check_decoder(self) -> Outcome:
        from . import transcribe

        for tool in (transcribe.FFMPEG, transcribe.GSTREAMER):
            if shutil.which(tool):
                return Outcome(True, f"{tool} found; vinowhisper-transcribe can read files")
        self.say(
            "  ffmpeg (or GStreamer) lets vinowhisper-transcribe read formats beyond 16 kHz WAV."
        )
        command = distro.install_command(distro.MEDIA_DECODER, self.distro)
        if command is None:
            for line in distro.remediation(distro.MEDIA_DECODER, self.distro).lines():
                self.say(line)
            return Outcome(None, "install ffmpeg manually to transcribe files")
        # Optional, so --yes does not sudo for it.
        if not self.assume_yes and self.run(command.split(), "install ffmpeg?"):
            if distro.install_needs_reboot(self.distro):
                return Outcome(None, "ffmpeg added to the next boot; reboot to transcribe files")
            return Outcome(True, "ffmpeg installed")
        return Outcome(None, f"skipped; `{command}` adds it any time")

    def check_device(self) -> Outcome:
        try:
            inventory = devices.available()
        except devices.DeviceError as exc:
            return Outcome(False, str(exc))

        self.say(f"  OpenVINO sees: {', '.join(str(device) for device in inventory)}")
        try:
            selection = devices.select(self.device, inventory)
        except devices.DeviceError as exc:
            return Outcome(False, str(exc))

        if not selection.degraded:
            return Outcome(True, f"will run on {selection.device}")

        for warning in selection.warnings:
            self.say(f"  ⚠ {warning}")
        found = devices.hardware()
        if not any(device.kind == "NPU" for device in inventory):
            self.say("")
            no_driver_to_install = npu_without_a_driver(found)
            if no_driver_to_install is not None:
                for line in no_driver_to_install:
                    self.say(f"  {line}")
            elif self._offer_npu_driver():
                return Outcome(None, "NPU driver installed; reboot and re-run vinowhisper-setup")
        installed = self._offer_gpu_runtime(inventory, found)
        if installed is not None:
            return installed
        return Outcome(None, f"falling back to {selection.device.name}")

    def _offer_npu_driver(self) -> bool:
        for line in devices.npu_missing_help(self.distro):
            self.say(f"  {line}")
        command = distro.install_command(distro.NPU_DRIVER, self.distro)
        return bool(command and self.run(command.split(), "install the NPU driver?"))

    def _offer_gpu_runtime(
        self, inventory: list[devices.Device], found: list[devices.Hardware]
    ) -> Outcome | None:
        for note in devices.gpu_notes(inventory, found, self.distro):
            if note.ok is True:
                continue
            self.say("")
            for line in note.detail.splitlines():
                self.say(f"  {line}")
            command = distro.install_command(distro.GPU_RUNTIME, self.distro)
            if (
                note.ok is False
                and command
                and self.run(command.split(), "install the GPU compute runtime?")
            ):
                if distro.install_needs_reboot(self.distro):
                    return Outcome(None, "GPU runtime added to the next boot; reboot, then re-run")
                return Outcome(None, "GPU runtime installed; re-run this to pick it up")
        return None

    def check_model(self) -> Outcome:
        try:
            kind = devices.select(self.device).kind
        except devices.DeviceError as exc:
            if self.device.lower() == config.AUTO_DEVICE:
                kind = "NPU"
            elif devices.is_device_name(self.device):
                kind = devices.kind_of(self.device)
            else:
                return Outcome(False, str(exc))
        notice = other_device_notice(self.device, kind)
        if notice:
            self.say(f"  ⚠ {notice}")
        if self.model in config.PREBUILT_MODELS:
            return self.check_prebuilt(kind)
        variant = export_variant(kind)
        directory = config.model_dir(kind, self.multilingual)
        model_id = config.model_id(self.multilingual)
        export = config.export_command(variant, self.multilingual)

        if directory.is_dir() and any(directory.glob("*.xml")):
            return self.check_export(
                variant, directory, f"{variant} export present at {directory}", model_id
            )

        self.say(f"  No {variant} export at {directory}.")
        return self._download_and_export(variant, directory, model_id, export)

    def _download_and_export(
        self, variant: str, directory: Path, model_id: str, export: str
    ) -> Outcome:
        cli = self._export_tool()
        if isinstance(cli, Outcome):
            return cli
        source = model_source.load(model_id)
        if source is None:
            return Outcome(False, f"no pinned source for {model_id}; reinstall vinowhisper")
        argv = [*memory_cap_argv(), cli, *export_argv(variant, directory, source.directory)[1:]]
        for line in export_plan(source, argv):
            self.say(f"  {line}")
        if not self.confirm("download and export it now?"):
            return Outcome(None, f"run {export} when ready")
        try:
            model_source.fetch(source, say=lambda line: self.say(f"  {line}"))
        except model_source.SourceError as exc:
            return Outcome(False, str(exc))
        except (requests.RequestException, OSError) as exc:
            return Outcome(None, f"download failed ({exc}); re-run to resume")
        if self.export(argv):
            return self.check_export(variant, directory, f"exported to {directory}", model_id)
        return Outcome(None, f"run {export} when ready")

    def _export_tool(self) -> str | Outcome:
        cli = optimum_cli()
        if cli is not None:
            return cli
        self.say("  Model export requires the optional `export` extra (optimum and CPU torch).")
        if not self.install_export_extra():
            return Outcome(None, "install the export extra, then re-run vinowhisper-setup")
        cli = optimum_cli()
        if cli is None:
            return Outcome(False, "the export extra installed, but optimum-cli is not on PATH")
        return cli

    def check_prebuilt(self, kind: str) -> Outcome:
        from . import llm, prebuilt

        model = config.PREBUILT_MODELS[self.model]
        try:
            status = prebuilt.status(model.name, kind)
        except llm.ModelMissing as exc:
            return Outcome(False, str(exc))
        directory = status["dir"]
        if status["verified"]:
            return Outcome(True, f"{model.label} present at {directory} (SHA-256 verified)")
        if status["present"]:
            # An export of their own: usable, just not the bytes the pins describe.
            return Outcome(True, f"{model.label} present at {directory} (local export)")
        size = status["download_bytes"] / 1e9
        self.say(f"  No {model.label} export at {directory}.")
        self.say(
            f"  $ fetch {status['repo']}@{status['revision'][:12]} ({size:.2f} GB) into "
            f"{directory}, verifying SHA-256 checksums"
        )
        if model.export_script:
            self.say(f"  Or export it yourself: {config.export_command('npu', model=model.name)}")
        if not self.confirm(f"download it now ({size:.2f} GB)?"):
            return Outcome(None, "download it from Settings → Speech or re-run vinowhisper-setup")
        shown = [-1]

        def progress(done: int, total: int) -> None:
            percent = progress_percent(done, total, shown[0])
            if percent is not None:
                shown[0] = percent
                self.say(f"  {percent}% of {total / 1e9:.2f} GB")

        try:
            prebuilt.fetch(model.name, progress, kind)
        except model_source.SourceError as exc:
            return Outcome(False, str(exc))
        except (requests.RequestException, OSError, RuntimeError) as exc:
            return Outcome(None, f"download failed ({exc}); re-run to resume")
        return Outcome(True, f"{model.label} downloaded to {directory} (SHA-256 verified)")

    def export(self, argv: list[str]) -> bool:
        config.EXPORT_TMP_ROOT.mkdir(mode=0o700, parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=config.EXPORT_TMP_ROOT) as tmp:
            return self.execute(argv, env={**_EXPORT_ENV, "TMPDIR": tmp})

    def check_export(
        self, variant: str, directory: Path, summary: str, model_id: str = config.MODEL_ID
    ) -> Outcome:
        result = integrity.verify(directory, variant, model_id)
        if result.status == integrity.OK:
            return Outcome(True, f"{summary}, export checked")
        for line in result.lines()[1:]:
            self.say(f"  {line.strip()}")
        if result.severe:
            return Outcome(False, f"{summary}, but {result.summary()}")
        return Outcome(True, f"{summary} ({result.status})")

    def save_language(self) -> Outcome:
        summary = f"{self.model}: {self.language}, {self.task}"
        if not self.explicit_language:
            return Outcome(True, f"{summary} (unchanged; set it with --language or --model)")
        if self.dry_run:
            return Outcome(None, f"would write {summary} to {config.LANGUAGE_FILE}")
        try:
            config.save_language(self.language, self.task, model=self.model)
        except OSError as exc:
            return Outcome(False, f"could not write {config.LANGUAGE_FILE}: {exc}")
        return Outcome(True, f"{summary}, saved to {config.LANGUAGE_FILE}")

    def setup_server(self) -> Outcome:
        # Nothing to install: the server is started by whichever command connects first and
        # exits when idle. What is left to do is undo what earlier versions installed.
        units = launch.old_units()
        if units:
            for line in old_unit_lines(units):
                self.say(line)
            if not self.confirm("remove them?"):
                return Outcome(None, "old units left in place; they still start the server")
            launch.retire_units()
        if device_needs_saving(self.explicit_device, self.device, config.load_device()):
            if self.dry_run:
                return Outcome(None, f"would write device {self.device} to {config.SERVER_FILE}")
            try:
                config.save_device(self.device)
            except OSError as exc:
                return Outcome(False, f"could not write {config.SERVER_FILE}: {exc}")
        if self.dry_run:
            return Outcome(None, "would stop a running server, so the next use starts this one")
        # A running server keeps the old code, device and model until it is stopped.
        if not launch.stop():
            return Outcome(False, "the running server did not stop; `vinowhisper-server --stop`")
        return Outcome(True, server_summary(bool(units), self.device))

    def link_binaries(self) -> Outcome:
        bin_dir = Path(sys.executable).parent
        entry_points = [(bin_dir / f"vinowhisper-{name}") for name in COMMANDS]
        missing = [path.name for path in entry_points if not path.exists()]
        if missing:
            return Outcome(False, missing_commands_summary(missing, sys.executable))
        if bin_dir == BIN_DIR:
            return Outcome(True, f"already installed in {BIN_DIR}")

        self.say(f"  Symlinking {len(entry_points)} commands into {BIN_DIR}")
        if not self.confirm(f"link them into {BIN_DIR}?"):
            return Outcome(None, f"skipped; run with `uv run` or add {bin_dir} to PATH")

        BIN_DIR.mkdir(parents=True, exist_ok=True)
        for path in entry_points:
            link = BIN_DIR / path.name
            if link.is_symlink() or link.exists():
                link.unlink()
            link.symlink_to(path)

        return Outcome(True, linked_summary(BIN_DIR, os.environ.get("PATH", "")))

    def install_completion(self) -> Outcome:
        source = _repo_root() / "scripts/vinowhisper-completion.bash"
        if not source.is_file():
            return Outcome(None, "completion script not found (installed from a wheel?)")
        if not self.confirm(f"install bash completion into {COMPLETION_DIR}?"):
            return Outcome(None, "skipped")

        COMPLETION_DIR.mkdir(parents=True, exist_ok=True)
        for name in COMMANDS:
            link = COMPLETION_DIR / f"vinowhisper-{name}"
            if link.is_symlink() or link.exists():
                link.unlink()
            link.symlink_to(source)
        return Outcome(True, f"completion installed for {len(COMMANDS)} commands")

    def install_overlay(self) -> Outcome:
        if _is_gnome():
            # No wlr-layer-shell, so the tray exits at start and an autostart entry fails every login.
            return Outcome(None, "skipped on GNOME, which has no layer-shell (docs/tray.md)")
        path = overlay.installed(BIN_DIR)
        replaced = path is None
        if path is not None:
            self.say(f"  Found {path}")
        else:
            got = self._get_binary(overlay.TRAY)
            if isinstance(got, Outcome):
                return got
            path = got

        if wants_launcher(path, Path.home()):
            self.run([str(path), "--install"], "add a launcher entry for it?")
        self.run([str(path), "--autostart"], "start it in the tray at login?")
        if replaced:
            # A tray already running keeps the binary it started from.
            self.run([str(path), "restart"], "restart a running tray so it uses this one?")

        settings = self._install_settings_window()
        return overlay_outcome(path, settings)

    def _install_settings_window(self) -> Outcome:
        path = overlay.installed(BIN_DIR, overlay.SETTINGS)
        if path is not None:
            self.say(f"  Found {path}")
            return Outcome(True, str(path))
        got = self._get_binary(overlay.SETTINGS)
        return got if isinstance(got, Outcome) else Outcome(True, str(got))

    def _get_binary(self, component: overlay.Component) -> Path | Outcome:
        available = overlay.availability(component=component)
        dest = BIN_DIR / component.binary
        if isinstance(available, overlay.Pin):
            self.say(f"  Download {available.url}")
            self.say(f"  sha256   {available.sha256} (pinned in vinowhisper {available.version})")
            if not self.confirm(f"install it into {BIN_DIR}?"):
                return Outcome(None, "skipped; `vinowhisper-setup --gui` installs it any time")
            try:
                return overlay.fetch(available, dest)
            except overlay.OverlayError as exc:
                return Outcome(False, str(exc))

        if overlay.can_build(component):
            if not self.run(
                overlay.build_argv(component),
                "build with cargo? (takes a few minutes the first time)",
            ):
                return Outcome(None, "not built; `vinowhisper-setup --gui` builds it any time")
            return overlay.install_binary(overlay.built_binary(component), dest)

        return Outcome(None, available)

    def install_ovfetch(self) -> Outcome:
        release = ovfetch.pinned()
        if isinstance(release, str):
            return Outcome(None, release)
        current = ovfetch.installed()
        wanted = ovfetch.version_tuple(release.version)
        if current is not None and current[1] >= wanted:
            return Outcome(True, f"{current[0]} is current")
        if current is not None:
            self.say(f"  {current[0]} predates {release.version}, which the doctor reads")
        self.say(f"  Download {release.url}")
        self.say(f"  sha256   {release.sha256} (pinned in vinowhisper {VERSION})")
        self.say("  It adds Intel's per-platform NPU driver data to vinowhisper-doctor.")
        if not self.confirm(f"install it into {BIN_DIR}?"):
            return Outcome(None, f"skipped; `{ovfetch.INSTALL_HINT}` installs it any time")
        try:
            path = ovfetch.fetch(release, BIN_DIR / ovfetch.BINARY)
        except overlay.OverlayError as exc:
            return Outcome(False, str(exc))
        found = shutil.which(ovfetch.BINARY)
        shadowed = ovfetch_shadow_note(path, found)
        if shadowed is not None:
            return Outcome(None, shadowed)
        return Outcome(True, str(path))

    def _announce_dry_run(self) -> None:
        if self.dry_run:
            style.emit()
            style.emit(
                ("  --dry-run: nothing will be changed; every command is printed.", style.WARN)
            )

    def run_all(self) -> int:
        style.emit(("vinowhisper-setup", style.TITLE), " ", (VERSION, style.MUTED))
        style.emit(("  distro:  ", style.MUTED), str(self.distro))
        style.emit(("  python:  ", style.MUTED), sys.executable)
        self._announce_dry_run()

        self.step("Python version", self.check_python)
        self.step("Audio capture", self.check_audio)
        self.step("File transcription (optional)", self.check_decoder, optional=True)
        self.step("Inference device", self.check_device)
        self.step("Model export", self.check_model)
        self.step("Language", self.save_language)
        self.step("Server", self.setup_server)
        # The Flatpak carries its commands and menu entries; nothing of it goes in ~/.local.
        if not self.flatpak:
            self.step("Commands on PATH", self.link_binaries)
            self.step("Bash completion", self.install_completion)
            if self.gui and os.environ.get("WAYLAND_DISPLAY"):
                self.step("Desktop overlay (optional)", self.install_overlay, optional=True)
            if any(hw.kind == "NPU" and hw.vendor == "Intel" for hw in devices.hardware()):
                self.step("NPU platform data (optional)", self.install_ovfetch, optional=True)

        return self._report()

    def _report(self) -> int:
        style.emit()
        if self.failed:
            style.emit(
                (f"✗ {len(self.failed)} step(s) failed: {', '.join(self.failed)}", style.FAIL)
            )
            style.emit("  Run ", ("vinowhisper-doctor", style.COMMAND), " for details.")
            return 1
        if self.skipped:
            style.emit(
                (
                    f"… {len(self.skipped)} step(s) left undone: {', '.join(self.skipped)}",
                    style.WARN,
                )
            )
            style.emit("  Re-run ", ("vinowhisper-setup", style.COMMAND), " after completing them.")
            return 0
        style.emit(
            ("✓ Ready.", style.OK),
            " Run ",
            ("vinowhisper-caption", style.COMMAND),
            " while audio is playing.",
        )
        return 0

    def run_ovfetch(self) -> int:
        style.emit(("vinowhisper-setup", style.TITLE), " ", (f"{VERSION}: ovfetch", style.MUTED))
        self._announce_dry_run()
        self.step("NPU platform data", self.install_ovfetch)
        return 1 if self.failed else 0

    def run_overlay(self) -> int:
        style.emit(
            ("vinowhisper-setup", style.TITLE),
            " ",
            (f"{VERSION}: the desktop overlay", style.MUTED),
        )
        self._announce_dry_run()
        self.step("Desktop overlay", self.install_overlay)
        return 1 if self.failed else 0


def export_argv(
    variant: str,
    directory: Path | None = None,
    source: Path | str | None = None,
    multilingual: bool = False,
) -> list[str]:
    if variant not in ("npu", "stateful"):
        raise ValueError(f"variant must be 'npu' or 'stateful', got {variant!r}")
    out = directory or config.model_dir("NPU" if variant == "npu" else "CPU", multilingual)
    source = source or config.model_id(multilingual)
    argv = [
        "optimum-cli",
        "export",
        "openvino",
        "--model",
        str(source),
        "--task",
        EXPORT_TASK,
    ]
    if variant == "npu":
        argv.append("--disable-stateful")
    argv.append(str(out))
    return argv


def other_device_notice(requested: str, kind: str) -> str | None:
    if not devices.is_device_name(requested) or devices.kind_of(requested) == kind:
        return None
    return (
        f"You picked {requested}, but it can't be used here, so this sets up the model for "
        f"{kind}, which the server will run on. Once {requested} works, re-run "
        f"`vinowhisper-setup --device {requested}`."
    )


def export_variant(kind: str) -> str:
    return "npu" if kind == "NPU" else "stateful"


def old_unit_lines(units: list[Path]) -> list[str]:
    return [
        "  The server no longer runs from systemd units; these are left over:",
        *(f"    {unit}" for unit in units),
        "  $ systemctl --user disable --now " + " ".join(launch.UNITS),
    ]


def device_needs_saving(explicit: bool, device: str, saved: str) -> bool:
    return explicit and device != saved


def server_summary(units_removed: bool, device: str) -> str:
    removed = "old systemd units removed; " if units_removed else ""
    return f"{removed}device {device}; the server starts on first use and exits when idle"


def missing_commands_summary(missing: list[str], executable: str) -> str:
    return f"{', '.join(missing)} not found next to {executable}; run `uv sync` first"


def linked_summary(bin_dir: Path, path_env: str) -> str:
    if str(bin_dir) not in path_env.split(os.pathsep):
        return f"linked, but {bin_dir} is not on your PATH (add it to your shell profile)"
    return f"linked into {bin_dir}"


def wants_launcher(path: Path, home: Path) -> bool:
    return path.is_relative_to(home)


def overlay_outcome(path: Path, settings: Outcome) -> Outcome:
    summary = f"{path} (open it from the app menu, or run vinowhisper-tray)"
    if settings.ok:
        return Outcome(True, f"{summary}; settings window {settings.summary}")
    # The tray works without the window, so a missing window does not fail the step.
    return Outcome(None, f"{summary}; no settings window: {settings.summary}")


def progress_percent(done: int, total: int, last: int) -> int | None:
    percent = done * 100 // max(total, 1)
    return percent if percent // 10 != last // 10 or done >= total else None


def ovfetch_shadow_note(installed: Path, found: str | None) -> str | None:
    if found is None or Path(found) == installed:
        return None
    parent = Path(found).parent
    fix = (
        "`cargo uninstall ovfetch`"
        if parent.name == "bin" and parent.parent.name == ".cargo"
        else f"remove it, or put {BIN_DIR} ahead of it on PATH"
    )
    return f"{installed}, but the older {found} comes first on PATH; {fix}"


def npu_without_a_driver(found: list[devices.Hardware]) -> list[str] | None:
    if not found or any(hw.kind == "NPU" and hw.vendor == "Intel" for hw in found):
        return None
    lines = [f"{hw}: OpenVINO cannot drive a non-Intel NPU." for hw in found if hw.kind == "NPU"]
    return lines or ["No NPU on the PCI bus, so there is no NPU driver to install."]


def export_plan(source: model_source.Source, argv: list[str]) -> list[str]:
    return [
        "This downloads ~1GB from Hugging Face and takes a few minutes.",
        f"$ fetch {source.model_id}@{source.revision[:12]} into {source.directory}, "
        "checking every file's sha256",
        f"Temporary export files go under {config.EXPORT_TMP_ROOT} (on disk, not /tmp), "
        "removed afterwards",
        f"$ {' '.join(f'{key}={value}' for key, value in _EXPORT_ENV.items())} "
        f"TMPDIR={config.EXPORT_TMP_ROOT}/… " + " ".join(argv),
    ]


def optimum_cli() -> str | None:
    if sandbox.flatpak_id() is not None:
        inside = config.EXPORT_ENV_DIR / "bin/optimum-cli"
        return str(inside) if inside.exists() else None
    beside = Path(sys.executable).with_name("optimum-cli")
    if beside.exists():
        return str(beside)
    return shutil.which("optimum-cli")


def _is_gnome() -> bool:
    desktops = os.environ.get("XDG_CURRENT_DESKTOP", "").split(":")
    return any(name.upper() == "GNOME" for name in desktops)


def _has_pip() -> bool:
    return importlib.util.find_spec("pip") is not None


# The export traces on the CPU, so CPU torch is enough; PyPI's Linux wheel pulls in CUDA, a few GB.
TORCH_CPU_INDEX = "https://download.pytorch.org/whl/cpu"


def export_extra_argv() -> list[str]:
    uv = shutil.which("uv")
    # A checkout is an editable install; pip installing from PyPI would replace it.
    if config.CONVERT_SCRIPT.is_file() and uv:
        return [uv, "sync", "--extra", "export", "--project", str(_repo_root())]
    requirement = f"vinowhisper[export]=={package_version()}"
    if not _has_pip() and uv:
        return [
            uv,
            "pip",
            "install",
            "--python",
            sys.executable,
            "--torch-backend",
            "cpu",
            requirement,
        ]
    return [
        sys.executable,
        "-m",
        "pip",
        "install",
        "--extra-index-url",
        TORCH_CPU_INDEX,
        requirement,
    ]


def export_extra_commands() -> list[list[str]]:
    if sandbox.flatpak_id() is None:
        return [export_extra_argv()]
    # /app is read-only, so the extra goes in a venv in the app's data that sees the
    # bundled OpenVINO. The requirements are this package's own, read from its metadata.
    from importlib.metadata import requires

    extra = [
        requirement.split(";")[0].strip()
        for requirement in requires("vinowhisper") or []
        if "extra ==" in requirement and "export" in requirement.split(";", 1)[1]
    ]
    env = config.EXPORT_ENV_DIR
    return [
        [sys.executable, "-m", "venv", "--system-site-packages", str(env)],
        [
            str(env / "bin/python"),
            "-m",
            "pip",
            "install",
            "--extra-index-url",
            TORCH_CPU_INDEX,
            *extra,
        ],
    ]


def _repo_root() -> Path:
    return Path(__file__).resolve().parent.parent


# A cgroup cap at 90% of available memory, so a too-big export is killed alone.
def memory_cap_argv() -> list[str]:
    if not _has_systemd() or shutil.which("systemd-run") is None:
        return []
    try:
        meminfo = Path("/proc/meminfo").read_text(encoding="ascii")
    except OSError:
        return []
    for line in meminfo.splitlines():
        if line.startswith("MemAvailable:"):
            cap_kb = int(line.split()[1]) * 9 // 10
            return [
                "systemd-run",
                "--user",
                "--scope",
                "--quiet",
                "-p",
                f"MemoryMax={cap_kb}K",
                "-p",
                "MemorySwapMax=0",
            ]
    return []


def _has_systemd() -> bool:
    return Path("/run/systemd/system").exists()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Guided setup: capture tools, NPU driver, model export.",
        epilog="Every step is idempotent and safe to re-run.",
    )
    parser.add_argument(
        "-y",
        "--yes",
        action="store_true",
        help="Answer yes to every prompt, including sudo commands.",
    )
    parser.add_argument(
        "-n",
        "--dry-run",
        action="store_true",
        help="Print planned steps and commands without making changes.",
    )
    parser.add_argument(
        "--device",
        default=None,
        metavar="NPU|GPU|CPU|auto",
        help=(
            f"Inference device (default: {config.DEFAULT_DEVICE}). Saved to {config.SERVER_FILE}. "
            "If it can't be used, the ones after it are tried: NPU, GPU, CPU."
        ),
    )
    parser.add_argument(
        "--language",
        default=None,
        metavar="LANGUAGE",
        help=f"Spoken language (default: en). Saved to {config.LANGUAGE_FILE}.",
    )
    parser.add_argument(
        "--task",
        default=None,
        choices=config.TASKS,
        help="Task: transcribe, or translate foreign speech into English.",
    )
    parser.add_argument(
        "--model",
        default=None,
        choices=config.MODELS,
        help=f"Speech model (default: {config.DEFAULT_MODEL}). Saved to {config.LANGUAGE_FILE}.",
    )
    window = parser.add_mutually_exclusive_group()
    window.add_argument(
        "--gui",
        action="store_true",
        help="Install only the desktop overlay (vinowhisper-tray) and settings window (vinowhisper-gui).",
    )
    window.add_argument(
        "--no-gui",
        action="store_true",
        help="Set up everything except the desktop overlay and settings window.",
    )
    parser.add_argument(
        "--ovfetch",
        action="store_true",
        help="Install only ovfetch for Intel NPU driver diagnostics.",
    )
    parser.add_argument("--version", action="version", version=f"vinowhisper {VERSION}")
    args = parser.parse_args(argv)
    try:
        config.check_language(*config.resolve_language(args.language, args.task, args.model))
    except ValueError as exc:
        parser.error(str(exc))

    if args.yes and args.dry_run:
        print("--yes and --dry-run contradict each other", file=sys.stderr)
        return 2

    if sandbox.flatpak_id() is not None and (args.gui or args.ovfetch):
        print(
            "The Flatpak already bundles the tray, GUI windows, and Intel NPU driver; nothing to do."
        )
        return 0

    wizard = Wizard(
        assume_yes=args.yes,
        dry_run=args.dry_run,
        device=args.device,
        language=args.language,
        task=args.task,
        model=args.model,
        gui=not args.no_gui,
    )
    try:
        if args.gui:
            return wizard.run_overlay()
        return wizard.run_ovfetch() if args.ovfetch else wizard.run_all()
    except KeyboardInterrupt:
        print("\ninterrupted; nothing further was changed", file=sys.stderr)
        return 130


if __name__ == "__main__":
    sys.exit(main())
