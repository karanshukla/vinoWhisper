import argparse
import hashlib
import json
import re
import sys
from collections.abc import Iterable, Iterator
from dataclasses import dataclass, field, replace
from pathlib import Path
from typing import Any

from . import config

CHECKS_PATH = Path(__file__).resolve().parent / "export_checks.json"

OK = "ok"
UNCHECKED = "unchecked"
INCOMPLETE = "incomplete"
KNOWN_BAD = "known_bad"

SEVERE = (INCOMPLETE, KNOWN_BAD)

_CHUNK = 1 << 20

# Regex, not ElementTree: 600KB of XML to reach five attributes, and no entity expansion on an untrusted file.
_RT_INFO = re.compile(r"<rt_info>(.*?)</rt_info>", re.DOTALL)
_INFO_VALUE = re.compile(r'<info name="([^"]+)" value="([^"]*)"')
_TAG_VALUE = re.compile(r"<(\w+) value=\"([^\"]*)\" */>")

_TAIL_BYTES = 16 << 10


class Sha256Stream:
    def __init__(self) -> None:
        self._digest = hashlib.sha256()
        self.size = 0

    def through(self, chunks: Iterable[bytes]) -> Iterator[bytes]:
        for chunk in chunks:
            self._digest.update(chunk)
            self.size += len(chunk)
            yield chunk

    def hexdigest(self) -> str:
        return self._digest.hexdigest()


def sha256_and_size(path: Path) -> tuple[str, int]:
    hashed = Sha256Stream()
    with path.open("rb") as handle:
        for _ in hashed.through(iter(lambda: handle.read(_CHUNK), b"")):
            pass
    return hashed.hexdigest(), hashed.size


def sha256_file(path: Path) -> str:
    return sha256_and_size(path)[0]


def read_toolchain(directory: Path) -> dict[str, str]:
    merged: dict[str, str] = {}
    for path in sorted(directory.glob("*.xml")):
        for key, value in _rt_info(path).items():
            if merged.setdefault(key, value) != value:
                return {}
    return merged


def _rt_info(path: Path) -> dict[str, str]:
    try:
        size = path.stat().st_size
        with path.open("r", encoding="utf-8", errors="replace") as handle:
            handle.seek(max(0, size - _TAIL_BYTES))
            tail = handle.read()
    except OSError:
        return {}

    block = _RT_INFO.search(tail)
    if not block:
        return {}
    body = block.group(1)
    found = dict(_INFO_VALUE.findall(body))
    found.update(
        {
            name: value
            for name, value in _TAG_VALUE.findall(body)
            if name.endswith("_version") and name not in found
        }
    )
    # After the tag merge: it also matches the *_version pattern.
    found.pop("Runtime_version", None)
    return found


@dataclass(frozen=True)
class ExportCheck:
    files: tuple[str, ...] = ()
    known_bad: list[dict[str, Any]] = field(default_factory=list)

    def bad_toolchain(self, toolchain: dict[str, str]) -> str:
        for entry in self.known_bad:
            match = entry.get("match") or {}
            floors = entry.get("at_least") or {}
            if not match and not floors:
                continue
            if any(toolchain.get(key) != value for key, value in match.items()):
                continue
            if any(not _at_least(toolchain.get(key), floor) for key, floor in floors.items()):
                continue
            return str(entry.get("reason", "known-bad export toolchain"))
        return ""


@dataclass(frozen=True)
class Verification:
    status: str
    model_id: str
    variant: str
    directory: Path
    missing: tuple[str, ...] = ()
    toolchain: dict[str, str] = field(default_factory=dict)
    known_bad_reason: str = ""

    @property
    def severe(self) -> bool:
        return self.status in SEVERE

    def summary(self) -> str:
        if self.status == OK:
            return f"export complete, toolchain {self._toolchain_line()}"
        if self.status == UNCHECKED:
            if self.toolchain:
                return f"nothing to check {self.model_id} ({self.variant}) against"
            return "no readable export toolchain, so the known-bad check could not run"
        if self.status == INCOMPLETE:
            return f"{len(self.missing)} expected file(s) missing: {', '.join(self.missing[:3])}"
        return f"exported by a toolchain known to produce a broken export: {self.known_bad_reason}"

    def lines(self) -> list[str]:
        out = [f"{self.status}: {self.directory}", f"  {self.summary()}"]
        if self.severe:
            out += [
                "  Re-export it:",
                f"    rm -rf {self.directory}",
                f"    {config.export_command(self.variant)}",
            ]
        return out

    def _toolchain_line(self) -> str:
        named = {
            "OpenVINO Runtime": "openvino",
            "optimum_intel_version": "optimum-intel",
            "transformers_version": "transformers",
        }
        found = [
            f"{name} {_short(self.toolchain[key])}"
            for key, name in named.items()
            if key in self.toolchain
        ]
        return ", ".join(found) or "unknown"


# Not packaging.version: the wizard imports this before anything else is installed.
def _version_tuple(version: str) -> tuple[int, ...]:
    parts: list[int] = []
    for piece in _short(version).split("."):
        if not piece.isdigit():
            break
        parts.append(int(piece))
    return tuple(parts)


def _at_least(version: str | None, floor: str) -> bool:
    if not version:
        return False
    return _version_tuple(version) >= _version_tuple(floor)


def _short(version: str | None) -> str:
    return (version or "?").split("-", 1)[0]


def _key(model_id: str, variant: str) -> str:
    return f"{model_id}/{variant}"


def load_checks(path: Path | None = None) -> dict[str, ExportCheck]:
    source = path or CHECKS_PATH
    try:
        exports = json.loads(source.read_text(encoding="utf-8"))["exports"]
    except (OSError, ValueError, KeyError, TypeError):
        return {}
    return {
        key: ExportCheck(
            files=tuple(entry.get("files") or ()), known_bad=entry.get("known_bad") or []
        )
        for key, entry in exports.items()
        if isinstance(entry, dict)
    }


def verify(
    directory: Path,
    variant: str,
    model_id: str = config.MODEL_ID,
    checks: dict[str, ExportCheck] | None = None,
) -> Verification:
    table = load_checks() if checks is None else checks
    check = table.get(_key(model_id, variant))
    toolchain = read_toolchain(directory)
    unchecked = Verification(UNCHECKED, model_id, variant, directory, toolchain=toolchain)

    if check is None:
        return unchecked
    missing = tuple(name for name in check.files if not (directory / name).is_file())
    if missing:
        return replace(unchecked, status=INCOMPLETE, missing=missing)
    reason = check.bad_toolchain(toolchain)
    if reason:
        return replace(unchecked, status=KNOWN_BAD, known_bad_reason=reason)
    return replace(unchecked, status=OK) if toolchain else unchecked


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="python -m vinowhisper.integrity",
        description="Check a model export is complete and not from a known-bad toolchain.",
        epilog="Exit codes: 0 ok or unchecked; 1 the export is partial or known to be broken.",
    )
    parser.add_argument(
        "--variant",
        default="npu",
        choices=("npu", "stateful"),
        help="Which export to check (default: npu).",
    )
    parser.add_argument(
        "--dir",
        type=Path,
        default=None,
        metavar="PATH",
        help="Export directory (default: the one this variant lives in).",
    )
    parser.add_argument("--model", default=config.MODEL_ID, help="Hugging Face model id.")
    parser.add_argument("--json", action="store_true", help="Machine-readable output.")
    args = parser.parse_args(argv)

    directory = args.dir or config.model_dir("NPU" if args.variant == "npu" else "CPU")
    if not directory.is_dir():
        print(f"no export at {directory}", file=sys.stderr)
        return 1

    result = verify(directory, args.variant, args.model)
    if args.json:
        print(
            json.dumps(
                {
                    "status": result.status,
                    "model_id": result.model_id,
                    "variant": result.variant,
                    "directory": str(result.directory),
                    "summary": result.summary(),
                    "missing": list(result.missing),
                    "toolchain": result.toolchain,
                },
                indent=2,
            )
        )
    else:
        for line in result.lines():
            print(line)
    return 1 if result.severe else 0


if __name__ == "__main__":
    sys.exit(main())
