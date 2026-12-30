import json
import shutil
from collections.abc import Callable
from pathlib import Path

from . import config, devices, llm, source

EXPORT_FILES = ("encoder.xml", "encoder.bin", "decoder.xml", "decoder.bin", "tokenizer.json")


def pins_path(model: str) -> Path:
    return Path(__file__).resolve().parent / config.PREBUILT_MODELS[model].pins


def target(model: str, kind: str | None = None) -> tuple[str, Path]:
    if kind is None:
        try:
            kind = devices.select(config.load_device(), devices.available()).kind
        except devices.DeviceError:
            kind = "CPU"
    prebuilt = config.PREBUILT_MODELS[model]
    return prebuilt.repo(kind), prebuilt.directory(kind)


def _pin(model: str, repo: str) -> source.Source:
    pin = llm.pinned(repo, pins_path(model))
    if pin is None:
        raise llm.ModelMissing(
            f"{pins_path(model)} is missing or unreadable; reinstall vinowhisper"
        )
    return pin


def _exported(directory: Path) -> bool:
    return all((directory / name).is_file() for name in EXPORT_FILES)


def status(model: str, kind: str | None = None) -> dict:
    repo, directory = target(model, kind)
    pin = _pin(model, repo)
    # A local export (scripts/export_canary.py) counts too; Verify then checks it against the pin.
    present = _exported(directory)
    return {
        "label": config.PREBUILT_MODELS[model].label,
        "repo": repo,
        "revision": pin.revision,
        "download_bytes": sum(pin.sizes.values()),
        "present": present,
        "verified": llm.is_present(pin, directory),
        "bytes": sum((directory / n).stat().st_size for n in EXPORT_FILES) if present else 0,
        "cache_bytes": 0,
        "dir": str(directory),
    }


def fetch(model: str, progress: Callable[[int, int], None], kind: str | None = None) -> Path:
    repo, directory = target(model, kind)
    return llm.fetch(progress, pin=_pin(model, repo), directory=directory)


def delete(model: str) -> None:
    for directory in config.PREBUILT_MODELS[model].directories():
        shutil.rmtree(directory, ignore_errors=True)


def main(model: str, argv: list[str] | None = None) -> int:
    import argparse
    import sys

    import requests

    prebuilt = config.PREBUILT_MODELS[model]
    parser = argparse.ArgumentParser(
        prog=prebuilt.command,
        description=f"The prebuilt {prebuilt.label} export. Each command prints JSON lines.",
    )
    parser.add_argument("what", choices=("model",))
    parser.add_argument("action", choices=("status", "fetch", "delete"))
    action = parser.parse_args(sys.argv[1:] if argv is None else argv).action

    def emit(record: dict) -> None:
        print(json.dumps(record), flush=True)

    if action == "status":
        emit(status(model))
        return 0
    if action == "delete":
        delete(model)
        emit({"event": "deleted"})
        return 0
    last = [0.0]

    def progress(done: int, total: int) -> None:
        now = done / max(total, 1)
        if now - last[0] >= 0.01 or done >= total:
            last[0] = now
            emit({"event": "progress", "done": done, "total": total})

    try:
        directory = fetch(model, progress)
    except (requests.RequestException, OSError, RuntimeError) as exc:
        emit({"event": "error", "message": str(exc).splitlines()[0]})
        return 1
    emit({"event": "done", "bytes": status(model)["bytes"], "dir": str(directory)})
    return 0
