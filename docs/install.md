# Installing

Quick install commands are in the [README](../README.md). This page covers installers, supported distributions, Flatpak packaging, version pins, model verification, and uninstalling.

## Release installer

```bash
curl -fsSL https://github.com/karanshukla/vinoWhisper/releases/latest/download/install.sh | bash
```

The script verifies the release wheel against `SHA256SUMS`, installs it with [uv](https://docs.astral.sh/uv/), and runs `vinowhisper-setup`. Setup handles audio tools, Intel NPU/GPU drivers, and the model export matching your device, prompting before each command.

The overlay, tray icon and settings window come with it, except on GNOME, which can't show the overlay. Pass `--no-gui` after `bash -s --` for the terminal commands only. Upgrades keep what you have, `vinowhisper-upgrade --no-gui` removes the overlay and settings window, and `vinowhisper-upgrade --gui` adds them.

## Upgrading

Use **Check for updates** under Settings → About, or run `vinowhisper-upgrade`. Both update the wheel and GUI binaries while keeping your exported models. Settings → General can also remind you once a day, or install updates by itself; both are off by default.

## Installing from a git checkout

```bash
curl -fsSL https://raw.githubusercontent.com/karanshukla/vinoWhisper/main/scripts/install.sh | bash
```

This checks out the latest `vX.Y.Z` release tag (`--ref main` for unreleased code), runs `uv sync --locked` (keeping the Whisper export tools if they are already installed), symlinks CLIs and bash completions into `~/.local/`, and runs `vinowhisper-setup` (`--yes` accepts all prompts; `--dry-run` prints without running). It builds the overlay and settings window with Cargo, or skips them if Cargo is missing or you pass `--no-gui`.

To clone and run manually:

```bash
git clone https://github.com/karanshukla/vinoWhisper && cd vinoWhisper
uv sync
uv run vinowhisper-setup
```

## Installing from PyPI

```bash
pip install vinowhisper
vinowhisper-setup
```

The default model needs no export. To run Whisper, install the export extra up front using PyTorch's CPU wheel index (avoiding CUDA wheels):

```bash
pip install --extra-index-url https://download.pytorch.org/whl/cpu 'vinowhisper[export]'
```

**Python 3.11–3.13 required:** Python 3.14 breaks `optimum`'s `with_args` config pattern, so `requires-python` blocks 3.14.

## Supported distros

`vinowhisper-setup` and `vinowhisper-doctor` read `/etc/os-release` (`ID` first, then `ID_LIKE`) and format install commands for these distribution families:

| Family | Derivatives | NPU driver | Test status |
|---|---|---|---|
| Fedora | RHEL, CentOS, Alma, Rocky, Nobara; Fedora Atomic (Silverblue, Kinoite, Bazzite, Aurora, Bluefin) | `intel-npu-driver` | Tested on hardware (Atomic untested) |
| Debian | Ubuntu, Pop!\_OS, Mint, elementary, Raspbian | Intel upstream `.deb` packages | From package index |
| Arch | CachyOS, EndeavourOS, Manjaro, Garuda | AUR (`intel-npu-driver`) | From package index |
| openSUSE | Tumbleweed, Leap, SLES, Aeon, MicroOS | `libze_intel_npu1` + `level-zero` (Tumbleweed, Leap 16); else upstream | From package index |
| Gentoo | — | Community overlays or upstream | From package index |
| Void | — | Upstream release | From package index |
| Alpine | — | Unsupported (musl; upstream driver requires glibc) | From package index |
| NixOS | — | `hardware.cpu.intel.npu.enable` | Config snippets |

On every distribution, the NPU compiler library (`libopenvino_intel_npu_compiler.so`) comes from Intel's release archive via `ovfetch npu install` or manual extraction ([hardware.md](hardware.md#when-the-userspace-half-is-missing)). See [audio.md](audio.md#distro-support) for audio packages.

## Image-based distros (Fedora Atomic, openSUSE Aeon)

Run vinoWhisper on the host rather than inside a toolbox so it shares the host Wayland, audio, and D-Bus session. Everything except host drivers installs into your home directory.

- **Fedora Atomic:** `sudo rpm-ostree install --idempotent <packages>`, then reboot (`pipewire-utils` ships in the base image).
- **openSUSE Aeon / MicroOS:** `sudo transactional-update --non-interactive pkg install <packages>`, then reboot.
- **NPU compiler:** `ovfetch npu install` installs to `~/.local/lib/ovfetch-npu` without layering.
- **`render` group membership:** Copy the group entry from `/usr/lib/group` before running `usermod`:

  ```bash
  grep -E '^render:' /usr/lib/group | sudo tee -a /etc/group
  sudo usermod -aG render $USER
  ```

## Flatpak

Releases publish `vinowhisper-x86_64.flatpak`, bundling all CLIs, the server, GUI windows, standalone Python 3.13, OpenVINO, and Intel's userspace NPU and GPU drivers. Only the kernel `intel_vpu` driver and firmware are needed on the host.

### Installing and setting up

```bash
curl -fLO https://github.com/karanshukla/vinoWhisper/releases/latest/download/vinowhisper-x86_64.flatpak
curl -fLO https://github.com/karanshukla/vinoWhisper/releases/latest/download/vinowhisper-x86_64.flatpak.sha256
sha256sum -c vinowhisper-x86_64.flatpak.sha256
flatpak install --user vinowhisper-x86_64.flatpak
```

Then run setup once to download Cohere Transcribe 2 Nano (452 MB), or open **vinoWhisper** and download it under Settings → Speech. Adding `--model whisper-small` exports Whisper instead, which creates an export venv under `~/.var/app/io.github.karanshukla.vinowhisper/data/vinowhisper/export-env` that is safe to delete afterward.

```bash
flatpak run --command=vinowhisper-setup io.github.karanshukla.vinowhisper
```

Launch **vinoWhisper** from your app menu to open its settings and start the tray, overlay, and dictation ([tray.md](tray.md#dictation)). Run CLIs via `--command`:

```bash
flatpak run --command=vinowhisper-caption io.github.karanshukla.vinowhisper
alias vw='flatpak run io.github.karanshukla.vinowhisper'   # vw toggle, vw dictate
```

### Updating, uninstalling, and building locally

Use **Update** under Settings → About (release bundles only), or update manually:

```bash
flatpak run --command=vinowhisper-server io.github.karanshukla.vinowhisper --stop
flatpak run io.github.karanshukla.vinowhisper restart
```

To build locally:

```bash
flatpak install --user flathub org.flatpak.Builder org.freedesktop.Sdk//26.08 \
  org.freedesktop.Sdk.Extension.rust-stable//26.08
flatpak run --filesystem=$HOME org.flatpak.Builder --user --install --force-clean \
  --repo=repo build packaging/flatpak/io.github.karanshukla.vinowhisper.yml
flatpak build-bundle repo vinowhisper.flatpak io.github.karanshukla.vinowhisper
```

Uninstall with `flatpak uninstall io.github.karanshukla.vinowhisper` (add `--delete-data` to wipe models, sessions, and settings).

### Differences from a native install

- **Separate data directory:** Stored under `~/.var/app/io.github.karanshukla.vinowhisper` (`config/vinowhisper`, `data/vinowhisper/models`, `data/vinowhisper/transcripts`). Migrate from native by copying `~/.config/vinowhisper` and `~/.local/share/vinowhisper` while neither is running.
- **Do not install alongside native:** Both share app ID `io.github.karanshukla.vinowhisper`; remove the native install first (`vinowhisper-upgrade --uninstall`).
- **Sandbox permissions:** Requests `--device=all` (for `/dev/accel` and GPU), `--filesystem=home`, `--share=network`, Wayland, PipeWire/PulseAudio, tray/notifications/MPRIS/FileManager D-Bus names, and `org.freedesktop.Flatpak`; shortcuts, autostart, file dialogs, and dictation typing/clipboard use XDG portals.
- **Headless Sway/compositors:** `restart` requires `WAYLAND_DISPLAY` in the D-Bus activation environment (`exec dbus-update-activation-environment --systemd WAYLAND_DISPLAY XDG_CURRENT_DESKTOP`).

## OpenVINO and `transformers` version pins

- **`openvino>=2026.4.1`:** Required for the NPU static Whisper pipeline (`STATIC_PIPELINE=True`) and shared NPU compatibility with `vinoSpeak` and `vinoPop`.
- **`transformers<5.4`:** Required in `vinowhisper[export]`. `transformers` 5.4.0+ stops emitting an internal `cache_position` tensor name that OpenVINO's static NPU decoder looks up at `generate()`, causing NPU exports to fail (stateful CPU/GPU exports are unaffected). `optimum-intel` also caps it (below 5.16 as of 2.4.1); `transformers` is only used during export, never at runtime ([SECURITY.md](../SECURITY.md)).

## Model export and verification

Model export runs two checks:

1. **Pinned source download (`vinowhisper/model_sources.json`):** `vinowhisper.source` downloads the pinned commit into `models/source/` and verifies every file's SHA-256 before `optimum-cli` runs with `HF_HUB_OFFLINE=1`. Unpinned `--model` repositories warn and bypass source verification.
2. **Export check (`vinowhisper/export_checks.json`):** Checked by setup and `vinowhisper-doctor` after export:

| Status | Meaning | Blocks setup |
|---|---|---|
| `ok` | Every expected file is present and the toolchain is not known-bad | No |
| `unchecked` | No entry for this model/variant, or no readable toolchain in the export | No |
| `incomplete` | Expected files missing, usually an interrupted export | Yes |
| `known_bad` | Toolchain known to produce a broken export | Yes |

The exported files are not hashed: their bytes change with every toolchain release. The source download in step 1 is the integrity check.

## Optional tools

- **Desktop overlay:** comes with the release installer. After a pip install, `vinowhisper-setup --gui` installs SHA-256 verified `vinowhisper-tray` and `vinowhisper-gui` binaries from GitHub Releases (or builds with Cargo from a checkout). See [tray.md](tray.md).
- **NPU platform data:** `vinowhisper-setup --ovfetch` installs [ovfetch](https://github.com/karanshukla/ovfetch) for platform checks in `vinowhisper-doctor` and `ovfetch npu install` ([hardware.md](hardware.md#platform-data-from-ovfetch)).

## Uninstalling

```bash
vinowhisper-upgrade --uninstall
```

From a checkout install, run:

```bash
curl -fsSL https://github.com/karanshukla/vinoWhisper/releases/latest/download/install.sh | bash -s -- --uninstall
```

This stops the server and tray, removes desktop entries/icons, uninstalls the package and `~/.local/bin` links, and deletes models and caches (and the managed clone at `~/.local/share/vinowhisper/src` if clean). Saved sessions (`~/.local/share/vinowhisper/transcripts`), config (`~/.config/vinowhisper`), state (`~/.local/state/vinowhisper`), exported documents, `uv`, `ovfetch`, `~/.local/lib/ovfetch-npu`, and `~/.cache/ze_intel_npu_cache` are preserved.

To delete individual models without uninstalling, use Settings → Speech / Cleanup, or run `vinowhisper-whisper model delete`, `vinowhisper-canary model delete`, `vinowhisper-cohere model delete`, or `vinowhisper-cleanup model delete`.

## Pinning the terminal on top

On KDE KWin, open **System Settings → Window Management → Window Rules**, match your terminal window, and enable **Keep Above Other Windows** (optionally **Skip Taskbar**, **Skip Pager**, and borderless).

