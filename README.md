<p align="center"><img src="https://raw.githubusercontent.com/karanshukla/vinoWhisper/main/docs/assets/vinowhisper.svg" width="96" height="96" alt="vinoWhisper logo"></p>

<h1 align="center">vinoWhisper</h1>

<p align="center">Live captions and voice typing for Linux, running locally on your Intel NPU.</p>

<p align="center"><img src="https://raw.githubusercontent.com/karanshukla/vinoWhisper/main/docs/assets/demo.svg" width="800" alt="A video plays with captions in a floating box. New words appear dimmed, then turn white. Then Meta+H is held over a text editor, a Listening box shows, and the spoken sentence is typed out."></p>

vinoWhisper captions whatever your computer is playing, and types what you say into any window. The audio never leaves your machine, and there is no account.

## What it does

- Captions system audio, your microphone, or both sides of a call.
- Floats the captions over other windows, fullscreen video included, or prints them in a terminal.
- Types for you: hold `Meta+H`, talk, let go. An optional local LLM removes the filler words.
- Transcribes audio and video files, and saves sessions you can summarise and export.
- Understands French, German and Spanish too, and can translate them to English. [Canary 1B v2](https://docs.vinowhisper.com/models/#other-languages) adds more European languages, and [Cohere Transcribe 2 Nano](https://docs.vinowhisper.com/models/) captions faster.

## Install

```bash
curl -fsSL https://github.com/karanshukla/vinoWhisper/releases/latest/download/install.sh | bash
```

You get the floating box, tray icon, voice typing and settings window too. For the terminal commands without them, add `-s -- --no-gui` after `bash`.

The installer checks the release, then runs `vinowhisper-setup`, which shows you every command and asks before running it.

| To | Run |
|---|---|
| Install with pip instead | `pip install vinowhisper && vinowhisper-setup` |
| Install the Flatpak | `flatpak install --user vinowhisper-x86_64.flatpak` ([details](https://docs.vinowhisper.com/install/#flatpak)) |
| Upgrade | `vinowhisper-upgrade`, or **Check for updates** in Settings |
| Add or drop the window later | `vinowhisper-upgrade --gui` or `vinowhisper-upgrade --no-gui` |
| Uninstall | `vinowhisper-upgrade --uninstall` (keeps your sessions and settings) |

## Requirements

- An Intel NPU is best. Intel GPUs and plain CPUs work with more delay. AMD NPUs don't work.
- PipeWire or PulseAudio.
- Python 3.11 to 3.13. [3.14 can't export the Whisper model](https://docs.vinowhisper.com/install/).
- For the floating box: KDE Plasma, Sway, Hyprland, niri or COSMIC. GNOME doesn't support it.

Distros don't package the compiler library the NPU needs. `vinowhisper-doctor` checks for it and prints the steps to install it.

## Usage

```bash
vinowhisper-caption                    # caption what's playing
vinowhisper-caption --source both      # caption a call, both sides
vinowhisper-transcribe lecture.mp3     # transcribe a file
vinowhisper-tray                       # floating box and tray icon
vinowhisper-setup --language fr        # switch language (fr, de, es, auto)
vinowhisper-doctor                     # check devices, models and audio
```

`Meta+Alt+C` shows or hides the floating box. Add `--help` to a command for its other options.

## Limits

- **Captions run behind speech.** A word prints only once two overlapping passes agree on it, so the text doesn't rewrite itself in front of you. `--window` trades context for less delay ([Latency](https://docs.vinowhisper.com/latency/)).
- **Wording can still drift** a little when a passage is decoded again with more context.
- **Voice typing needs the RemoteDesktop portal.** Sway, niri and COSMIC don't have it, so your text lands in **Recent dictations** instead.
- **Only Fedora has been tested on real hardware.** Setup knows the package commands for [other distros](https://docs.vinowhisper.com/install/#supported-distros), but those and PulseAudio capture are unverified.

If it breaks on your machine, open an [issue](https://github.com/karanshukla/vinoWhisper/issues) with the output of `vinowhisper-doctor --json`.

## Docs

Everything else is at [docs.vinowhisper.com](https://docs.vinowhisper.com/install/): [captions](https://docs.vinowhisper.com/terminal/), [voice typing](https://docs.vinowhisper.com/tray/), [sessions](https://docs.vinowhisper.com/sessions/), [models](https://docs.vinowhisper.com/models/), [hardware](https://docs.vinowhisper.com/hardware/), [audio](https://docs.vinowhisper.com/audio/), [echo cancellation](https://docs.vinowhisper.com/echo/), [debugging](https://docs.vinowhisper.com/debugging/), [architecture](https://docs.vinowhisper.com/architecture/) and [development](https://docs.vinowhisper.com/development/).

[Contributing](https://github.com/karanshukla/vinoWhisper/blob/main/CONTRIBUTING.md) · [Security](https://github.com/karanshukla/vinoWhisper/blob/main/SECURITY.md) · [Changelog](https://github.com/karanshukla/vinoWhisper/blob/main/CHANGELOG.md)

## License

[MIT](https://github.com/karanshukla/vinoWhisper/blob/main/LICENSE). Part of [vinoPilot](https://vinopilot.ca): Copilot+ PC features for Linux, running locally on an Intel NPU.
