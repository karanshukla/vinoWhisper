<p align="center">
  <img src="https://raw.githubusercontent.com/karanshukla/vinoWhisper/main/docs/assets/vinowhisper.svg" width="112" alt="The vinoWhisper mark: a dark caption box with green voice bars turning into lines of text">
</p>

# vinoWhisper

[![PyPI](https://img.shields.io/pypi/v/vinowhisper?logo=pypi&logoColor=white)](https://pypi.org/project/vinowhisper/)
[![Python](https://img.shields.io/pypi/pyversions/vinowhisper)](https://pypi.org/project/vinowhisper/)
[![License](https://img.shields.io/badge/license-MIT-blue)](https://github.com/karanshukla/vinoWhisper/blob/main/LICENSE)
[![CI](https://github.com/karanshukla/vinoWhisper/actions/workflows/ci.yml/badge.svg)](https://github.com/karanshukla/vinoWhisper/actions/workflows/ci.yml)
[![Ruff](https://img.shields.io/endpoint?url=https://raw.githubusercontent.com/astral-sh/ruff/main/assets/badge/v2.json)](https://github.com/astral-sh/ruff)

Local live captions and voice dictation for Linux, running on an Intel NPU via `openvino-genai` (with Intel GPU and CPU fallbacks). Audio capture and transcription stay on your machine with no cloud services or accounts. Captions appear in your terminal or in an optional floating Wayland overlay that also supports hold-to-talk and hands-free dictation.

<img width="1237" height="530" alt="vinoWhisper captioning a video, with the status bar pinned at the bottom" src="https://github.com/user-attachments/assets/f263eabf-f1f4-4ab2-9b68-bc50eaf92ea0" />

```bash
pip install vinowhisper && vinowhisper-setup && vinowhisper-caption
```

## How it works

- **Append-only transcripts:** Words print only after consecutive overlapping windows agree (LocalAgreement-2), keeping terminal scrollback intact while a dimmed `hearing…` line shows pending words ([Latency](https://docs.vinowhisper.com/latency/)).
- **On-demand server:** A background server holds the loaded model on a private Unix socket and exits automatically when idle ([Architecture](https://docs.vinowhisper.com/architecture/)).
- **Verified models:** Model downloads are pinned by commit and verified by SHA-256 ([SECURITY.md](https://github.com/karanshukla/vinoWhisper/blob/main/SECURITY.md)).
- **Explicit fallbacks:** Device selection prefers NPU, then GPU, then CPU, and surfaces any fallback in logs, `vinowhisper-doctor`, and the status bar ([Hardware](https://docs.vinowhisper.com/hardware/)).
- **Optional overlay and dictation:** `vinowhisper-tray` floats captions above other windows (including fullscreen video) and lets you hold `Meta+H` to dictate into the focused window, with optional local LLM cleanup to drop fillers and spoken edits ([Overlay and dictation](https://docs.vinowhisper.com/tray/)).

## Install

```bash
curl -fsSL https://github.com/karanshukla/vinoWhisper/releases/latest/download/install.sh | bash
```

The installer verifies the release wheel, installs it with [uv](https://docs.astral.sh/uv/), and runs `vinowhisper-setup`, which prints every command and asks before running it.

| Goal | Command |
|---|---|
| Install the overlay and dictation | `vinowhisper-setup --gui` |
| Install via pip | `pip install vinowhisper && vinowhisper-setup` (Python 3.11–3.13) |
| Install the Flatpak bundle | `flatpak install --user vinowhisper-x86_64.flatpak` ([Flatpak](https://docs.vinowhisper.com/install/#flatpak)) |
| Upgrade | **Check for updates** in Settings → About, or `vinowhisper-upgrade` |
| Uninstall | `vinowhisper-upgrade --uninstall` (removes models; keeps sessions and settings) |

See [Installing](https://docs.vinowhisper.com/install/) for details.

## Requirements

- **OS:** Linux (developed on Fedora with KDE Plasma / Wayland; see [Supported distros](#supported-distros))
- **Audio:** PipeWire (`pw-record`) or PulseAudio (`parec`)
- **Accelerator:** Intel NPU recommended; Intel GPU and CPU fallbacks work with higher latency; AMD NPUs are unsupported
- **Python:** 3.11–3.13 ([3.14 cannot export the Whisper model](https://docs.vinowhisper.com/install/))
- **Overlay (optional):** A Wayland compositor with `wlr-layer-shell` (KDE Plasma, Sway, Hyprland, niri, COSMIC; not GNOME)

The Intel NPU requires a userspace compiler library that distros do not package; `vinowhisper-doctor` checks for it and prints install steps ([Hardware](https://docs.vinowhisper.com/hardware/)).

## Supported distros

`vinowhisper-setup` and `vinowhisper-doctor` format package commands for Fedora, Debian, Arch, openSUSE, Gentoo, Void, Alpine, and NixOS (including derivatives and immutable variants). Only Fedora has been tested on hardware; see the [supported distros table](https://docs.vinowhisper.com/install/#supported-distros).

## Commands

```bash
vinowhisper-caption                       # caption system audio
vinowhisper-caption --source mic          # caption microphone input
vinowhisper-caption --source both         # caption a call (mic and system audio)
vinowhisper-caption --list-targets        # list playing apps for --target
vinowhisper-caption --debug               # per-cycle timings, levels, raw transcript
vinowhisper-caption --record ~/sess       # save session audio and events for replay
vinowhisper-caption --plain > out.txt     # plain output without status bar
vinowhisper-caption --json                # one JSON event per line (used by the overlay)

vinowhisper-transcribe lecture.mp3        # transcribe an audio/video file into a session

vinowhisper-setup --language fr           # set up multilingual model (fr, de, es, auto)
vinowhisper-setup --language auto --task translate   # caption foreign speech in English

vinowhisper-tray                          # start the floating overlay and tray icon
vinowhisper-tray toggle                   # show/hide overlay (same as Meta+Alt+C)
vinowhisper-tray dictate                  # start/stop dictation (same as holding Meta+H)
vinowhisper-tray --install --autostart    # install launcher and autostart at login

vinowhisper-setup                         # guided setup (safe to re-run)
vinowhisper-setup --dry-run               # print planned steps without making changes
vinowhisper-server --stop                 # unload the model immediately
vinowhisper-setup --gui                   # install only the optional overlay and settings UI
vinowhisper-setup --ovfetch               # install ovfetch for NPU driver diagnostics
vinowhisper-upgrade --uninstall           # remove app and models (keeps sessions and settings)

vinowhisper-doctor                        # check devices, models, digests, and audio
vinowhisper-doctor --json                 # JSON diagnostics for bug reports
vinowhisper-doctor --no-probe             # skip the live level probe

vinowhisper-replay ~/sess --restitch      # re-run stitcher offline on recorded transcripts
vinowhisper-replay ~/sess --sweep 8,12,20 # benchmark window sizes on recorded audio
```

## Languages

French, German, and Spanish work offline via Whisper's multilingual `whisper-small` model (`vinowhisper-setup --language fr`), and `--task translate` translates them to English. Canary 1B v2 adds support for more European languages ([Speech models](https://docs.vinowhisper.com/models/#other-languages)).

## Documentation

| Page | Covers |
|---|---|
| [Installing](https://docs.vinowhisper.com/install/) | Installers, OpenVINO/transformers pins, digests, and Flatpak |
| [Terminal captions](https://docs.vinowhisper.com/terminal/) | Scrollback, paragraph breaks, level meter, transcripts, and two-lane calls |
| [Overlay and dictation](https://docs.vinowhisper.com/tray/) | Floating box, tray, shortcuts, dictation, local LLM cleanup, and compositors |
| [Saved sessions](https://docs.vinowhisper.com/sessions/) | `.vwsession` bundles, background summaries, file import, and export |
| [Speech models](https://docs.vinowhisper.com/models/) | Whisper, Canary 1B v2, multilingual mode, and translation |
| [Hardware](https://docs.vinowhisper.com/hardware/) | Device selection, NPU vs. stateful exports, and driver troubleshooting |
| [Audio capture](https://docs.vinowhisper.com/audio/) | PipeWire vs. PulseAudio, mute behavior, and Silero VAD gating |
| [Echo cancellation](https://docs.vinowhisper.com/echo/) | Speaker echo removal for two-lane calls |
| [Latency](https://docs.vinowhisper.com/latency/) | Window sizing, stitcher overlap rules, and wording drift |
| [Debugging](https://docs.vinowhisper.com/debugging/) | `--record`, offline replay, and `vinowhisper-doctor` |
| [Architecture](https://docs.vinowhisper.com/architecture/) | On-demand server, Unix socket, and power behavior |
| [Development](https://docs.vinowhisper.com/development/) | Tests, local builds, packaging, and CI |

## Limitations

- **Two-cycle latency floor:** Captions trail speech because consecutive windows must agree before committing a word; `--window` trades context for lower lag ([Latency](https://docs.vinowhisper.com/latency/)).
- **Wording drift:** Re-decoding overlapping windows with new right-context can occasionally shift phrasing.
- **Overlay and dictation portals:** The overlay requires `wlr-layer-shell` (unavailable on GNOME). Dictation types via the `RemoteDesktop` portal into whichever window has focus; compositors without it (Sway, niri, COSMIC) fall back to **Recent dictations** ([Overlay and dictation](https://docs.vinowhisper.com/tray/#dictation)).
- **NPU export requires `transformers<5.4`:** Version 5.4.0+ exports a decoder that fails on the NPU at `generate()`, so `vinowhisper[export]` pins `<5.4` ([Installing](https://docs.vinowhisper.com/install/)).
- **Untested paths:** Non-Fedora distro packages and the PulseAudio (`parec`) backend have not been verified on hardware.

## More

- [CONTRIBUTING.md](https://github.com/karanshukla/vinoWhisper/blob/main/CONTRIBUTING.md) and [Development](https://docs.vinowhisper.com/development/)
- [SECURITY.md](https://github.com/karanshukla/vinoWhisper/blob/main/SECURITY.md)
- [CHANGELOG.md](https://github.com/karanshukla/vinoWhisper/blob/main/CHANGELOG.md)

Bug reports from other hardware and distros are welcome; attach `vinowhisper-doctor --json` to an [issue](https://github.com/karanshukla/vinoWhisper/issues).

MIT licensed.

