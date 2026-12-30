# Overlay and dictation

`vinowhisper-tray` displays live captions in a floating box above other windows (including fullscreen video), adds a system tray icon and global shortcuts, and provides hold-to-talk and hands-free dictation. It spawns `vinowhisper-caption --json` and `vinowhisper-dictate --json`, adding no dependencies to the Python package.

## Install

The [release installer](install.md) includes it. After a pip install, or to add it later:

```bash
vinowhisper-setup --gui
```

`vinowhisper-setup --gui` downloads SHA-256 verified `vinowhisper-tray-x86_64-linux` and `vinowhisper-gui` binaries from GitHub Releases into `~/.local/bin`, writes desktop launchers, and offers autostart. From a git checkout (or if no pin exists), it builds with Cargo instead:

```bash
cargo build --release --locked --manifest-path tray/Cargo.toml
install -Dm755 tray/target/release/vinowhisper-tray ~/.local/bin/vinowhisper-tray
cargo build --release --locked --manifest-path gui/Cargo.toml
install -Dm755 gui/target/release/vinowhisper-gui ~/.local/bin/vinowhisper-gui
vinowhisper-tray --install --autostart
```

Packagers can export `.desktop` files and icons with `vinowhisper-tray --export-desktop DIR`. Override the caption binary path with `--caption PATH` or `$VINOWHISPER_CAPTION`.

## Using the overlay

Launch **vinoWhisper** from the app menu to open the settings window; this also starts the tray, with captions hidden. Show the captions with the shortcut, the tray icon, the entry's **Show or Hide Captions** action or `vinowhisper-tray`. Clicks pass straight through the floating box to windows underneath. Pending words render dimmed, and a non-NPU fallback adds a red border.

### Controls

- **Global shortcuts:** `Meta+Alt+C` toggles captions; `Meta+H` triggers [dictation](#dictation).
- **Tray icon:** Left-clicking toggles captions; the menu exposes **Show captions**, **Listen to**, **Recent dictations**, the dictation shortcut, **Settings…** (`vinowhisper-gui`), **Start at login**, and **Quit**.
- **CLI commands** (forwarded to the running tray instance):
  - `vinowhisper-tray show | hide | toggle | quit | restart`
  - `vinowhisper-tray dictate | dictate-press | dictate-release`
  - `vinowhisper-tray settings` (opens the settings window, starting the tray if needed)
  - `vinowhisper-tray reload` (reloads `gui.json` and `language.json`; exits 1 if dictating during a language switch)
  - `vinowhisper-tray shortcuts` / `configure-shortcut`

### Behavior and configuration

- **Hiding stops capture:** Hiding the box stops `vinowhisper-caption` so the server can idle out ([architecture.md](architecture.md)).
- **Auto-hide on silence (`hide_after_silence_s`):** Hides the box after sustained silence (`0` disables).
- **Passive tray icon (`tray_idle_minutes`):** Marks the tray `Passive` after idle time so Plasma tucks it away (`0` disables).
- **Saving transcripts (`save_transcripts`):** Off by default; passes `--transcript` on the next caption start ([sessions.md](sessions.md)).
- **Config files:** UI settings live in `~/.config/vinowhisper/gui.json`; speech model, language, and task live in `~/.config/vinowhisper/language.json`.

### Global shortcuts

On Wayland, `xdg-desktop-portal` manages global shortcuts (on Plasma, confirm the first-run dialog and rebind later under **System Settings → Shortcuts → vinoWhisper** or Settings → Shortcuts → **Change…**). The `shortcut` key in `gui.json` (default `LOGO+ALT+C`) sets only the initial preferred trigger.

### Without a shortcuts portal

Sway, niri, and COSMIC do not implement `GlobalShortcuts`, and Hyprland ignores `preferred_trigger`. Bind the tray commands directly in your compositor (`dictate*` requires the tray to be running via `--autostart` or `--hidden`):

| Command | Action | Bind to |
|---|---|---|
| `vinowhisper-tray toggle` | Show/hide captions | Key press |
| `vinowhisper-tray dictate-press` | Dictation key down | Key press |
| `vinowhisper-tray dictate-release` | Dictation key up | Key release |
| `vinowhisper-tray dictate` | Tap toggle | Key press |

**Sway (`~/.config/sway/config`):**

```
bindsym --no-repeat $mod+Alt+c exec vinowhisper-tray toggle
bindsym --no-repeat $mod+h exec vinowhisper-tray dictate-press
bindsym --release $mod+h exec vinowhisper-tray dictate-release
```

**Hyprland (`~/.config/hypr/hyprland.conf`):**

```
bind = SUPER ALT, C, exec, vinowhisper-tray toggle
bind = SUPER, H, exec, vinowhisper-tray dictate-press
bindr = SUPER, H, exec, vinowhisper-tray dictate-release
```

**niri (`~/.config/niri/config.kdl`):**

```
binds {
    Mod+Alt+C repeat=false { spawn "vinowhisper-tray" "toggle"; }
    Mod+H repeat=false { spawn "vinowhisper-tray" "dictate"; }
}
```

**COSMIC:** Add custom keyboard shortcuts for `vinowhisper-tray toggle` and `vinowhisper-tray dictate`.

## Dictation

Dictation types spoken text into whichever window has focus:

- **Hold-to-talk:** Hold `Meta+H`, speak, and release to type.
- **Hands-free:** Tap `Meta+H` quickly to start, then tap again to finish or pause speaking to auto-stop.

Typing and clipboard fallback use `org.freedesktop.portal.RemoteDesktop`. First use prompts for permission and keeps a persistent session open until `typing_idle_minutes` passes (`0` keeps it open until quit), storing KDE's restore token in `~/.local/state/vinowhisper/remote-desktop.token`. Compositors without `RemoteDesktop` (Sway, niri, COSMIC) show "Not typed" and keep the text in **Recent dictations**. Line breaks and tabs are mapped to spaces so typing into a terminal never executes a command.

### Pausing media while you dictate

Enable **Pause media** on Settings → Dictation (`pause_media` in `gui.json`, off by default) to pause active MPRIS players when dictation starts and resume them afterward.

### A space between dictations

Enable **Space between dictations** on Settings → Dictation (`smart_spacing` in `gui.json`, off by default) to prepend a space when dictating again shortly after a previous paste that did not end in whitespace.

### Cleaning up what you say

Optional (beta, off by default). Enable **Clean up dictation** on Settings → Cleanup to run SmolLM3-3B locally before typing. **Cleanup only deletes words** (fillers, stammers, self-corrections, and spoken edits like `"scratch that"`); it never inserts or rewords text. Say **literal** before a command to keep it.

| You say | Typed output |
|---|---|
| "So um I think we should uh ship it on Friday." | "So I think we should ship it on Friday." |
| "We need that that fixed." | "We need that fixed." |
| "Let's meet at three, no wait, four in the lobby." | "Let's meet at four in the lobby." |
| "Send the invoice. Remind Sam about lunch. Scratch that. Call the dentist." | "Send the invoice. Call the dentist." |
| "The release is ready for review, delete that last word." | "The release is ready for." |
| "To undo it, say literal scratch that." | "To undo it, say scratch that." |

In default **Smart** mode, cleanup runs only when a cue word or duplicate appears; **Every dictation** runs it on all utterances. Timeouts or validation refusals fall back to the raw transcript.

#### Word replacements and personal vocabulary

- **Replacements (`~/.config/vinowhisper/replacements.json`):** Case-insensitive whole-word map (e.g. `{"open vino": "OpenVINO", "k8s": "Kubernetes"}`), applied after cleanup on dictation only.
- **Vocabulary (`~/.config/vinowhisper/vocabulary.txt`):** One term per line (`#` comments ignored), editable via Settings → Dictation → **Vocabulary** or **Recent dictations → Add to dictionary…**. Applies spelling correction on every device/model, and decoder prompting on GPU/CPU or NPU with the step export ([models.md](models.md)).

#### LLM cleanup (beta)

With Cohere Transcribe selected, the speech model leaves out fillers and stammers itself while **Clean up dictation** is on. SmolLM3 is then only needed for spoken edits like "scratch that".

Uses SmolLM3-3B (`arankays/SmolLM3-3B-int4-cw-ov`, pinned in `vinowhisper/cleanup_model.json`), warmed on key press and unloaded after `CLEANUP_IDLE_UNLOAD_S`. Configuration (`~/.config/vinowhisper/cleanup.json`, env vars override):

| Environment variable | JSON key | Default |
|---|---|---|
| `VINOWHISPER_CLEANUP` | `enabled` | `false` |
| `VINOWHISPER_CLEANUP_BUDGET_S` | `budget_s` | `4.0` |
| `VINOWHISPER_CLEANUP_MODE` | `mode` | `smart` (`smart` or `always`) |

#### Dictation debugging

- `VINOWHISPER_CLEANUP_DEBUG=1`: logs noise-gate verdicts, raw transcripts, and cleanup outputs to `stderr`.
- `VINOWHISPER_DICTATE_AUDIO_DIR=<dir>`: saves recent dictation WAVs (`0700`/`0600`), replayable with `scripts/decode_wav.py`.
- `VINOWHISPER_DICTATE_TRACE=1`: logs timing markers only (no text or audio).

### Settings window and screen readers

- `vinowhisper-gui` disables vsync so hidden windows do not stall on KWin frame callbacks.
- When a screen reader is active (`org.a11y.Status.ScreenReaderEnabled`), `tray/src/announce.rs` mirrors errors and warnings as desktop notifications (never dictated text).

## Where it works

The overlay uses Wayland's `wlr-layer-shell` (*overlay* layer) so it floats above fullscreen windows:

| Desktop | Overlay | Tray | Shortcut | Dictation typing |
|---|---|---|---|---|
| KDE Plasma (Wayland) | Yes | Yes | Portal | `RemoteDesktop` portal |
| Hyprland | Yes | Needs SNI tray | Bind in `hyprland.conf` | Portal if enabled; else Recent dictations |
| Sway, niri, COSMIC | Yes | Needs SNI tray | Bind commands | None (no `RemoteDesktop` portal) |
| GNOME | No (`wlr-layer-shell` unsupported) | AppIndicator extension | Portal | — |
| X11 | No | — | — | — |

On unsupported compositors, `vinowhisper-tray` exits with an error; use `vinowhisper-caption` in a terminal instead.

## How it fits together

```
vinowhisper-tray ──spawns──> vinowhisper-caption --json ──HTTP──> vinowhisper-server (NPU)
      │   ▲                          │
      │   └──── one JSON event per line on stdout
      ├──spawns──> vinowhisper-dictate --json ──HTTP──> (same server)
      │              ▲ start / stop / cancel on stdin
      ├── tray (StatusNotifierItem over D-Bus)
      ├── shortcuts (xdg-desktop-portal GlobalShortcuts)
      ├── typing & clipboard (RemoteDesktop portal)
      └── $XDG_RUNTIME_DIR/vinowhisper-tray.sock (show/hide/toggle/dictate/quit)
```

- **Roll-up lines (`tray/src/rollup.rs`):** Advances the top line only onto confirmed words so dimmed pending words do not shift existing lines up and down; hides pending words while translating from non-English languages.
- **Drawing (`tray/src/paint.rs`):** The caption card and dictation pill are vino-ui's `overlay` widgets, laid out by egui and drawn on the CPU into the Wayland buffer. System fonts load only when a caption has a character Inter lacks.
- **Light and dark (`tray/src/appearance.rs`):** Follows the Settings portal's `color-scheme` live, and stays dark without a portal. `VINO_UI_THEME=light|dark` overrides it.
- **Process lifecycle:** Stopping captions sends `SIGINT` so pending words flush; `PR_SET_PDEATHSIG` ensures children exit if the tray crashes.
- **Single-instance socket:** Secondary invocations forward over `$XDG_RUNTIME_DIR/vinowhisper-tray.sock` with `SO_PEERCRED` UID checks.

## Why Rust

`PySide6-Essentials` adds heavy wheel dependencies and Fedora's system `PyGObject` targets Python 3.14. Using pure-Rust crates (`smithay-client-toolkit`, `vino-ui`, `ksni`, `ashpd`) produces a standalone libc-only binary that renders directly into Wayland SHM buffers with zero Python runtime dependencies.

## The icon

Generated procedurally from `tray/src/icon.rs` (`VINOWHISPER_BLESS_ICONS=1 cargo test` updates `docs/assets/` SVGs).

## Troubleshooting

Run `vinowhisper-tray` from a terminal to view logs.

| Symptom | Cause and fix |
|---|---|
| `no global shortcut (... An app id is required)` | Missing `.desktop` launcher; run `vinowhisper-tray --install` |
| `vinowhisper-caption was not found` | Not on desktop `PATH`; run `vinowhisper-tray --install --caption /path/to/vinowhisper-caption` |
| Box shows `not reachable` | Server issue; run `vinowhisper-doctor` |
| No tray icon | Missing StatusNotifierItem host (e.g., GNOME without AppIndicator) |
| `does not offer wlr-layer-shell` | GNOME or X11 ([Where it works](#where-it-works)); use `vinowhisper-caption` |
| Dictation: `vinowhisper-dictate was not found` | Run `pip install -U vinowhisper && vinowhisper-setup` |
| Dictation: "Remote control" notification | Raise **Settings → Dictation → Keep typing access** (`0` keeps session open) |
| `no global shortcut` in log | Bind commands [in the compositor](#without-a-shortcuts-portal) |
| Dictation: `Not typed` | Portal refused or unavailable; check **Recent dictations** or restart tray |
| Dictation key press ignored | Previous dictation is still transcribing; debug with `VINOWHISPER_TRAY_TRACE=1` |
| Old behavior or icon after upgrade | Run `vinowhisper-tray restart`, or clear `~/.cache/icon-cache.kcache` on Plasma |

