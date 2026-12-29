# Development

How vinoWhisper is built, tested, packaged, and released. See [CONTRIBUTING.md](../CONTRIBUTING.md) for the quick-start workflow.

## Two Python environments

```bash
uv sync --extra export        # full runtime + export toolchain (Python <3.14)

uv venv
uv pip install --group dev    # tests and linting only (used by CI)
```

The `dev` group omits OpenVINO so unit tests run without hardware or large downloads:

- Nothing under `tests/` imports `openvino` (`transcriber.py` and `server.py` import it lazily).
- `flask`, `werkzeug`, and `requests` are in `dev` for `tests/test_server.py` and `tests/test_caption.py`.
- Pytest uses `pythonpath = [".", "echo/src"]` to test directly against the source tree.

## Running your own build

| Component | Installed location | Redeploy after edits |
|---|---|---|
| Python CLIs (`caption`, `dictate`, `server`, `doctor`, `replay`, `setup`) | Editable `.venv`, symlinked into `~/.local/bin` | `uv sync --extra export`, restart process |
| `vinowhisper-tray` | Binary in `~/.local/bin` | Rebuild, install atomically, restart tray |
| `vinowhisper-gui` | Binary in `~/.local/bin` | Rebuild and install atomically |

### Python

```bash
uv sync --extra export
uv run vinowhisper-setup     # symlinks commands into ~/.local/bin
```

- **Captions (`vinowhisper-caption`):** Hide and show the overlay to start a fresh process.
- **Dictation (`vinowhisper-dictate --json`):** Kept idle by the tray, so restart the tray to pick up changes.
- **Server (`vinowhisper-server`):** Run `vinowhisper-server --stop` so the next request spawns the updated code.
- **`pyproject.toml` changes:** Re-run `uv sync`, and re-run `vinowhisper-setup` if you added a new entry point.

### Tray and settings window (Rust)

```bash
cargo build --release --locked --manifest-path tray/Cargo.toml
cargo build --release --locked --manifest-path gui/Cargo.toml
for b in tray gui; do
    install -m755 $b/target/release/vinowhisper-$b ~/.local/bin/vinowhisper-$b.part
    mv ~/.local/bin/vinowhisper-$b.part ~/.local/bin/vinowhisper-$b
done
```

Install via `.part` + `mv` to avoid `Text file busy` on the running binary, then restart the tray:

```bash
vinowhisper-tray quit
setsid -f vinowhisper-tray >/dev/null 2>&1
```

Only one tray runs per session (`$XDG_RUNTIME_DIR/vinowhisper-tray.sock`); child processes exit with the tray via `PR_SET_PDEATHSIG`. Run `VINOWHISPER_TRAY_TRACE=1 vinowhisper-tray` to log dictation key and state transitions to `stderr` (never dictated text).

## Checks

```bash
uv run poe check      # ruff check, ruff format --check, mypy, pytest
uv run poe fix        # ruff --fix and ruff format
uv run poe security   # Bandit scan matching bandit.yml
```

`mypy` omits `python_version = "3.11"` because NumPy's stubs use Python 3.12 `type` syntax; Ruff's `target-version` and `requires-python` enforce 3.11 compatibility. `[tool.bandit]` skips `B404`, `B603`, and `B607` because subprocesses invoke `pw-record`, `parec`, `pactl`, and `optimum-cli` via `argv` lists with `shell=False` and `shutil.which` lookup (`B602` stays enabled).

## Accessibility

- `vinowhisper-gui` enables eframe's `accesskit` feature for AT-SPI and verifies the tree headlessly with `egui_kittest` (tabs, `labelled_by` links, heading roles, live regions, contrast checks in `vino-ui`, responsive reflow, and initial zoom from desktop text scaling).
- Because the dictation pill is a click-through layer-shell surface with no accessibility tree, `tray/src/announce.rs` mirrors errors and warnings as desktop notifications when a screen reader is active (`org.a11y.Status.ScreenReaderEnabled`), never sending dictated text.
- The tray communicates state via its tooltip (`tray.rs` tests verify menu labels and state descriptions).

## Packaging

`[tool.setuptools] packages = ["vinowhisper", "vinoecho"]` is explicit because flat-layout auto-discovery fails with top-level `tray/`, `gui/`, and `settings/` directories. Data files bundled in the wheel include `export_checks.json`, `model_sources.json`, `cleanup_model.json`, `canary_model.json`, `vad_model.json`, `speaker_models.json`, `echo_model.json`, `ovfetch_release.json`, and (during release builds via `scripts/pin_tray_release.py`) `tray_release.json` and `gui_release.json`.

### Flatpak packaging

`packaging/flatpak/io.github.karanshukla.vinowhisper.yml` builds the Flatpak bundle (see [install.md](install.md#flatpak)):

- Bundles a pinned `python-build-standalone` 3.13 (the Freedesktop 26.08 runtime ships 3.14, which cannot export Whisper) with `no-debuginfo` enabled manifest-wide so `eu-strip` does not corrupt the binary, and precompiles `.pyc` bytecode since `/app` is read-only.
- Installs locked Python dependencies generated from `uv.lock` via `scripts/flatpak_requirements.py` (`tests/test_flatpak.py` enforces parity).
- Uses the tray's `APP_ID` so global shortcut portal bindings carry over, and shares Intel driver modules with `vinoSearch`.
- `packaging/flatpak/smoke.sh` checks CLI `--help`, Rust/Python version parity, OpenVINO CPU enumeration, desktop exports, and cross-sandbox server startup.

Release builds stamp `VINOWHISPER_VERSION` into Rust binaries (`settings/src/version.rs`) and check `direct_url.json` / `release-version` in Python (`vinowhisper/version.py`), reporting `dev` for source checkouts. Sandbox behavior gates on `/.flatpak-info` (`vinowhisper/sandbox.py`, `settings/src/sandbox.rs`).

## Overlay Rust dependencies

`tray/Cargo.toml` uses pure-Rust crates (`smithay-client-toolkit`, `ksni`, `vino-ui` with its `overlay` feature, `ashpd`, `rustix`) so `vinowhisper-tray` links only libc with no Wayland, XKB, or fontconfig C libraries. `rust-version = "1.95"` is set by `vino-ui`.

## Shell completion

`vinowhisper-setup` installs `scripts/vinowhisper-completion.bash` with one symlink per `vinowhisper-*` command under `~/.local/share/bash-completion/completions/`.

## Conventions

- **Minimal comments:** Extract helpers, name clearly, or pin invariants with tests before commenting, and cite governing tests from code ([comment-style.md](comment-style.md), verified by Doc Links CI). No module/class/function docstrings in `vinowhisper/` or `//!`/item docs in `tray/src/`.
- **Actionable errors:** Error paths print distro-specific fix commands via `distro.remediation`.
- **Hardware-free unit tests:** Everything in `tests/` runs without an NPU, audio server, or OpenVINO.
- **Characterization tests (`test_characterization_*`):** Pin intentional behaviors; review carefully before changing assertions.

## CI workflows

| Workflow | Trigger | Purpose |
|---|---|---|
| `ci.yml` | Push, PR | `uv lock --check`, Ruff, mypy, pytest + coverage (Python 3.11–3.13), wheel smoke test, `shellcheck`, Rust tests/coverage/MSRV, Doc Links |
| `bandit.yml` | Push/PR to `main`, weekly | Bandit security scan |
| `audit.yml` | Weekly, lockfile changes | `pip-audit` and `cargo audit` |
| `deps-canary.yml` | Weekly, lockfile or `doctor.py` changes | Verifies full OpenVINO/export resolve, `vinowhisper-doctor` and `optimum-cli env` |
| `release.yml` | `v*` tag push | Builds musl tray + wheel, publishes to PyPI (OIDC), creates GitHub Release, triggers Flatpak build |
| `flatpak.yml` | `packaging/flatpak/` PRs, `release.yml`, manual | Builds and smoke-tests the Flatpak bundle |

## Commits, documentation site, and releases

Commits use Conventional Commits (`feat:`, `fix:`, `docs:`, `ci:`, etc.) for `git-cliff`:

```bash
uv run bump-my-version bump minor
git cliff -c cliff.toml --tag vX.Y.Z -o CHANGELOG.md
git push --follow-tags
```

`bump-my-version` keeps `pyproject.toml`, `tray/`, `gui/`, and `settings/` versions in sync (`tests/test_packaging.py`).

The docs site (`docs.vinowhisper.com`) builds from `site/` via Astro Starlight; `site/scripts/sync-docs.mjs` copies `docs/*.md` into the build directory and rewrites relative links. Preview locally with `cd site && npm ci && npm run dev`.

