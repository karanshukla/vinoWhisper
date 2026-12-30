import argparse
import json
import shutil
import sys
import time
from collections.abc import Iterable, Sequence
from dataclasses import asdict, dataclass
from pathlib import Path

from . import (
    audio,
    capture,
    config,
    devices,
    distro,
    failures,
    integrity,
    ovfetch,
    prebuilt,
    recorder,
    replacements,
    sandbox,
    style,
    vocabulary,
    whisper_step,
)
from .version import VERSION

_PROBE_S = 2.0

OK, WARN, FAIL, UNKNOWN = "ok", "warn", "FAIL", "??"


@dataclass
class Result:
    status: str
    label: str
    detail: str = ""


def _python() -> Result:
    version = sys.version_info
    text = f"{version.major}.{version.minor}.{version.micro}"
    if version[:2] == (3, 14):
        return Result(FAIL, "python", f"{text} breaks optimum's export code; use 3.13")
    return Result(OK, "python", text)


def _distro() -> Result:
    info = distro.detect()
    if not info.known:
        return Result(
            WARN,
            "distro",
            f"{info.name} (unrecognized; package suggestions below are generic)",
        )
    return Result(OK, "distro", str(info))


def _pkg_version(module: object) -> str:
    version = getattr(module, "__version__", None) or getattr(module, "VERSION", None)
    if version:
        return str(version)
    getter = getattr(module, "get_version", None)
    if callable(getter):
        return str(getter())
    return "unknown"


def _openvino() -> list[Result]:
    try:
        import openvino
    except ImportError as exc:
        return [Result(FAIL, "openvino", f"{exc} (run `uv sync`)")]

    results = [Result(OK, "openvino", _pkg_version(openvino))]
    try:
        import openvino_genai

        results.append(Result(OK, "openvino-genai", _pkg_version(openvino_genai)))
    except ImportError as exc:
        results.append(Result(FAIL, "openvino-genai", str(exc)))
    return results


def _devices() -> list[Result]:
    try:
        inventory = devices.available()
    except devices.DeviceError as exc:
        return [Result(FAIL, "devices", str(exc))]

    results = [
        Result(OK, "devices", ", ".join(str(device) for device in inventory) or "none"),
    ]

    found = devices.hardware()
    npu = [device for device in inventory if device.kind == "NPU"]
    presence = npu_presence(npu, found)
    results.append(presence)
    if presence.status == FAIL:
        results += _note_results(devices.npu_preflight(), FAIL, "npu: ")
        remedy = distro.remediation(distro.NPU_DRIVER)
        results.append(
            Result(WARN, "npu: userspace driver", "\n" + "\n".join(remedy.lines()).lstrip())
        )

    if npu or not found or has_intel_npu(found):
        results += _note_results(devices.npu_userspace(), FAIL, "npu: ")

    results += _note_results(devices.gpu_notes(inventory, found), WARN)
    results.append(_selected_device(inventory))
    return results


def has_intel_npu(found: Iterable[devices.Hardware]) -> bool:
    return any(hw.kind == "NPU" and hw.vendor == "Intel" for hw in found)


def npu_presence(npu: Sequence[object], found: Sequence[devices.Hardware]) -> Result:
    if npu:
        return Result(OK, "npu", str(npu[0]))
    if not found or has_intel_npu(found):
        return Result(FAIL, "npu", "not enumerated by OpenVINO")
    other_npu = [hw for hw in found if hw.kind == "NPU"]
    if other_npu:
        return Result(WARN, "npu", f"{other_npu[0]}, which OpenVINO cannot drive")
    return Result(UNKNOWN, "npu", "none on the PCI bus, so no driver to install")


def _note_results(notes: Iterable[devices.Note], bad: str, prefix: str = "") -> list[Result]:
    return [
        Result(
            OK if note.ok else (UNKNOWN if note.ok is None else bad),
            f"{prefix}{note.label}",
            note.detail,
        )
        for note in notes
    ]


def _selected_device(inventory: list[devices.Device]) -> Result:
    try:
        selection = devices.select(config.load_device(), inventory)
    except devices.DeviceError as exc:
        return Result(FAIL, "selected device", str(exc))
    detail = selection.device.name
    if selection.degraded:
        detail += " (NOT the NPU; captions will have higher lag)"
    if selection.requested and not devices.matches(selection.device, selection.requested):
        detail += f"\n{selection.warnings[0]}"
    return Result(OK if not selection.degraded else WARN, "selected device", detail)


def _openvino_version() -> str | None:
    try:
        import openvino
    except ImportError:
        return None
    return _pkg_version(openvino)


def _ovfetch() -> list[Result]:
    if not any(hw.kind == "NPU" and hw.vendor == "Intel" for hw in devices.hardware()):
        return []
    try:
        status = ovfetch.detect()
    except ovfetch.OvfetchError as exc:
        return [Result(WARN, "ovfetch", str(exc))]
    if status is None:
        return [
            Result(
                UNKNOWN,
                "ovfetch",
                f"not installed; `{ovfetch.INSTALL_HINT}` adds Intel's per-platform driver data",
            )
        ]
    # Its bounds are pessimistic on purpose (pinned by `test_doctor.py::test_an_ovfetch_note_is_never_a_failure`).
    return [
        Result(OK if note.ok else (UNKNOWN if note.ok is None else WARN), note.label, note.detail)
        for note in ovfetch.notes(status, _openvino_version())
    ]


def _failed_devices() -> list[Result]:
    # (pinned by `test_doctor.py::test_a_failed_device_mark_is_reported_and_cleared`)
    cleared = failures.clear()
    if not cleared:
        return [Result(OK, "failed devices", "none marked")]
    return [
        Result(
            WARN,
            "failed devices",
            f"{failure}. Mark cleared, so the next start tries it again.",
        )
        for failure in cleared
    ]


def _replacements() -> list[Result]:
    table, problem = replacements.read()
    if problem is not None:
        return [
            Result(WARN, "replacements", f"{config.REPLACEMENTS_FILE}: invalid, ignored: {problem}")
        ]
    if not config.REPLACEMENTS_FILE.exists():
        return [Result(OK, "replacements", "absent")]
    return [Result(OK, "replacements", f"{len(table)} entries")]


def _vocabulary() -> list[Result]:
    label = "vocabulary"
    terms, problem = vocabulary.read()
    if not config.VOCABULARY_FILE.exists():
        return [Result(OK, label, "absent")]
    if problem is not None and not terms:
        return [Result(WARN, label, f"{config.VOCABULARY_FILE}: ignored: {problem}")]
    summary = f"{len(terms)} terms" + (f" ({problem})" if problem else "")
    if not terms:
        return [Result(OK, label, summary)]
    try:
        kind = devices.select(config.load_device(), devices.available()).kind
    except devices.DeviceError:
        kind = "NPU"
    language, task, model = config.load_language()
    step = whisper_step.exported(config.step_model_dir(config.is_multilingual(language, task)))
    reason = vocabulary.unprompted(kind, model, step, language)
    status = WARN if problem else OK
    if reason is not None:
        return [Result(status, label, f"{summary}, spelling correction only: {reason}")]
    return [
        Result(
            status,
            label,
            f"{summary}, used for dictation prompting and spelling correction on {kind}",
        )
    ]


def _models() -> list[Result]:
    try:
        inventory = devices.available()
        needed_kind = devices.select(config.load_device(), inventory).kind
    except devices.DeviceError:
        needed_kind = "NPU"

    whisper = config.load_language()[2] == config.WHISPER_MODEL
    results = []
    # (pinned by `test_doctor.py::test_the_multilingual_export_is_checked_only_once_it_exists`)
    for multilingual in (False, True):
        npu_dir = config.model_dir("NPU", multilingual)
        stateful_dir = config.model_dir("CPU", multilingual)
        if multilingual and not (npu_dir.is_dir() or stateful_dir.is_dir()):
            continue
        for kind, variant, directory in (
            ("NPU", "npu", npu_dir),
            ("CPU/GPU", "stateful", stateful_dir),
        ):
            results += _model(kind, variant, directory, needed_kind, multilingual, whisper)
    return results


def _speech_model() -> list[Result]:
    language, task, model = config.load_language()
    label = "speech model"
    summary = f"{model} ({language}, {task})"
    if model not in config.PREBUILT_MODELS:
        return [Result(OK, label, summary)]
    try:
        kind = devices.select(config.load_device(), devices.available()).kind
    except devices.DeviceError:
        kind = "NPU"
    directory = config.model_dir(kind, model=model)
    missing = [name for name in prebuilt.EXPORT_FILES if not (directory / name).is_file()]
    if missing:
        variant = "npu" if kind == "NPU" else "stateful"
        return [
            Result(
                FAIL,
                label,
                f"{summary} is selected, but {directory} is missing {', '.join(missing)}; run "
                f"{config.export_command(variant, model=model)}, or pick another model in Settings",
            )
        ]
    return [Result(OK, label, f"{summary}, {directory} for {kind}")]


def _model(
    kind: str,
    variant: str,
    directory: Path,
    needed_kind: str,
    multilingual: bool,
    whisper: bool,
) -> list[Result]:
    required = (needed_kind == "NPU") if kind == "NPU" else (needed_kind != "NPU")
    required = required and whisper and not multilingual
    label = f"model ({variant}{', multilingual' if multilingual else ''})"
    if not directory.is_dir():
        return [
            Result(
                FAIL if required else UNKNOWN,
                label,
                f"not exported at {directory}"
                + (
                    f"; run {config.export_command(variant, multilingual)}"
                    if required
                    else " (only needed to run Whisper on this device class)"
                ),
            )
        ]

    has_with_past = any(directory.glob("*decoder_with_past*.xml"))
    wrong = has_with_past if kind != "NPU" else not has_with_past
    if wrong:
        return [
            Result(
                FAIL if required else WARN,
                label,
                f"{directory} is the wrong export for {kind}; "
                f"re-run {config.export_command(variant, multilingual)}",
            )
        ]
    return [
        Result(OK, label, str(directory)),
        _export_check(variant, directory, required, config.model_id(multilingual), label),
    ]


def _export_check(
    variant: str,
    directory: Path,
    required: bool,
    model_id: str = config.MODEL_ID,
    model_label: str | None = None,
) -> Result:
    result = integrity.verify(directory, variant, model_id)
    label = f"{model_label or f'model ({variant})'} export"
    if result.status == integrity.OK:
        return Result(OK, label, result.summary())
    if result.severe:
        return Result(FAIL if required else WARN, label, "\n".join(result.lines()[1:]).strip())
    return Result(UNKNOWN, label, result.summary())


def _server() -> list[Result]:
    import requests

    from . import client

    address = config.server_address()
    try:
        # The client's transport: the Unix socket, never a proxy.
        with client.session() as session:
            response = session.get(
                f"{client.BASE_URL}/health",
                timeout=(config.CONNECT_TIMEOUT_S, config.MODEL_LOAD_TIMEOUT_S),
            )
        response.raise_for_status()
        payload = response.json()
    except requests.RequestException as exc:
        return [
            Result(
                WARN,
                "server",
                f"not reachable at {address} ({exc.__class__.__name__}: {exc}); "
                f"its log is {config.SERVER_LOG}",
            )
        ]
    except ValueError:
        return [Result(FAIL, "server", f"{address} /health returned non-JSON")]
    return health_results(payload, address)


def health_results(payload: dict, address: object) -> list[Result]:
    results = [Result(OK, "server", f"{address} on {payload.get('device', '?')}")]
    if payload.get("version") and payload["version"] != VERSION:
        results.append(
            Result(
                WARN,
                "server version",
                f"server is {payload['version']}, client is {VERSION}; run "
                "vinowhisper-server --stop (the next request starts the new version)",
            )
        )
    for warning in payload.get("warnings", []):
        results.append(Result(WARN, "server device", str(warning)))
    cleanup_warning = (payload.get("cleanup") or {}).get("warning")
    if cleanup_warning:
        results.append(Result(WARN, "cleanup device", str(cleanup_warning)))
    return results


def _audio_tools() -> list[Result]:
    backends = capture.available_backends()
    if not backends:
        info = distro.detect()
        return [
            Result(
                FAIL,
                "capture backend",
                "neither pw-record (PipeWire) nor parec (PulseAudio) is installed\n"
                + "\n".join(distro.remediation(distro.AUDIO_PIPEWIRE, info).lines()),
            )
        ]

    active = backends[0]
    results = [
        Result(
            OK,
            "capture backend",
            f"{active.name} via {active.record}"
            + ("" if active.supports_app_capture else " (no per-application capture)"),
        )
    ]
    for tool in ("pactl", "pw-dump"):
        if shutil.which(tool) is None:
            results.append(
                Result(
                    UNKNOWN if tool == "pw-dump" else WARN,
                    f"tool: {tool}",
                    "not installed (some checks below will report 'unknown')",
                )
            )
    return results


def _media_decoder() -> Result:
    from . import transcribe

    for tool in (transcribe.FFMPEG, transcribe.GSTREAMER):
        if shutil.which(tool):
            return Result(
                OK, "file decoder", f"{tool} (vinowhisper-transcribe reads files with it)"
            )
    return Result(
        WARN,
        "file decoder",
        "neither ffmpeg nor gst-launch-1.0 is installed, so vinowhisper-transcribe reads "
        "only 16 kHz WAV files; captions and dictation do not need it\n"
        + "\n".join(distro.remediation(distro.MEDIA_DECODER).lines()),
    )


def _sink() -> list[Result]:
    try:
        sink = capture.default_sink()
    except capture.CaptureError as exc:
        return [Result(FAIL, "sink", str(exc).splitlines()[0])]

    results = [Result(OK, "sink", sink)]

    muted = capture.sink_muted()
    if muted is None:
        results.append(Result(UNKNOWN, "muted", "could not read mute state"))
    else:
        results.append(
            Result(
                WARN if muted else OK,
                "muted",
                "YES (the level probe below decides whether that matters)" if muted else "no",
            )
        )

    # PipeWire defaults this to false, so unset means pre-volume, not unknown.
    monitor_volumes = capture.monitor_channel_volumes(sink)
    results.append(
        Result(
            WARN if monitor_volumes else OK,
            "monitor.channel-volumes",
            "true, so the monitor is post-volume: lowering the volume degrades captions"
            if monitor_volumes
            else "false, so the monitor is pre-volume"
            + (" (unset, PipeWire's default)" if monitor_volumes is None else ""),
        )
    )
    return results


def _probe(source: str, target: str | None, label: str) -> Result:
    try:
        with recorder.Recorder(source=source, target=target) as rec:
            time.sleep(_PROBE_S)
            rec.check_alive()
            samples = rec.window(_PROBE_S)
    except capture.CaptureError as exc:
        return Result(FAIL, label, str(exc).splitlines()[0])

    if samples.size == 0:
        return Result(FAIL, label, "captured nothing")

    level = audio.rms(samples)
    if level < config.SILENCE_RMS_THRESHOLD:
        return Result(WARN, label, f"rms {level:.5f}, below the silence gate")
    _, gain = audio.normalize(samples, config.TARGET_RMS, config.MAX_GAIN)
    return Result(OK, label, f"rms {level:.5f} (would be boosted {gain:.1f}x)")


def _levels() -> list[Result]:
    results = [_probe("output", None, "level: default sink")]

    try:
        streams = capture.playback_streams()
    except capture.CaptureError as exc:
        return results + [Result(UNKNOWN, "playback streams", str(exc).splitlines()[0])]

    if not streams:
        results.append(
            Result(UNKNOWN, "playback streams", "nothing playing; start some audio and re-run")
        )
        return results

    for stream in streams[:3]:
        results.append(
            _probe("output", stream["target"], f"level: {stream['app']} ({stream['target']})")
        )
    return results


def _verdict(results: list[Result]) -> str | None:
    by_label = {result.label: result for result in results}
    sink_level = by_label.get("level: default sink")
    app_levels = [
        result
        for label, result in by_label.items()
        if label.startswith("level: ") and result is not sink_level
    ]
    muted = by_label.get("muted")

    if sink_level is None or not app_levels:
        return None
    sink_silent = sink_level.status != OK
    app_audible = any(result.status == OK for result in app_levels)

    if sink_silent and app_audible:
        return (
            "The default sink monitors as silence while an application stream is audible.\n"
            "That is the mute/volume problem, confirmed. Use --target <serial> from the\n"
            "list above and captions will keep working with the system muted."
        )
    if sink_silent and not app_audible:
        return (
            "Nothing is audible anywhere, so this is upstream of vinoWhisper: check that\n"
            "something is actually playing, then re-run."
        )
    if not sink_silent and muted is not None and muted.detail.startswith("YES"):
        return (
            "The sink is muted and its monitor still carries signal, so the monitor is\n"
            "pre-mute on this setup. Sink mute is not the cause of missing captions here.\n"
            "If captions stopped when you 'muted', check whether you muted the app rather\n"
            "than the system: an app writing silence into its own stream cannot be\n"
            "captured from anywhere, including --target."
        )
    return None


def _flatpak() -> list[Result]:
    app = sandbox.flatpak_id()
    if app is None:
        return []
    branch = sandbox.info_value("Instance", "branch") or "?"
    kind = "a release" if branch == sandbox.RELEASE_BRANCH else "built from a checkout"
    return [Result(OK, "flatpak", f"{app}, branch {branch} ({kind}); host details below")]


def collect(probe: bool = True) -> list[Result]:
    results: list[Result] = [
        Result(OK, "vinowhisper", VERSION),
        *_flatpak(),
        _python(),
        _distro(),
    ]
    results += _openvino()
    results += _devices()
    results += _ovfetch()
    results += _failed_devices()
    results += _replacements()
    results += _vocabulary()
    results += _models()
    results += _speech_model()
    results += _server()
    results += _audio_tools()
    results.append(_media_decoder())
    results += _sink()
    if probe:
        results += _levels()
    return results


_BADGE = {OK: style.OK, WARN: style.WARN, FAIL: style.FAIL, UNKNOWN: style.MUTED}
_DETAIL = {WARN: "yellow", FAIL: "red", UNKNOWN: style.MUTED}


def _print_human(results: list[Result]) -> None:
    width = max(len(result.label) for result in results)
    for result in results:
        detail = result.detail.replace("\n", "\n" + " " * (width + 11))
        style.emit(
            "  [",
            (f"{result.status:>4}", _BADGE[result.status]),
            "] ",
            (f"{result.label:<{width}}", style.LABEL),
            "  ",
            (detail, _DETAIL.get(result.status, "")),
        )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Check system prerequisites for vinoWhisper.",
        epilog="Exit codes: 0 all good, 1 at least one check failed.",
    )
    parser.add_argument(
        "--json",
        action="store_true",
        help="Machine-readable JSON output for bug reports.",
    )
    parser.add_argument(
        "--no-probe",
        action="store_true",
        help="Skip the live level capture probe.",
    )
    parser.add_argument("--version", action="version", version=f"vinowhisper {VERSION}")
    args = parser.parse_args(argv)

    if not args.json:
        style.emit(("vinowhisper-doctor", style.TITLE), " ", (VERSION, style.MUTED))
        style.emit()
        if not args.no_probe:
            style.emit(
                ("probing input levels...", style.MUTED),
                end="\n\n",
                stderr=True,
            )

    results = collect(probe=not args.no_probe)
    verdict = _verdict(results)
    failures = [result for result in results if result.status == FAIL]

    if args.json:
        print(
            json.dumps(
                {
                    "version": VERSION,
                    "python": sys.version,
                    "distro": asdict(distro.detect()),
                    "checks": [asdict(result) for result in results],
                    "verdict": verdict,
                    "failed": [result.label for result in failures],
                },
                indent=2,
            )
        )
        return 1 if failures else 0

    _print_human(results)
    if verdict:
        style.emit()
        style.emit((verdict, style.WARN))
    style.emit()
    tally = {status: sum(r.status == status for r in results) for status in (OK, WARN, UNKNOWN)}
    style.emit(
        (f"{tally[OK]} ok", style.OK),
        ", ",
        (f"{tally[WARN]} warn", style.WARN if tally[WARN] else style.MUTED),
        ", ",
        (f"{tally[UNKNOWN]} unknown", style.MUTED),
        ", ",
        (f"{len(failures)} failed", style.FAIL if failures else style.MUTED),
    )
    if failures:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
