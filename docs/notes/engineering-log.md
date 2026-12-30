# Engineering log

Dated decisions, measurements, failed experiments and bug histories, moved out of `CLAUDE.md` on
2026-12-22 with their wording unchanged. `CLAUDE.md` has the rules that came out of them.

Each entry was true on its date and is not kept current. Where two entries disagree the later one wins,
and the code wins over both. Some entries point at tables in `docs/` that were cut on 2026-12-10; those
are in git history (`git show 51cd152^:docs/latency.md`).

This folder is not part of the docs site, which only publishes `docs/*.md`.

## What this is

NPU-accelerated local **live captioning** for a Fedora/KDE Plasma 6 (Wayland)
laptop with an Intel NPU (Wildcat Lake/Panther Lake, 16 TOPS). Uses OpenVINO
GenAI's `WhisperPipeline` running on-device (`device="NPU"`). Captures system
audio (or the mic) continuously, transcribes overlapping windows, and prints
captions to the terminal, or, optionally, draws them in a floating Wayland
overlay (`tray/`, Rust, added 2026-09-12).

Originally scoped as toggle-mode voice typing (record, transcribe, inject text
via `ydotool`), pivoted 2026-08-03 to live captioning.
**Voice typing came back 2026-09-21 as dictation in the overlay** (issue #12),
built differently: see "Dictation" below.

**Canonical design doc, read this first:**
[wildcat-lake-linux/input/f5-voice-typing.md](https://github.com/karanshukla/wildcat-lake-linux/blob/main/input/f5-voice-typing.md)
in the sibling `~/Development/wildcat-lake-linux` repo. That doc has the full
rationale, the live-system facts confirmed before any code was written here,
and the benchmark tables. This file is a working-context summary, not a
replacement. If the two disagree, the design doc is the one kept current with
actual investigation. Update it when things here diverge.

## Status

The full loop is built and has run against real content, compared side by side
against YouTube's own generated captions as ground truth.

Confirmed working:
- NPU (`Intel(R) AI Boost`) doing real inference, not a silent CPU fallback.
  Cross-checked: the same non-stateful export fails outright on `device="CPU"`
  with a `beam_idx` port error, so NPU succeeding is a distinct code path.
- whisper-small.en on NPU at ~1.19s per 30s-window `generate()` call, correct
  transcription, first streamed token at ~0.204s and a readable first sentence
  by ~0.32s.
- Continuous capture off a sink monitor, cross-window stitching, and captions
  on screen.

Reported problems, and where each one stands after the 2026-08-06 review:

| Problem | Status |
|---|---|
| Laggy captions | Root-caused to window size driving decode length. Default window cut 29.5s to 12s, plus a minimum-hop guard. Measured 2026-09-12: 0.70s mean decode at 12s on real speech, hop 0.74s, lag floor ~1.5s. |
| Incorrect captions | Two real stitching bugs fixed 2026-08-06, and three more 2026-09-12 (see Bugs found below). Wording drift across cycles is inherent; what it used to do to the stitcher is not. |
| Model download had no integrity check | Fixed 2026-09-04 (issue #9): sha256 pins on the exported IR, checked by the wizard, the convert script and the doctor. Found the transformers 5.4.0 export break below on the way. |
| Nothing works while muted | **Misdiagnosed.** Measured 2026-08-07: muted, with audio playing, the sink monitor reads 0.08578 against the app's 0.08781. Mute does not silence it. The likely real cause is muting the *app* rather than the system, which nothing can capture around. See the gotcha below. |

The captions shortcut exists as of 2026-09-12: `vinowhisper-tray` asks the portal for Meta+Alt+C, the user confirmed
it in Plasma's dialog, and toggling worked. Meta+H was Ghostty's
`new-window` until 2026-09-21, when the user unbound it and dictation took it.

**2026-08-13: distribution and the "other" aspects.** The tool now assumes
less about the machine it runs on: automatic NPU>GPU>CPU selection with loud
warnings anywhere below NPU, a PulseAudio capture fallback, a distro table
covering eight package families, `vinowhisper-setup` (guided install),
`scripts/install.sh`, a test suite, and CI.
**Most of the new hardware paths have still not run on hardware.** The CPU
and Intel GPU fallbacks and the stateful export have, as of 2026-09-12 (2.30s
and 0.95s per 12s window). The PulseAudio backend and every non-Fedora
package name are unverified; treat them as best-effort until someone reports
otherwise.

**2026-09-12: beyond the Intel NPU.** Asked for by the user: GPU support, AMD
NPU support, and a survey of what stands between this and "complete". What it
found, in the order it matters:

- **OpenVINO's device list cannot tell "no GPU" from "an Intel GPU with no
  compute runtime".** This laptop was in the second case (Xe3 iGPU
  `8086:fd80`, no `/etc/OpenCL/vendors`), and the doctor had three NPU checks
  and no GPU check. `devices.hardware()` reads the PCI bus from sysfs so the
  doctor and wizard can name it. `distro.GPU_RUNTIME` had package names for
  seven families and nothing read it.
- **AMD NPUs report PCI class `0x1180`**, which Intel reuses for thermal and
  telemetry devices (two sit on this bus), so they are matched by the
  `amdxdna` driver or its ID table, never by class.
- **Both Fedora install lines named `level-zero`**, which Fedora has no
  package or Provides for (the loader is `oneapi-level-zero`), so `dnf install
  -y` failed outright. This was the one family the table called confirmed.
- **AMD NPU: nothing to ship.** OpenVINO has no AMD NPU plugin, and the only
  Linux runtime running Whisper on one is FastFlowLM, XDNA2-only and
  large-v3-turbo-only, with proprietary kernels and XRT built from source on
  Fedora. It is detected and reported as present and unusable.
- **Non-Intel GPUs: whisper.cpp over Vulkan is the candidate**, one engine for
  AMD, NVIDIA and Intel with no ROCm or CUDA. Its PyPI wheels are CPU-only, so
  it would ship as a pinned release asset like the overlay. On CPU it takes
  4.79s per 12s window against OpenVINO's 2.30s (v1.9.4, 6 threads,
  2026-09-12), so its case rests entirely on Vulkan. Needs a backend seam in
  `transcriber.py`, which is OpenVINO end to end.
- **Intel iGPU through OpenVINO: 0.95s per 12s window** (p90 1.15-1.31s)
  once `intel-compute-runtime` 26.22 was installed, which is the first release
  listing Wildcat Lake as production. That is about 35% behind the NPU's 0.70s
  and well ahead of the CPU. Two of fifteen loads segfaulted inside the GPU
  plugin's `compile_model` (a null read in
  `IStreamsExecutor::Config::update_executor_config`); decoding never failed,
  and ten further load-and-decode runs did not reproduce it. Cause unknown.

`convert_model.sh` takes `--out`, not an `OUT_DIR` environment variable; it
initialises `OUT_DIR=""` itself. Setting the variable exports into the real
model directory, which is how the NPU export on this laptop was overwritten on
2026-09-12 by a transformers 5.3.0 export (it decodes at 0.75s per 12s window,
but reports drift against the 2026.2.1 pin).

## The UI, and why it is Rich and not Textual

Scope, set explicitly by the user 2026-08-06: turn on and go. No complex
interactions, no app. Setup can be a wizard or scripts later if it needs any.
Do not grow this into a full TUI application without being asked.

Rich, not Textual, and the reason is structural rather than taste:

- **The transcript is append-only.** LocalAgreement-2 means a word is never
  revised once printed, so it belongs in the terminal's own scrollback, where
  it survives quitting and where native selection and search still work. Only
  the status line needs to redraw, which is exactly `rich.live.Live`.
- **Textual owns the event loop and (by default) the alternate screen.** That
  would put the transcript in an in-app widget: gone on quit, not pipeable,
  and scrolling/selection reimplemented rather than inherited.
- **There is nothing to interact with**, so Textual's widgets, focus and input
  handling would all go unused.

Reconsider only if it grows real interaction (picking a `--target` from the UI,
a settings pane, searchable history). Because renderers are just event
consumers, that switch is a swap, not a rewrite.

### How the UI is wired

- **The loop emits events, it does not print.** `caption.caption_events` is a
  generator of `events.Ready` / `Cycle` / `Silence` / `Stopped`. `ui.RichRenderer`
  is one consumer, `caption.TerminalRenderer` another, `session.SessionWriter`
  a third, and `session.TranscriptWriter` (`--transcript`, issue #36, opt-in) a fifth. Do not add prints to the loop; add fields to the events.
- **Every stat on the bar comes off an event.** `Cycle` carries index,
  captured_s, window_s, hop_s, rms, gain, first_piece_s, total_s, the raw
  transcript, and confirmed/pending word lists. `Silence` carries elapsed
  time, rms, and the sink's mute state.
- **Pending words are shown dimmed, on purpose.** They are the visible cost of
  the two-cycle commit policy. Surfacing them turns "the captions are frozen"
  into "it is still deciding" without printing anything that might be wrong.
  This is the cheapest available fix for *perceived* lag.
- **Punctuation is not inferred, it is Whisper's.** whisper-small.en emits
  punctuation and capitalization already, so confirmed words arrive with it
  attached. Paragraphs *are* inferred, from signals already on the event
  stream: a `Silence` past `_PARAGRAPH_SILENCE_S` is a real pause, and past
  `_PARAGRAPH_MIN_WORDS` a sentence end breaks so continuous speech doesn't run
  one paragraph forever. Every break is scheduled and only applied when the
  next word actually arrives — scrollback is append-only, so a session must
  never end on a stray blank line.
- **The gutter is a hanging indent, and it is width-gated.** `[MM:SS]` on the
  first line of each paragraph, blank on continuations, elapsed rather than
  wall clock so it agrees with the status bar's clock. Suppressed entirely
  below 60 columns, where those 8 columns are worth more as text.
- **Partial lines cannot go to scrollback.** Live redraws its region directly
  below whatever was last printed and expects to start at column 0, so the
  line being built lives inside the Live region and only moves up once full.
  `ui.RichRenderer._add_words` does its own word wrapping so no word is ever
  split by the terminal.
- **`Live.update()` needs `refresh=True`.** Without it the new renderable is
  only picked up on the auto-refresh thread's next tick, so any redraw in
  between (notably the one Live does when the transcript scrolls) paints stale
  numbers. This was a real bug, caught in rendering tests, not theory.
- **Pinning the terminal is a KWin window rule**, not an app concern. It did
  become a real GUI overlay, and that one *is* a layer-shell surface; see the
  next section. The terminal UI is unchanged by it.
- **`--debug` and `--plain` fall back to `TerminalRenderer`**, and so does a
  non-TTY stdout, so piping to a file still works.

## The tray and overlay (`tray/`, Rust), added 2026-09-12

**Renamed 2026-10-10: this binary is `vinowhisper-tray`, in `tray/`.** It was
`vinowhisper-gui` in `gui/` until 1.0.0 work began; `vinowhisper-gui` is to
become the egui settings window, a separate glibc binary (egui cannot run in
the static musl build: winit `dlopen`s libwayland and libEGL, measured
2026-10-10 as `NoWaylandLib`). Everything below about "the GUI" is the tray.
`APP_ID` did not change. Launchers and login entries written by older versions
name `vinowhisper-gui`, and the launcher is never overwritten, so the tray
rewrites that command name on start (`install::migrate_legacy_command`). The
settings window is started (2026-10-11): `gui/` is an eframe window with Shortcuts, Captions and Speech pages, and `settings/` is the crate both binaries read `gui.json` and `language.json` through (path dependency, no cargo workspace, so the tray's CI and release paths did not move). It forwards tray-style arguments to `vinowhisper-tray` and takes `--page shortcuts|captions|speech|dictation`. Its look comes from `vino-ui` (karanshukla/vinoUserInterface, published to crates.io as `vino-user-interface` and renamed back to `vino-ui` in gui/Cargo.toml): the landing page's tokens plus states, Inter and JetBrains Mono as static Latin TTFs, and the group/row, switch, segmented, chip and nav widgets all three vino windows share (2026-10-28, vinoSearch#148). The window sends `vinowhisper-tray reload` after each save (`Request::Reload`, `App::reload`, which applies only what differs via `Settings::changes_from`). A changed `shortcut` cannot be applied live: the portal keeps the existing binding, so the file's trigger is only a first-bind hint. Release plumbing for the second binary is done (`overlay.SETTINGS`); not yet run as a real tagged release. The tray menu is down to Show captions, Listen to, Recent dictations, the dictation key, Settings…, Start at login and Quit; the window does the rest. IPC requests can answer (`ipc::Reply`): `shortcuts` returns the bound triggers as JSON for the Shortcuts page, and `reload` refuses a language change mid-dictation and writes `language.json` back. The window runs with `vsync: false`: with vsync, a swap waited on a frame callback KWin held back and the window stopped answering pings ("Not Responding", 2026-10-11). `gui.json` keeps its name: it is the
settings window's file too.

Asked for by the user: a GUI that floats above other applications, a tray
icon to bring it up, a keyboard shortcut (customisable), simple to install,
"not 100 deps", optional so the TUI installs without it, and, mid-build,
"preferably native code, like rust, wayland compatible." Full write-up in
`docs/tray.md`. The load-bearing facts:

- **It is a fourth event consumer, in another process.** It spawns
  `vinowhisper-caption --json` and draws what comes back; `caption.JsonRenderer`
  writes `events.to_dict` verbatim, one ASCII-escaped line each, plus an
  `Error` record. Nothing about capture or stitching is reimplemented, and the
  Python package gained zero dependencies. `tests/test_caption.py` names every
  field `tray/src/protocol.rs` reads; rename one and a Python test fails.
- **Why Rust, measured rather than guessed.** PySide6-Essentials is two wheels
  but 232MB installed. Fedora's PyGObject is built for Python 3.14, which this
  project's venv cannot be. The Rust release binary is 5.6MB (6.3MB with dictation, 2026-09-21) and links only
  libc/libm/libgcc_s (every crate is pure Rust: SCTK without libwayland or
  xkbcommon, cosmic-text parsing fontconfig's files, ksni and ashpd over zbus).
  135 crates, but only at build time.
- **Floating above everything is wlr-layer-shell's overlay layer**, above
  fullscreen windows, with no window rule. The input region is empty, so it is
  click-through and never blocks the video controls under it. GNOME has no
  layer-shell, so it exits with a message there instead of faking it with a
  normal window. Fractional scale (`wp_fractional_scale_v1` + viewporter),
  because this laptop runs at 1.5x.
- **Hidden means stopped.** Hiding sends SIGINT to the caption process, so the
  server still idles out. A hidden overlay that kept transcribing would defeat
  scale-to-zero. Measured 2026-09-12: hidden, the GUI and the server make no
  wakeups and the speaker sink suspends. The NPU runtime-suspends 100ms after
  the last inference whether or not a model is loaded, so the resident server
  costs RAM, not NPU power. A visible overlay's real cost is the capture
  holding the sink awake. Table in `docs/architecture.md`.
- **The shortcut needs a desktop file. Measured 2026-09-12 on Plasma 6.7:**
  without `io.github.karanshukla.vinowhisper.desktop`, the portal registry
  refuses the app id ("App info not found") and GlobalShortcuts refuses the
  shortcut ("An app id is required"). So `install::ensure_launcher` writes it
  on first run. Customising is the desktop's job: the tray's "Change shortcut…"
  calls the portal's ConfigureShortcuts, which opens System Settings.
- **The child cannot outlive the GUI**: `PR_SET_PDEATHSIG` in `pre_exec`. Linux
  fires it when the *spawning thread* exits, so sessions are only ever started
  from the main thread.
- **One instance per session** via `$XDG_RUNTIME_DIR/vinowhisper-tray.sock`, so
  `vinowhisper-tray toggle` works from any keybinding tool.
- **Distribution: a GitHub release asset, installed by the wizard. Not PyPI,
  not (yet) COPR.** Both were user decisions on 2026-09-12. A Rust binary
  inside a Python wheel was rejected outright. COPR is deferred, not refused:
  Fedora 44 cannot carry the Python side at all (openvino 2025.1.0 against a
  2026.4.1 floor (2026.3.1 then), and no openvino-genai, openvino-tokenizers or optimum), and
  its Rust crates are too old (smithay-client-toolkit 0.19, no cosmic-text or
  ksni), so it would be an overlay-only package with vendored crates.
  `--export-desktop` and the wizard's /usr/bin handling are the hooks left for
  it.
- **How the wizard trusts the download** (`vinowhisper/overlay.py`):
  release.yml builds the musl binary, `scripts/pin_tray_release.py` writes its
  sha256 into `vinowhisper/tray_release.json`, and only then is the wheel built,
  so PyPI's wheel pins GitHub's binary. The settings window gets the same
  treatment (`gui_release.json`, a glibc build on ubuntu-22.04), and `--gui`
  installs both. **No pin means no download**
  (characterization test), and a mismatch installs nothing and fails setup.
  This is why the whole repo has one version, held by `bump-my-version` and
  `tests/test_packaging.py`: the download URL is the Python package's version.
- **The icon is drawn as data** (`tray/src/icon.rs`, 2026-09-12). Tray
  pixmaps, the launcher SVG and `docs/assets/vinowhisper.svg` (the README
  logo) come from one list of shapes coloured from `paint.rs`'s palette, so
  the icon looks like the overlay. The symbolic tray SVG is the same
  composition redrawn on Breeze's 16px grid in one-pixel lines, voice bars in
  the launcher's green (not `ColorScheme-Accent`, which Plasma paints blue and
  which split the tray from the start menu): the first cut shrank the 64-unit shapes to a solid
  block, and the user saw it clash with the panel's outline icons. The assets are
  generated: `VINOWHISPER_BLESS_ICONS=1 cargo test` rewrites them, and a test
  fails when they are stale. The tray asks for `<APP_ID>-symbolic` by name,
  which resolves only once `install` has written it, so the first-run check
  also rewrites per-user icons that differ (they hold nothing of the user's,
  unlike the launcher).
- **The Speech page applies a model delete only once the status says it is gone**
  (2026-11-11, `whisper_delete_pending` and `canary_delete_pending`), so a delete that
  failed changes nothing on the page.
- **Rust tests follow the same rule as `tests/`**: no compositor, tray or
  portal. They draw into memory and bind scratch sockets. The `tray` CI job runs
  fmt, `clippy -D warnings` and `cargo test --locked`.

Verified on hardware 2026-09-12: the overlay drew correctly at 1.5x, `quit`
over the socket stopped both processes mid cold start, the portal dialog
bound Meta+Alt+C, and the user toggled it. **Not yet seen with real speech on
screen**, and never run on any other compositor.

## Dictation (overlay), added 2026-09-21

Asked for by the user, from issue #12: hold the F5 dictation key (it sends
Meta+H) to talk, release to type; tap to start hands-free, tap again to
finish. Rust over Python for the desktop half was the user's call. Full
write-up in `docs/tray.md`, "Dictation". What was measured before building,
and the traps found building it:

- **The key really holds.** libinput: Meta+H down on press, up on release
  (2.22s held), a tap is ~55ms. KDE's GlobalShortcuts portal delivers
  `Deactivated` on release (2.49s hold), and kglobalaccel's repeats do not
  reach the app. `dictation::TAP` is 350ms.
- **One utterance, one `Dictated`, no stitching.** `vinowhisper-dictate --json`
  takes start/stop/cancel on stdin, records the mic, and (since #54) decodes
  pieces cut at pauses while the key is held, capped at 5 minutes (see
  `docs/tray.md`). Pre-#54 it posted once, 29.5s at most. The overlay
  keeps it running idle because Python imports cost 270ms; `pw-record`
  delivers 90-290ms after spawn; 250ms of tail is kept past the release. The
  key press also calls `/health`, so a cold model load overlaps the speech.
- **Typing is the RemoteDesktop portal only, since 2026-11-14** (`tray/src/portal.rs`),
  one `NotifyKeyboardKeysym` per character, native and Flatpak alike: the user chose
  one input method over several. Why it changed: KWin 6.8 hides `ext_data_control`
  and `org_kde_kwin_fake_input` from any Flatpak client, on the restricted socket and
  on the host's own (globals listed inside and outside the sandbox), so the old clipboard +
  Shift+Insert could not work there. Keysyms came through exactly on Plasma 6.8.2, US
  layout (curly quotes, dashes, `€`, `ß`, accents); other layouts are untried (KDE bug
  489021).
- **A line break or tab is typed as a space.** Only a `replacements.json` value can carry
  one, and a typed Return runs the line in a terminal, which a bracketed paste never did.
- **One session, closed after `typing_idle_minutes`** (gui.json, default 5, 0 keeps it).
  KDE posts "Remote control session started" per *session start*: the old portal
  fallback opened one per dictation, which is why it was rejected 2026-09-21. One session
  held open was one notification for three presses 5 s apart (2026-11-14). A restore
  token starts later sessions with no dialog (0.01 s; new token each start). Verified
  on the laptop 2026-11-14 in the Flatpak: typing works and is faster than the
  clipboard route was; KDE's remote-control icon stays while the session is open and
  went away 5 min after the last dictation. A session
  that fails on the first key is replaced once; never after a key went out, so nothing
  is typed twice.
- **Gone with it:** uinput (and the udev rule), `zwp_virtual_keyboard_v1` (and its Sway
  1.9 modifier fix), Shift+Insert, the `wl_display.sync` before the keys, and
  data-control altogether (`clipboard.rs`). Sway, niri and COSMIC have no
  RemoteDesktop portal, so dictation there neither types nor copies, a cost the user
  accepted for the Flatpak. GNOME still has no layer-shell for the pill. Without a
  shortcuts portal, `vinowhisper-tray dictate-press` / `dictate-release` still give
  hold-to-talk (Sway needs `--no-repeat`; examples in `docs/tray.md`).
- **The clipboard is the portal's Clipboard interface on the same session**
  (2026-11-14, user's choice of one mechanism): `RequestClipboard` before `Start`, then
  `SetSelection` and a `SelectionWrite` per `SelectionTransfer`. For Recent dictations
  and text whose typing failed partway. ashpd's transfer stream borrows its proxy, so
  `portal.rs` subscribes on the zbus proxy directly. Still the Klipper secret hint. **No
  clear after a read any more**: KDE reads an offer the moment it is set (hint twice, then
  the text, before any paste; traced 2026-11-14), so read-then-clear emptied it before the
  user pasted. A copy lasts until the next one or the session closes; no primary
  selection. Notices ("Copied") now draw with no dictation in progress; `pill()` used to
  return nothing in `Phase::Idle`, so a copy's pill never showed once the last one faded.
  Verified on the laptop in the Flatpak 2026-11-14: Copied pill, repeated Ctrl+V pastes.
- **Hands-free stops itself after silence** (2026-10-07, issue #56): 0.5s of
  speech then 2.5s under `SILENCE_RMS_THRESHOLD`, counted in Python from the
  tap's chunks. The mode is only known at the key's release, after `start`,
  so the overlay sends `hands-free` then (not a `start` argument). The 2.5s
  is a guess, untested on hardware.
- `VINOWHISPER_TRAY_TRACE=1` logs every key and state change (not the text).
  One unreproduced report of a tap doing nothing; a press during
  Transcribing is ignored by design, which is the likely cause.

Not yet done: `vinowhisper-setup` links `vinowhisper-dictate` only on a fresh
run; the released overlay binary predates all of this.

## Local LLM cleanup, 2026-10-27 (issue #91)

Dictation cleanup moved from a hosted Anthropic endpoint to **SmolLM3-3B on the NPU**,
and the cloud path (API key, wallet entry, address and model fields) was removed, by the
user's choice. Picked by benchmark against Gemma 4 E2B, Qwen3-4B-2507, Qwen3-1.7B,
LFM2.5-1.2B and Phi-3.5-mini; the table is in `docs/tray.md`, "LLM cleanup". Facts that
would otherwise be re-learned:

- **Our own export, hosted at `arankays/SmolLM3-3B-int4-cw-ov`**, pinned by commit and
  per-file sha256 in `cleanup_model.json`. Made from `HuggingFaceTB/SmolLM3-3B@a07cc9a04f16`
  with `--weight-format int4 --sym --ratio 1.0 --group-size -1`. Channel-wise matters:
  a group-wise INT4 model never finished compiling on the NPU. Users download it; they
  do not export it (it needs torch, optimum and ~6 GB of RAM).
- **optimum writes its fp16 intermediate to `$TMPDIR`**, 6 GB for a 3B model, and
  `/tmp` is tmpfs here: an uncapped export global-OOM'd the laptop. Export LLMs with
  `TMPDIR` on disk and under `systemd-run --user --scope -p MemoryMax=...`.
  `convert_model.sh` and the wizard do this themselves since #124 (`~/.cache/vinowhisper/export-tmp`,
  90%-of-available cap).
- **It runs in the server** (`/cleanup`, `/cleanup/warm`), warmed at the key press,
  unloaded after `CLEANUP_IDLE_UNLOAD_S` (measured: NPU memory 2,078 MB to 8 MB), and
  cancelled server-side at the time limit so a runaway answer does not hold the lock.
- **The NPU driver pins model memory outside RSS.** Read it from
  `/proc/<pid>/fdinfo/<accel fd>` (`drm-resident-memory`); `Unevictable` in
  `/proc/meminfo` is the system-wide sign. That is how vinoPop holding Gemma for hours
  after a cancelled run was found.
- No repetition penalty for cleanup (the answer copies the input, and a penalty makes it
  reword, which the check refuses); 1.1 is what summaries will need, since greedy
  decoding looped on a long one.
- Summaries of saved sessions are built (#123, 2026-10-28): see "Saved sessions" below.

## Saved sessions (#123), added 2026-10-28

A saved caption session becomes one `.vwsession` zip (mimetype, transcript.txt,
summary.md, attestation.json) when it ends, and the server summarises it in the
background with SmolLM3. Full write-up in `docs/sessions.md`. The traps:

- **The format is a contract with vinoSearch** (karanshukla/vinoSearch#145 reads it).
  `tests/test_bundle.py` pins the layout, the mimetype bytes at offset 38 and the
  `format` string; `tests/fixtures/session_v1*.vwsession` are copied byte for byte
  into vinoSearch. Change the layout only with `vinowhisper-session/2`.
- **Summaries yield the NPU.** The server tracks caption and dictation requests apart
  from the rest (`_mark_npu_use`); a summary starts after 20 s of quiet and is
  cancelled at the next token when one arrives (`llm.Preempted`), then retried.
- **Live transcripts hold an `flock`**, which is how the server's start-up recovery
  tells a crashed session from a running one. Transcripts older than the first
  summariser run are backfill, never auto-bundled (`sessions.json` `since`).
- `vinowhisper-session` (in `session.py`) is what the sessions window runs. It is
  `vinowhisper-gui --sessions` (`gui/src/sessions_window.rs`, 2026-10-28), its own window
  like vinoSearch's search window; the settings page keeps only the summary toggle.
  The tray learns a summary finished through `summaries-ready` on its socket plus
  `$XDG_RUNTIME_DIR/vinowhisper/summaries-ready.json`.
- **The bundled Inter has no arrows** ("←" panicked egui in a test). Check glyphs
  before putting symbols in the settings window.
- **The summary's shape is assembled in code** (2026-10-30): SmolLM3 ignored a shape asked for in one pass and kept only the end of a long session, so answers are prefilled (`-`, `#`), key points are spread across chunks and stamps come from word overlap with the transcript. Details are still sometimes wrong. Measured on the NPU, table at the end of `docs/sessions.md`.

## Canary 1B v2, a second speech model (#143), added 2026-11-06

Selectable in Settings → Speech → Speech model (`model` in `language.json`, `--model` on the
server); Whisper stays the default by the user's choice. Full write-up and numbers in
`docs/models.md`. The facts that would otherwise be re-learned:

- **Our own export and decode loop**, not optimum or `WhisperPipeline`:
  `scripts/export_canary.py` (PEP 723, its own transformers 5.22.2, because Canary needs
  >= 5.15 and the Whisper NPU export < 5.4) writes a static 12 s encoder that also emits
  the cross K/V, and a one-token stateless decoder; `vinowhisper/canary.py` drives them.
  INT8 for the NPU, fp16 for CPU/GPU (the CPU plugin cannot compile the INT8 IR).
- **The extractor counts `len // 160` frames as real, one fewer than it computes.** The
  encoder must get that mask or its output moves by up to 2.5. The numpy port matches
  transformers' to 2.3e-4 (`tests/fixtures/canary_features.npz`).
- **Separate windows flatter Canary; stitched, Whisper wins on English** (4.8% vs 5.8%
  WER). Canary hallucinates repetition loops on short startup windows, two in a row agree,
  and LocalAgreement commits them; `Stitcher.push` now drops decodes with a zlib ratio
  over 2.0 (real text <= 1.66 for both models).
- en → X translation is off: it returned English on 5-7 of 23 mid-sentence windows.
- Auto exists for Canary only with translate: it translates the same with the wrong source
  named, so the prompt names `CANARY_AUTO_SOURCE`. Auto + transcribe is refused.
- Prebuilt exports: `arankays/canary-1b-v2-{int8,fp16}-ov`, pinned in `canary_model.json`,
  fetched by `vinowhisper-canary model fetch` and the Speech page's Download row.
- Confidence commits are possible with Canary (the loop has token probabilities) and
  measured offline only: half the words 0.53 s sooner at no WER cost. Not built; it needs
  the server to send confidences to the caption client.
- `vinowhisper-setup --model` picks it, and the export step checks or downloads Canary
  instead of a Whisper export when it is selected.
- Not yet: any long run on a live caption session, or dictation with it.

## File transcription (#162), added 2026-11-09

`vinowhisper-transcribe FILE` and **Import audio or video…** in the sessions window turn a
recording into an ordinary `.vwsession`. Full write-up in `docs/sessions.md`, "From a
file". The choices that answer the issue's open questions:

- **No overlap, no stitcher.** Pieces of 15 to 29.5 s, cut at the quietest 0.3 s in
  that span (`transcribe.Segmenter`), each decoded once. Only digital silence is skipped.
- **The attestation gains `session.file`** (name, sha256, bytes) and `session.source`
  is the file name; additive, so the format is still `vinowhisper-session/1`.
- **Background priority is bounded.** Pieces carry `X-Vinowhisper-Priority: background`
  and wait for an in-flight caption or dictation decode, 5 s at most, because captions
  decode back to back.
- **Pieces shrink to 6-12 s while captions or dictation are in use** (`/health`
  `live_active`, 10 s of memory), so a caption cycle waits behind one window's decode at
  most. On the CPU run it cost 36% more time and no accuracy (7.0% against 7.4% WER).
- **`--model/--language/--task` check the running server and refuse on a mismatch.**
  They do not restart it: the server holds one model, chosen in `language.json`.
- ffmpeg first, `gst-launch-1.0` second, stdlib `wave` for 16 kHz WAV. `distro.MEDIA_DECODER`
  has a package per family; only Fedora's (`ffmpeg-free`) is checked.
- **Run on a CPU with real speech (2026-11-09), never on the NPU or a desktop.** 8.5 min
  of LibriSpeech in 25.7 s (20x) on a 4-core cloud Xeon, 6.5-7.4% raw WER, mostly spelling;
  table in `docs/sessions.md`. Both decoders ran. The window has only been rendered
  headlessly (egui_kittest with wgpu on lavapipe), which is how a header overlap at 340 px
  was found; below 560 px the button is a plus.
- A piece is retried twice (the server may restart mid-import), the file is hashed before
  decoding, the import child dies with the window, and `--yes` setup never installs ffmpeg.
- The file dialog filters by extension globs: a portal looks MIME types up by name, so
  `audio/*` may match nothing. Not checked on Plasma.
- **Two tests in `tests/test_transcribe.py` run the real ffmpeg when it is installed**, and
  skip when it is not. Kept on purpose (user's call, 2026-11-09) as the one exception to
  "anything that would shell out is monkeypatched": they caught ffmpeg's downmix level.
- **Non-speech is silence to the file segmenter** (#180, 2026-11-11): Silero VAD on the CPU
  (`vad.py`, pinned in `vad_model.json`), scaled by 1e-4 rather than zeroed (zero ties
  every pause and shrank pieces, dropping 33 words on the reading), and 3.1 s without
  speech ends a piece. Whisper's segment timestamps were tried first and rejected:
  +64% time and 6.9% to 8.6% WER on the NPU. Captions gate on it too since 2026-11-13 (`caption.SpeechGate`, docs/audio.md "Sound that is not speech"): noise and music, not mumbling.
- 2026-11-11: the detector is built inside `transcribe_file`, after the file and server
  checks; its "off" warning rides `Ready.warnings`; an inference error mid-file drops it
  for the rest of the file. Both are also `Warning` records in `--json`, which the
  sessions window shows with the import's result.
- Fixed 2026-11-09: a live Canary session used to be attested as Whisper. `Ready` now
  carries the server's `model`, and `config.served_model_id` names it for both paths.

## Speaker labels in imported files (#235), added 2026-12-22

`vinowhisper-transcribe --speakers` and Settings → Sessions → **Label speakers**, off by default.
`speakers.py` is the spike in the issue with the clustering made quadratic. Results are in
`docs/sessions.md`, "Speaker labels". All of it ran on the laptop except where it says otherwise.

- **Two passes over the file**, because who is who is only known once every voice is heard. Then
  `Segmenter` cuts at speaker changes, so a piece has one speaker and needs no word times.
- **Cutting there costs little.** WER moved -0.1, +0.2 and +1.1 points on three AMI meetings.
  Shortest turn kept, 0.5 / 1 / 2 s: ES2004a WER 25.0 / 24.9 / 24.8% and right speaker
  97.0 / 96.3 / 95.1%; TS3003a 21.6 / 21.2 / 20.9% and 98.7 / 98.5 / 97.3%. 1 s it is.
- **The label is text in `transcript.txt`**, after the stamp, like `you:`. vinoSearch reads only the
  stamp, so the format stays `vinowhisper-session/1`; `session.speakers` is additive.
- **Don't explain the labels to SmolLM3.** Every prompt line tried made it copy the transcript
  (14 of 17 points and 13 of 16, against 0 of 7 with the prompt unchanged). One 5 min clip.
- **`np.einsum`, not `@`, for the filterbank**: BLAS woke every core for a tiny product, 203 ms of
  CPU per second of audio in all against about 80 after, with two OpenVINO threads. 46-58 ms wall.
- The segmentation model comes from sherpa-onnx's repo. The onnx-community export has an `If` with
  dynamic rank, which the CPU plugin refuses until the input shape is fixed.
- **The NPU is faster and not used yet.** With fixed shapes both models compile there: segmentation
  14 ms a window against 39 on two CPU threads, a 5 s voice 7.6 ms against 156. Outputs
  were close on random input (largest difference 0.2 on the segmentation scores). It needs voices
  cropped or repeated to a fixed length, and that accuracy measured.
- Not measured: one shared laptop mic, real call audio, files over 25 minutes, languages other than
  English, and an import while live captions run.

## What was playing (#156) and pausing media (#163), added 2026-11-09

- A saved system-audio session's attestation gains `session.playing` (app, title, artist
  per entry; never the URL, art or track id), from `vinowhisper/playing.py`: MPRIS through
  `busctl` plus running PipeWire streams. Additive, still `vinowhisper-session/1`. The
  summary's `_Playing: …_` line is written by code and never shown to the model.
- `pause_media` in `gui.json` (Dictation page, off by default): the tray pauses MPRIS players
  that are `Playing` at the dictation key's press and plays only those still `Paused`
  afterwards (`tray/src/media.rs`, one worker thread).
- Both ran against fake MPRIS players on a real session bus in a container. **Neither has
  run on the laptop.** Write-ups: `docs/sessions.md` "Attestation", `docs/tray.md`
  "Pausing media while you dictate".

## Vocabulary (#161) and spacing (#120), added 2026-11-10

`~/.config/vinowhisper/vocabulary.txt`, one term per line, dictation only. Write-up and
table in `docs/tray.md`, "A personal vocabulary".

- **Two mechanisms.** `vocabulary.correct` (in `vinowhisper-dictate`, before
  replacements) fixes near-miss spellings on every device and model. Whisper on a GPU
  or CPU also gets the list as `hotwords` (`X-Vinowhisper-Vocabulary` header; the server
  reads the file).
- **The NPU gets correction only.** `pipeline_static.cpp` still asserts `hotwords` and
  `initial_prompt` unset (2026.4.1.0 and master). That is OpenVINO's wrapper, not the
  NPU: our own Whisper decode loop on the NPU (as `canary.py` does) would lift it, and
  nobody has tried. `test_characterization_the_npu_never_gets_the_prompt` pins it.
- Measured on a CPU (LibriSpeech, 47 spoken names): Whisper 28 right, 39 with correction
  alone, 47 with a 20-term prompt; Canary 35, 45 with correction. Term-free speech
  3.23% to 3.36% WER with the prompt.
- The prompt is capped at 120 tokens (~30 names): 200 tokens scored worse than no list
  on the name utterances, and OpenVINO GenAI does not trim (past 448 positions it
  returns garbage, no error).
- **The prompt makes Whisper write a listed name on noise** (7 of 45 clips). A decode
  that is only listed terms is re-run plain and dropped if the two differ; 0 of 45 after.
- **Boosting Canary's logits was tried and dropped**: 35 to 37 of 47, and a bonus on a
  word's first piece broke "Southey". It needs a beam search.
- **Canary on a CPU with AVX512_BF16 returned empty text** (OpenVINO picks bfloat16);
  `canary.py` now asks for f32 on the CPU. Found on a cloud Xeon; this laptop's CPU has
  no BF16, so it never showed here.
- Never run on an NPU, a GPU, a microphone, or in a real dictation.
- **2026-11-11 review fixes (#178's loop, unit tests only, nothing run on an NPU):**
  `vocabulary.unprompted(kind, model, step_export, language)` is the one rule the server
  and the doctor read, auto-language on the NPU included. The step models are built in
  `WhisperTranscriber.load` when a vocabulary will use them, lazily otherwise; `_unload`
  clears `_step_failed`, and a device-lost error from the step load is re-raised.
  `export_whisper.py` exits non-zero on an fp16 mismatch (INT8 only warns; the server
  loads fp16 on the NPU too). `vinowhisper-whisper` deletes and counts the step exports,
  and `present` still means a pipeline export.
- `smart_spacing` in `gui.json` (Dictation page, off by default): a space before a
  dictation whose key press comes within 30 s of the last successful paste
  (`dictation::Spacing`). A guess, since focus is invisible. Unit tests only.

## No systemd, and a Flatpak, added 2026-11-14

Asked for by the user: "vinosearch got moved to a flatpak, do the same for vinowhisper",
then "you may need to remove systemd first". Both follow vinoSearch's (its commits
347540f and 82189bc). Write-ups: `docs/architecture.md` (the server), `docs/install.md`
"Flatpak", `docs/development.md` "The Flatpak".

- **The server is started by its clients, not a socket unit** (`launch.py`).
  `client._UnixConnection` calls `launch.ensure` when the connect is refused or the
  socket is missing, so every command gets it for free. `POST /quit` and
  `vinowhisper-server --stop` replace `systemctl stop`. The device moved from the unit's
  ExecStart to `server.json`. `--stop`, setup and the installers remove old units; the
  server still accepts a systemd-passed socket so a leftover unit works meanwhile.
  `tests/conftest.py` refuses every spawn, or a test with no server would start one.
- **Lost with the unit:** `Restart=on-failure`, the journal (now
  `~/.local/state/vinowhisper/server.log`), and the seccomp hardening. The
  characterization test for the hardening was deleted with it, on purpose.
- **Each `flatpak run` is its own sandbox** with its own pid namespace and runtime dir.
  Only `$XDG_RUNTIME_DIR/app/<id>` is shared, so both sockets and the summary files go
  there (`config.runtime_dir`, `settings::sandbox::runtime_dir`). Measured in a
  container: a process started plainly dies with the sandbox that started it, so the
  server and a restarted tray are started with `flatpak-spawn --latest-version`.
- **The app id is the tray's `APP_ID`**, unchanged, so bound shortcuts survive a move to
  the Flatpak. The price: it cannot sit beside a native install.
- **The bundle has its own Python 3.13** (the 26.08 runtime's is 3.14) and no torch:
  setup makes a venv under the app's data for the export extra.
- **flatpak-builder's eu-strip breaks python-build-standalone's binary** even with
  `no-debuginfo` on that module alone; it is off manifest-wide.
- **A peer in another sandbox has pid 0** (another pid namespace), and rustix's
  `UCred` holds a non-zero `Pid`, so `socket_peercred` reads as an error there and the
  tray turned away every command. `ipc::same_user` skips the check in the Flatpak, where
  the socket's directory is the app's own. Found on headless Sway, not by a unit test.
- `/.flatpak-info` is read with `configparser` (the crate, and Python's module), at the
  user's request for crates over hand-written parsers. Both treat `;` and `#` inside a
  value as part of it; the crate's default does not, and a test pins that.
- **Speed was checked at the user's request** (2026-11-14, cloud Xeon, CPU): decode is
  the same in and out of the sandbox (0.86 s per 12 s window), `launch.ensure` adds
  nothing measurable to a cold start, and three things were slower until fixed: the
  bundle recompiled 17 stdlib modules at every start (now compiled in the manifest),
  `--stop` imported Flask to send one request (now `launch.server_main`, 0.35 s to
  0.1 s), and `launch`'s imports cost every command 4 ms (now inside its functions).
  Tables in `docs/install.md` and `docs/architecture.md`. Nothing here is an NPU number.
- **`flatpak-spawn` outlives its usefulness**: it stays while its child lives and holds
  the caller's sandbox and pipes open. `launch.ensure` and the tray's `restart` kill it
  (SIGKILL; it forwards the rest) once the child answers. The child is unaffected.
- **Verified 2026-11-14 in a cloud container** (Flatpak 1.14.6; no NPU, GPU or audio):
  the list at the end of `docs/install.md` "Flatpak": build, smoke test, a real CPU
  export and decode across sandboxes, and the tray, overlay and window on headless Sway.
  **Not verified anywhere:** the tray icon, portals, dictation, capture, the NPU inside
  the sandbox, and Plasma. Flatpak 1.15.6+ gives apps a `wp_security_context_v1` Wayland connection;
  Sway hides layer-shell and data-control from those, and what KWin does is unchecked.
  If the overlay or the clipboard fails in the Flatpak, look there first.

## Two-lane captions (#118), added 2026-11-22

`--source both` captions the mic (`you`) and the sink monitor (`them`) at once.
`caption_events` holds one `_Lane` per source (recorder, `SpeechGate`, `Stitcher`,
silence clock) and runs one transcription at a time, the lane with the most unheard
audio first; the server serialises on `transcriber._lock` anyway. `lane` is a field
on `Cycle` and `Silence`, `Flushed` carries each lane's held-back words, and every
writer and renderer labels a paragraph when the speaker changes. `--record` writes
`audio-<lane>.wav`. The tray and settings window have a Both source. Details in
`docs/terminal.md`. Checked 2026-11-22 on linuxlab: LibriSpeech clips through the fake
speakers and mic gave both lanes, both wavs and labelled output; the far end leaked into
the mic lane, which is #216's echo problem. **Not yet verified on the laptop or the NPU.**
#215 only has to start `--source both --transcript`.

## vinoEcho (#216), added 2026-11-22

`echo/` is a uv workspace member imported as `vinoecho`, bundled into the vinowhisper wheel
through setuptools `package-dir` (a PyPI wheel cannot depend on an unpublished package), Apache-2.0
with LocalVQE's notice. `Echo.process(mic, ref) -> (cleaned, gate)`: the 2.7K filter (`daf.py`,
numpy) for what Whisper hears, v1.2 (`v12.py`, OpenVINO IR) for the speech gate only.
`caption_events(..., echo_cancel=)` makes the `you` lane an `EchoRecorder`: the mic `Recorder`
feeds an `EchoWorker` thread, the `them` recorder's tap is its reference, the cleaned audio lands in
the lane's own ring buffer, and the gate signal goes to that lane's `SpeechGate`. `echo_policy.py`
decides auto/on/off from the default sink (Bluetooth, USB, headphone port off; filter-chain sinks
followed), `echo_worker.py` re-decides every 3 s and saves the filter per (sink, port, source),
`echo_text.py` drops `you` lines that repeat `them`, `echo_meter.py` raises the headphones hint (the overlay ignores it since 2026-11-22).
The tray passes `echo_cancel` from `gui.json` as `--echo-cancel`; `vinowhisper-caption --echo-status` prints what Auto would do (the settings window
stopped showing it 2026-11-22). Details, the benchmark and the open items: `docs/echo.md`.

- **The v1.2 IR is on the Hub** (`arankays/localvqe-v1.2-ov`, pinned in
  `vinowhisper/echo_model.json`; the served files hash to the pins, checked 2026-11-22). Bump the
  revision and the hashes together. Fetched through `source.fetch` into an empty directory on linuxlab, 2026-11-22.
- **Nothing here ran on the NPU or with real speakers.** linuxlab checked the port against
  LocalVQE's `daf_cli` (corr 0.999999999 on speech) and ran the whole path on fake devices. The
  voice recordings in `~/aecbench/clips_real` and `real_raw` are Karan's: never fixtures.
- A `test_echo*` failure on the 2.7K reference means the port changed; regenerate the fixture only
  with `echo/export/make_daf_reference.py` and LocalVQE's own CLI.

## Architecture

**The README is an index and a pitch, not the documentation.** Cut from 365
lines to 121 on 2026-08-31; the long-form sections live in `docs/` and the
README links to them. When something here changes, the prose to update is
almost always a file under `docs/`, not the README.

Rewritten 2026-09-04, at the user's request, to read as a project someone might
choose rather than as a table of contents: a one-line hook, the "why the NPU"
angle stated as a bias, a numbers table, five differentiators, a requirements
table, and an **Honest limits** section. It grew to ~200 lines doing that,
which is deliberate and not the 365-line regression. The index rule still
holds: nothing in it explains anything `docs/` explains, every long-form claim
links out, and **Honest limits** is load-bearing, since every benchmark in it
is n=1 on one laptop and it says so.

Cut again 2026-11-15, 317 lines to 239: the distro table and the release installer and
upgrade paragraphs went to `docs/install.md`, the multilingual notes to `docs/models.md`
("Other languages"), and the differentiators became one bullet each with a link.

**It ships on PyPI now, so "is this file here?" has two answers.** From
2026-08-31, `pip install vinowhisper` works: the nightly pin was the only thing
preventing it (see the OpenVINO gotcha below), and its removal made the whole
dependency set resolve from PyPI. The consequence to keep in mind when writing
any error message: **a wheel install has no `scripts/`, no `docs/` and
no repo at all.** Seven messages named
`./scripts/convert_model.sh` and were wrong for every pip user until
`config.export_command()` was added; `wizard.install_completion()` had already
got this right ("completion script not found (installed from a wheel?)"), which
is the pattern to copy. Anything reached via `_repo_root()` needs the same
treatment. Releases upload through Trusted Publishing from `release.yml`, which
names the `pypi` environment, so renaming that file or that environment breaks
publishing until PyPI's publisher config is changed to match.

**Two device paths, two model exports, and this is the trap.** NPU needs the
`--disable-stateful` export; that same export cannot run on CPU at all
(`beam_idx` port error). So the CPU/GPU fallback needs a *second* export in a
second directory — `config.model_dir(kind)` decides which, and
`transcriber._check_export()` fails with the command to run rather than dying
inside the pipeline constructor. Device selection is `devices.select()`:
NPU > GPU > CPU for "auto", an explicit `--device` is refused rather than
downgraded, and anything below NPU carries warnings that surface in the server
log (`~/.local/state/vinowhisper/server.log`), `/health`, the `Ready` event, the status bar (red border + `⚠`) and
the doctor. Since 2026-09-16 (issue #7) a device that enumerates and then
fails in the pipeline constructor is written to `failed-devices.json` and
skipped by "auto" until the doctor clears it or a load on it succeeds, so a
broken driver costs one failed start rather than a restart loop.
See `docs/hardware.md`.

**The NPU has a userspace half that device enumeration does not test.**
`devices.npu_preflight()` answers the kernel-side question; `npu_userspace()`
answers the other one, and the doctor runs it even when the NPU enumerated
fine. Two silent failures live there: no distro packages
`libopenvino_intel_npu_compiler.so` at all (Fedora's `intel-npu-driver` rpm
ships level-zero and stops), and a `dnf reinstall` of that rpm rewrites
`libze_intel_npu.so.1` back to the packaged backend, which still enumerates
`Intel(R) AI Boost` and then fails inside `compile_model()`. Both are read
straight off the libraries, which embed their own provenance
(`npu-linux-driver-ci-1.35.0.…` and the OpenVINO release the compiler was built
from). The 547KB `_loader` carries the same version as the 127MB compiler, so
that is the one scanned. This machine's hand-installed 1.35.0 libraries are
untracked by rpm, which is exactly why the reinstall case is worth checking
rather than assuming.

**Capture has two backends.** `capture.py` prefers `pw-record` and falls back
to `parec`; `record_argv()` is a pure function of (source, target, backend) so
the flags are testable with no audio server present. Per-application `--target`
is PipeWire-only and says so on PulseAudio rather than capturing the wrong
thing. `pactl` is used where present regardless of backend (pipewire-pulse
provides it), and PipeWire's `default.audio.sink` metadata is the fallback when
it isn't.

**Two processes, not one script.** NPU model load takes 10-30s, so something
has to hold the loaded model across sessions. HTTP for simplicity, over a
Unix socket (`$XDG_RUNTIME_DIR/vinowhisper/server.sock`, 0600 in a 0700 dir)
since 2026-10-02. It was `127.0.0.1:8099` before that, and the old note here
("nothing exposed to another user") was wrong: any local account could connect
to a localhost port, or bind it first while it was free and receive the user's
audio and feed dictation its text. `requests` has no Unix socket support, so
`client.UnixSocketAdapter` routes every `http://` URL in the session to the
socket and mounts nothing for `https://`; the doctor uses the same session.
The server refuses to run without `XDG_RUNTIME_DIR` (no `/tmp` fallback) and
refuses a TCP fd from a pre-move socket unit. The GUI never talks HTTP; it
spawns the Python commands.

**Started on demand with self-idle-exit, not an always-on daemon.** Deliberate,
discussed explicitly with the user, worth preserving the reasoning: nothing runs
until the first client finds no server and starts it (`launch.ensure`; that is
when the NPU load cost happens), and the server exits after `IDLE_TIMEOUT_S` of
no requests. This is serverless scale-to-zero, and the user explicitly wanted it
named as such since they come from a web-arch background. The alternative they
initially proposed (evict to zram) does not apply: zram-backed swap is kernel
memory-pressure driven, not idle-time driven, and ~500MB on a 16GB machine
likely never generates enough pressure to be reclaimed passively.

**The loop is synchronous and self-pacing.** No hop timer, never more than one
request in flight, so the hop is whatever the last cycle took. Combined with
LocalAgreement-2 needing two cycles to agree, captions trail the audio by
roughly 2x cycle time. This is the single most important fact for reasoning
about latency here.

## Stitcher bugs already fixed

The 2026-08-06 to 2026-09-12 stitcher bugs, and what each fix measured, are in
`docs/latency.md`, "Stitcher bugs found and fixed". Their characterization tests
are what keeps them fixed.

## Fast speech, measured 2026-09-21

Reported as the app "struggling with fast speech": lag, wrong words and
missing words. Measured with the 2026-09-12 harness on five minutes of the
LibriVox reading, time-stretched to 1x, 1.25x, 1.5x and 1.75x. Error rate
6.9 / 6.9 / 9.4 / 19.0%. The table and the mechanisms are in
`docs/latency.md`. Two fixes:

1. **A recurring phrase was taken for the anchor.** At 1.75x, 75 of 105
   dropped words had been decoded correctly at least once. `_cut` now refuses
   a match that carries less than `_MIN_ANCHOR_COVERAGE` of the text before
   it. 1.75x went from 19.0% to 16.3%, and the other speeds were unchanged
   word for word.
2. **Repetition loops ran to the 448-token limit**, six times in about 1,100
   cycles, each stalling captions for 5.7-8.1s at *any* speed.
   `config.max_new_tokens` caps a decode at 12 tokens per second of audio
   plus 16. Verified on the NPU through the server's own streaming call: 2.8s.

Researched first, at the user's request, instead of more patches:
whisper_streaming's buffer model (arXiv 2307.14743), prototyped with segment
timestamps. It took 1.75x to 12.8% and cost 1-2 points at 1x and 1.25x, so
it was not adopted. SimulStreaming/AlignAtt needs step-level decoder control
that `WhisperPipeline` does not give. Commits based on confidence are out,
because the static pipeline hard-codes `scores = {1.f}`.

## transformers 5.4.0 breaks the NPU export, bisected 2026-09-04

**Export with `transformers<5.4`.** Found while generating digest pins for
issue #9, which needed a fresh export to pin, which is the only reason anyone
re-exported. `pip install optimum[openvino]` resolves transformers 5.5.4 today,
so a clean install produces a model that loads and then cannot run.

`WhisperPipeline(..., STATIC_PIPELINE=True)` builds, then `generate()` raises
`Port for tensor name cache_position was not found`
(`infer_request.cpp:191`). Bisected in a clean venv per version, with
optimum-intel 2.1.0, optimum 2.3.0, openvino 2026.3.1, openvino-genai 2026.3.1.0
and torch 2.13.0 all held fixed:

| transformers | `generate()` |
|---|---|
| 5.0.0, 5.2.0, 5.3.0 | ok, 0.71-0.96s |
| 5.4.0, 5.5.4 | fails |

Two controls rule out the rest of the stack: optimum-intel 2.1.0 with
transformers 5.0.0 works (so the optimum pair is fine), and the full 2026-08-03
package set re-run under openvino 2026.3.1 works (so the runtime is fine).

**The mechanism is a tensor name, which is why it is so easy to break.**
`cache_position` appears exactly once in each 5.3.0 decoder graph, on the output
port of `__module.model.model.decoder/aten::arange/Range`, and zero times in
the 5.4.0 graphs. It is neither a model input nor a model output in either
export, and the input/output signatures are otherwise identical, so the static
pipeline is resolving an *internal traced tensor* by name and 5.4.0 stopped
emitting that name. Patching `num_hidden_layers` back into 5.4.0's config.json
(the other visible config change) does not help, which is how that hypothesis
was ruled out.

Fixed 2026-09-12, by the user's choice of an export extra over a global pin:
optimum moved out of the runtime dependencies into `vinowhisper[export]`,
which holds `transformers<5.4`. The runtime never imported transformers, so
nothing else is held back, and the default install drops optimum and torch.
Verified with a fresh `uv sync --extra export`: 5.3.0 resolves, the NPU export
completes and decodes at 0.75s per 12s window. The `known_bad` floor in
`export_checks.json` stays, for exports made some other way. The wizard finds
`optimum-cli` beside the interpreter before PATH and offers the extra when it
is missing (`uv sync --extra export` in a checkout, since pip installing from
PyPI would replace the editable install). The stateful export is unaffected:
it builds and decodes under 5.5.4.

**2026-09-18: the `transformers<5.4` pin now carries two open CVEs, and
neither fix is compatible with it.** Found doing routine dependency/CVE
triage, via PyPI's JSON API (which mirrors OSV): transformers 5.3.0, the
version this pin resolves to, is flagged for
[GHSA-fgcw-684q-jj6r](https://github.com/advisories/GHSA-fgcw-684q-jj6r)
(CVE-2026-5241, a `trust_remote_code` bypass letting a malicious LightGlue
model repo run code at load time, fixed in 5.5.0) and
[GHSA-xrqw-3rrv-vx5w](https://github.com/advisories/GHSA-xrqw-3rrv-vx5w)
(CVE-2026-9856, arbitrary file write via `save_pretrained()` path traversal
on a crafted `tokenizer_config.json`, fixed in 5.10.0). Both fixed versions
are past the 5.4 line this project bisected as broken above, so upgrading
past either CVE is, on current evidence, upgrading back into the
`cache_position` export failure. Not fixed here: doing so would trade a
verified-on-hardware regression for an untested one, and there is no NPU in
this environment to re-bisect with.

The exposure this pin actually carries is narrower than "transformers has a
CVE" suggests: nothing at runtime imports transformers (see above), the only
call site is the one-time `optimum-cli export openvino` invocation in
`scripts/convert_model.sh`, and the model id it exports is a hardcoded,
trusted `openai/whisper-small.en` unless a user passes their own `--model`.
Both CVEs need an attacker-controlled Hugging Face repo to be exported, so
the default flow is not exposed; a user exporting an arbitrary third-party
`--model` currently is. Whoever picks this up next should either find a
transformers version in the untested 5.4.x-5.9.x gap that also passes the
`generate()` bisection above, or accept the narrowed risk and say so here
with a date, the way every other tradeoff in this file is recorded.

**2026-09-20: there is no transformers version that closes either CVE, because
optimum-intel caps it below 5.6.** Dependabot opened
[#24](https://github.com/karanshukla/vinoWhisper/pull/24) raising the pin to
`transformers<5.11`. That does not upgrade the export toolchain, it downgrades
it: every released optimum-intel, 2.2.0 included, requires
`transformers<5.6,>=4.51`, so 5.10.1 is unsatisfiable next to optimum-intel
2.1.0 and uv backtracks optimum instead, to optimum 1.17.1 / optimum-intel
1.15.0. Those predate transformers 5.x, so `optimum-cli` dies on import
(`cannot import name 'is_tf_available' from 'transformers.utils'`) before it
parses an argument. Reproduced off the PR's own lock with `uv sync --extra
export --frozen`. PR closed.

So both advisories are stuck, for different reasons: the 5.5.0 fix for
CVE-2026-5241 is inside optimum-intel's range but on the broken side of the
bisection above (5.5.4 verified failing), and the 5.10.0 fix for CVE-2026-9856
is outside every optimum-intel's range. The pin moves when optimum-intel
supports >= 5.6 *and* someone re-runs the `generate()` bisection on an NPU,
not before. The narrowed-exposure argument in the paragraph above still holds.

**2026-11-09: a third advisory, same position.** Dependabot's three open alerts are
these two plus [GHSA-x9r9-c232-4q39](https://github.com/advisories/GHSA-x9r9-c232-4q39)
(`load_custom_generate()` writes a repo's `custom_generate/generate.py` to the module
cache before the trust check; affects <= 5.8.1, no patched version listed). Also past
optimum-intel's cap, and the export never calls `load_custom_generate`. The Canary export
runs its own transformers 5.22.2 (PEP 723) and is not in `uv.lock`.

**2026-12-22: a fourth advisory, and optimum-intel's cap has moved.** Dependabot opened
[#270](https://github.com/karanshukla/vinoWhisper/pull/270) raising transformers to 5.25.0 for
[GHSA-p9cj-vqc4-6qf6](https://github.com/advisories/GHSA-p9cj-vqc4-6qf6) (`transformers serve`
ignores its model pin; nothing here runs `serve`). It fails the way #24 did: `optimum-cli` dies on
`is_tf_available`. optimum-intel 2.3.0 to 2.4.1 now allow `transformers<5.16`, so the 5.5.0 and
5.10.0 fixes are no longer capped out, only on the broken side of the bisection. Next step: export
with optimum-intel 2.4.1 and the newest transformers below 5.16, and run `generate()` on an NPU.
5.25.0 needs a later optimum-intel.

**2026-10-02: the default model's source is pinned and checked.** optimum-cli
has no `--revision` (optimum-intel 2.2.0), so `vinowhisper.source` downloads
`openai/whisper-small.en` at commit `e8727524f962` into a local directory,
checks every file against `model_sources.json` (hard failure, no drift), and
the export runs from there with `HF_HUB_OFFLINE=1`. That keeps both
advisories' attacker-controlled input away from transformers for the default
model; `--model` anything else is still exposed. **Not yet run end to end**:
it needs the 1GB download and an export. transformers 5.3.0 drops
`_name_or_path` from the saved config and `name_or_path` from the tokenizer
config, so exporting from a local path should give the same bytes as
exporting by model id, but that is read from the source, not measured.
Confirm the next export still verifies against the pin.

The `resolve` canary went green on #24, because it only checked that the sync
resolves and that openvino imports; nothing in CI ran `optimum-cli`.
`deps-canary.yml` now runs `uv run optimum-cli env`, which is the cheapest
subcommand that imports the whole command tree. It passes on main and fails on
#24's lock. What caught #24 as it stood was the characterization test in
`tests/test_export.py`, which is what that test is for.

**2026-09-18: openvino/openvino-genai/openvino-tokenizers bumped to 2026.4.0,
at the user's explicit request, not hardware-verified.** `pyproject.toml`'s
floor (`openvino>=2026.3.1`) already allowed it, so `uv lock --upgrade-package
openvino --upgrade-package openvino-genai --upgrade-package
openvino-tokenizers` moved the lock forward without a floor change. Checked
what `deps-canary.yml` checks — `uv sync --extra export` resolves, both
packages import, `openvino.Core().available_devices` runs — and
`uv run poe check` (284 tests) passes, but none of that touches the NPU
static pipeline this project has repeatedly found version-sensitive (see the
2026.2.1-vs-2026.3.1 pattern-matcher gap and the transformers bisection
above). Unlike every other OpenVINO version change recorded in this file,
this one has **not** been run against `WhisperPipeline(...,
STATIC_PIPELINE=True).generate()` on the actual NPU — there wasn't one in
the environment that did this bump. Verify captions still run before
trusting this the way the rest of this file's measured claims are trusted.

**Verified 2026-09-21:** the fast-speech measurements ran on 2026.4.0 on
the NPU, about 2,000 static-pipeline decodes at 0.67s per 12s window, the
same as 2026.3.1. `return_timestamps` and `word_timestamps` also work on it
(see Remaining questions, 1).

**2026-12-06: openvino/openvino-genai/openvino-tokenizers bumped to 2026.5.0,
verified on the NPU**, in step with vinoSpeak and vinoPop. A fresh NPU export
through the locked export extra (transformers 5.3.0, optimum-intel 2.2.0, torch
2.14.1) was re-pinned, which empties `_ACKNOWLEDGED_LOCK_DRIFT`. On the Wildcat
Lake laptop a 9.2s clip decodes in 0.52s with the static pipeline, the same
transcript and time for the new export on 2026.5.0, the old export on 2026.5.0
and the old export on 2026.4.1. Exports made on 2026.4.1 now report `drift`.

**2026-12-19: bumped to 2026.5.1, verified on the NPU**, in step with vinoSpeak
1.3.1 and vinoPop. A fresh NPU export through the same locked export extra
decodes a 10.3s clip in 0.54s with the static pipeline, the same transcript as
the 2026.5.0 export (0.58s). Only the five graph `.xml` files differed; every
weight `.bin` was identical. The last bump to need a re-pin (see "Export
digests dropped").

## NPU driver vs OpenVINO, measured 2026-09-28

**There is no driver/OpenVINO version ceiling on this laptop, and the
failure that looked like one is a missing compiler.** Matrix on the WCL NPU,
empty driver cache per cell (`HOME` pointed at a temp dir; the driver caches
blobs in `$HOME/.cache/ze_intel_npu_cache` and a warm cache hides compiles),
`NPU_COMPILER_TYPE=DRIVER`, firmware `intel-npu-firmware-20260916`:

| Driver | OpenVINO 2025.0 to 2026.4 |
|---|---|
| Fedora rpm 1.32.0 (no compiler) | every one fails, `ZE_RESULT_ERROR_UNSUPPORTED_FEATURE` |
| Intel 1.32.0 + its `libnpu_driver_compiler.so` | every one passes |
| 1.35.0 (hand-installed) + its compiler | every one passes |

whisper-small.en's static pipeline on 2026.4.0 compiled fresh and decoded
correctly on both working drivers (41s / 49s compile). Toy model only for the
older versions. The compiler file name is per driver: 1.32 loads only
`libnpu_driver_compiler.so`; 1.35 loads the OpenVINO compiler loader first.
`devices._compiler_notes` used to accept `libopenvino_intel_npu_compiler.so`
for any driver, so Fedora's 1.32 beside a 1.35 compiler read as ok. It now
reads the names out of the backend binary (`COMPILER_ROUTES`).

**ovfetch** (github.com/karanshukla/ovfetch, built for Gaze's ONNX Runtime
install) carried a ceiling built on that misdiagnosis; fixed there the same
day, kept deliberately pessimistic at the user's request ("newest recorded as
working", never "fails past"). The doctor runs `ovfetch detect` when it is on
PATH and reports platform + range, never as FAIL. vinoWhisper does not use
ONNX Runtime; `docs/architecture.md` says why.

ovfetch 0.6.0 (2026-10-24) added `ovfetch npu install`: the compiler (or a
whole driver) from Intel's release into `~/.local/lib/ovfetch-npu`, no root.
That replaced the `dpkg-deb -x` steps as the doctor's first remedy
(`distro.NPU_COMPILER_COMMANDS`). The prefix is off the linker path, so
`ovfetch.preload()` dlopens each line of its `ovfetch-preload.txt` with
`RTLD_GLOBAL` before any `openvino.Core()` (transcriber.load, devices.available);
`devices.library_dirs()` searches the prefix first; `ovfetch_release.json` pins
0.6.0. Only the list's order is safe: the driver before the Level Zero loader
crashed (ovfetch's README, measured 2026-10-24). Nothing here is testable
without the laptop; the tests fake `ctypes.CDLL`.

## Multilingual (fr, de, es), added 2026-10-06

`--language en|fr|de|es|auto` and `--task transcribe|translate` on the server
(and `vinowhisper-setup`). They default to `~/.config/vinowhisper/language.json`,
which the settings window's Speech page and setup write; on `reload` the tray runs
`vinowhisper-server --stop` and the next client restarts it. Flags override the
file. The switch has unit tests only: it has never run in a live
session (no NPU, and the tray needs a real Plasma/KDE one). `en` keeps
whisper-small.en; anything else loads `openai/whisper-small` from its own
`whisper-small-ov[-stateful]` directories. Translate is Whisper's, into English
only. `WhisperTranscriber.generate_options()` is the one place the tokens are
built, and the English-only model gets none (it refuses them).

Checked on the CPU device with `OpenVINO/whisper-small-int8-ov` and espeak-ng
speech: all three transcribe, a forced language and auto both work, translate
works. **Not done, needs the real laptop:** the NPU export of the multilingual
model (`./scripts/convert_model.sh --model openai/whisper-small`), its latency,
an `export_checks.json` entry (it reports `unchecked` until then), and anything
with real speech. The source revision and sha256s *are* pinned. Forcing a language
on the wrong audio makes Whisper answer in that language, not fail. The token
cap has a x1.25 multilingual margin that is a guess (synthetic speech peaked at
4.9 tok/s); measure it on real speech.

**Detected language (#189, 2026-11-13).** In auto mode `result.language` comes back
filled on the NPU static pipeline (bare code, with a streamer, under translate too;
measured on 2026.4.1 with espeak-ng fr/de/es/en, and the multilingual NPU export is on
this laptop now). It travels after the text and a `\0`, only to clients sending
`X-Vinowhisper-Language: 1` (captions and file imports); `Cycle.language` changes only
when two windows agree, and bundles gain `session.heard_language`. Not yet seen on
screen with real speech.

## Export digests dropped, 2026-12-19

`model_digests.json` pinned a SHA-256 per exported file, and
`scripts/update_digests.py` re-pinned them. Both are gone. Every OpenVINO bump
needed a re-export and re-pin on NPU hardware, or every fresh install reported
`drift` and a CI test failed. The pins only ever caught a toolchain change:
`drift` trusted version strings stored in the files it checked, and the
2026-09-12 re-export showed same-toolchain bytes do not reproduce either, so a
`mismatch` could be a false alarm. The model download is still pinned by
revision and per-file SHA-256 (`model_sources.json`); that check is the one
that guards against tampering.

What `integrity.py` checks now, from `export_checks.json`: every expected file
is present (`incomplete` otherwise, which catches an interrupted export), and
the toolchain read from `rt_info` is not `known_bad`. Both block setup. A
model or variant with no entry, or an export with no readable `rt_info`, is
`unchecked` and continues. `test_the_locked_export_toolchain_is_not_known_bad`
replaces the lock drift test: it fails if `uv.lock` moves the export extra onto
a known-bad toolchain.

## The overlay moved to vino-ui, 2026-12-22

- cosmic-text is gone (issue #260). vino-ui's `overlay` feature lays the captions and the pill out with egui and
  fills the triangles on the CPU, straight into the shared-memory buffer. `paint.rs` only maps captions onto it.
- eframe was not an option: winit has no layer-shell surface and needs libwayland, and the tray is a static musl
  binary. egui itself is pure Rust.
- egui's `system_fonts` feature loads fontconfig (C), so vino-ui looks for a missing character's font with
  `fontdb`, on first need. cosmic-text read every system font at startup.
- Measured 2026-12-22 on the linuxlab VM, musl release builds, captions showing: resident memory 14 MB (1.11.2:
  32 MB), binary 10.8 MB (1.11.2: 8.3 MB; egui and the bundled fonts are the difference).
- The theme comes from the Settings portal on a connection of its own, because the portal refuses to register an app
  id on a connection that has already made another call. A portal with no `color-scheme` yet answers NotFound and
  still signals later changes, so that error must not end the watch.
- egui does not reorder right-to-left text. cosmic-text did. Since 2026-12-23 `tray/src/bidi.rs` puts each row in
  visual order first. Rows still start at the left edge, since vino-ui's lanes have no right alignment.

## Wasted work in the caption loop, 2026-12-23

All measured on a 4-core cloud VM, CPU only, with `OpenVINO/whisper-small.en-int8-ov` where a real model is named. None
of it has run on an NPU.

- **Pauses.** The speech gate only skipped a window once the speech had left it, so each pause cost up to 12s of
  decodes of the same audio. The loop now stops after two decodes in a row with nothing pending. Real Whisper behind the
  real loop, with a virtual clock charging 0.7s per decode: 81s of LibriSpeech with 12s pauses went from 114 decodes
  to 50, and WER from 8.4% to 6.0% (83 reference words; the difference is two invented "you"s).
- A skipped cycle reports `Silence` with `elapsed_s` 0. Counting it as silence would have moved paragraph breaks,
  auto-hide and the "no speech" notice earlier.
- **OpenBLAS.** Its threads spin between calls. With `OPENBLAS_NUM_THREADS=1`, CPU time went from 227 to 16ms for
  Canary's features and from 246 to 23ms for Whisper's log-mel. Swapping `@` for `einsum` was tried for the same
  problem and was slower (7.84ms against 0.30ms).
- **`pactl`.** 10 minutes with nothing playing started 1,108 processes, and 2,216 with `--source both`, because every
  silent cycle after 45s asked whether the sink was muted. It asks every 10s now, and never for a microphone.
- **Hang-ups.** The streamer always returned False, so a client that left kept the model busy to the end. Real Whisper
  on the CPU now frees the lock 0.12s after the first piece, against about 2.4s. Not known: whether the NPU static
  pipeline honours the streamer's return value. The server only notices a hang-up when a write fails.
- `collapse_repeats` is one regex, 2.13 to 0.41ms, with no difference from the old loop on 60,000 random strings.
- Rewriting the echo canceller's adaptive filter gained nothing and was dropped.

## Looping caption decodes are cut off, 2026-12-29

Measured on the Wildcat Lake NPU, whisper-small, translate, auto language, OpenVINO 2026.5.1, 12s windows of espeak-ng.

- A decode costs about 13ms per token: 0.66s at 38 tokens, 1.14s at 75 (300 wpm). The cap for a 12s multilingual window
  is 196 tokens, so a loop could cost several ordinary cycles before the stitcher collapsed it.
- **The NPU static pipeline honours the streamer's return value**, which the 2026-12-23 entry left open. The same decode
  took 0.96s in full, 0.47s stopped at 120 characters and 0.29s at 40.
- Fast nonsense syllables made it loop for real: 2.16 to 1.32s, 1.76 to 0.32s and 2.47 to 1.31s with the cut-off.
  Speech that didn't loop decoded to the same text in the same time.
- Only captions ask for it (`X-Vinowhisper-Stop-Loops`). Dictation and file imports decode each piece once, so words
  after a loop would be lost.
- Not known: whether loops caused the 2.2s lag that prompted this. That session's decodes were not recorded.

## Cohere Transcribe 2 Nano as a third model, 2026-12-29

Wildcat Lake NPU, OpenVINO 2026.5.1, 12 s windows, INT8 export unless said.

| Window | Cohere INT8 | Cohere fp16 | Canary | Whisper small.en |
|---|---|---|---|---|
| Human, 60 s in | 0.27 s | 0.35 s | 0.61 s | 0.68 s |
| Human, 150 s in | 0.26 s | 0.32 s | 0.63 s | 1.46 s |
| Fast synthetic speech | 0.38 s | 0.42 s | 0.89 s | 1.60 s |

- **Stitched WER is a tie with Whisper.** 276 s of *Pride and Prejudice*, 850 words:
  Whisper 4.8%, Cohere 5.2%, Canary 5.8%. Mean decode 0.66, 0.29 and 0.83 s. One reader,
  and the Whisper and Canary decodes are from 2026-11-06, replayed.
- **It ends windows in a full stop.** At a 0.5 s hop two decodes agree on the last word and
  its stop, and it printed 21 false sentence endings where Whisper printed 5. Holding a
  sentence-ending last word until the third decode: 7, with the same words and the same
  longest gap (2.0 s). Four decodes gave 5 but missed more real endings. It is on for Cohere
  only (`config.stops_early`); Whisper went from 5 to 3, not worth a cycle of delay.
- **Clean mode does half of cleanup's job.** Ten sentences spoken by vinoSpeak: "um", "uh",
  "you know" and "I, I want to, to go" were cleaned up, and "I know you know that" was kept.
  "Three, no wait, four" and "scratch that" came through untouched, as did "that that". So
  the Cleanup switch turns it on, and SmolLM3 still handles spoken edits when downloaded.
- **GPU at the default precision fails** on the encoder's last `Concat`
  (`_long` is different from `_ulong` in oneDNN's `reusable_simple_concat`). f32 works. INT8
  runs on the CPU, where Canary's doesn't, so there is one export for every device.
- **The iGPU is slower than the CPU here**, through the real server on 14 s of the same
  reading: median cycle 0.25 s on the NPU, 0.34 s on the CPU, 1.09 s on the Xe3 at f32. Auto
  still tries the GPU before the CPU, as for every model.
- **The 2.1B Transcribe 2 was not tried.** Nano was picked for speed.
- Not measured: a live caption session, real dictation with fillers, and WER in any other
  language. The other 10 languages were each read back from two FLEURS clips by eye.

## Cohere's captions wait 0.3 s between decodes, 2026-12-30

Real decodes on the Wildcat Lake NPU, 120 s of *Pride and Prejudice* (365 words), INT8, 12 s
windows, paced like the caption loop. Measured 2026-12-29. Mean decode was about 0.26 s in
every run, so the 0.5 s minimum hop, not the decode, was setting the pace.

| Minimum hop | Words sooner than at 0.5 s (mean) | NPU busy | Words not matched | False stops | Missed stops |
|---|---|---|---|---|---|
| 0.5 s | | 52% | 21 | 2 | 1 |
| 0.4 s | 0.14 s | 65% | 21 | 3 | 1 |
| **0.3 s** | 0.27 s | 86% | 21 | 4 | 0 |
| None | 0.32 s | 95% | 22 | 11 | 0 |

- **0.3 s, for Cohere only** (`PrebuiltModel.min_hop_s`). Whisper and Canary average
  0.66 and 0.83 s a decode, so a shorter minimum would rarely apply.
- Having no minimum gains 0.05 s more and takes false stops from 4 to 11, probably because the
  three decodes that must agree on a stop (`_STOP_DECODES`) then cover less new audio.
- Holding stops for four decodes at 0.3 s: 3 false and 3 missed. Not worth it.
- Checked on 2026-12-30 through the real caption loop and server, with 40 s of the same WAV in
  place of PipeWire: median hop 0.30 s, mean decode 0.26 s, NPU busy 83%.
- The cost is power, and less idle NPU for dictation or a summary while captions run.
- Not measured: battery drain, dictation during captions, or 0.3 s on the CPU or GPU. The CPU's
  median cycle is 0.34 s, so captions there will decode mostly back to back. One reader, one run each,
  and the 0.5 s run overlapped some light compiling.

## Cohere is the default for new installs, 2026-12-30

- **Why:** mean decode 0.29 s against Whisper's 0.66 s on the NPU, a tie on stitched WER (5.2% and 4.8%, one
  reader), 11 languages, and a 452 MB download with no torch or optimum export. Karan prefers it in daily use.
- **Without an NPU it is not a regression worth a second default.** A cycle is 0.34 s on the CPU. On the Xe3 iGPU
  it is 1.09 s, against 0.95 s for Whisper (measured separately, so read them as close, not ranked).
- **A Whisper export on disk outranks the default when no model is saved** (`config.default_model`,
  `SpeechModel::unsaved`). Setup and the tray write `language.json` only for an explicit choice, so older
  installs often have no file, and one from before Canary has no model in it.
- **What new installs lose:** translation into English, and vocabulary prompting during dictation (the list still
  corrects spelling). `vinowhisper-setup --task translate` alone is now an error that names the models that can.
- The doctor failed any machine with no Whisper export, whatever model it ran. It now does so only for Whisper.

## Known gotchas

- **NPU static-pipeline requirement, three real bugs found getting there.**
  Full root-cause writeups in the design doc. Summary:
  1. **Python 3.14 is unusable for model export.** It made `functools.partial`
     a descriptor, breaking `optimum`'s
     `NORMALIZED_CONFIG_CLASS = SomeConfig.with_args(...)` class-attribute
     idiom (`self` gets auto-bound as an extra positional arg).
     Version-independent root cause, not a package-pairing issue.
     `pyproject.toml` caps `requires-python` at `<3.14`.
  2. **NPU needs `--disable-stateful` on export** for the separate
     `decoder_with_past` KV-cache submodel the static pipeline requires.
     Matches [openvinotoolkit/openvino.genai#1728](https://github.com/openvinotoolkit/openvino.genai/issues/1728).
  3. **Stable `openvino_genai` 2026.2.1 could not parse the resulting graph,
     and 2026.3.1 can. Resolved 2026-08-31, the nightly pin is gone.** 2026.2.1's
     NPU pattern-matcher did not recognize the export's SDPA attention-mask node
     shape, which is why 2026-08-03 through 2026-08-31 pinned nightly wheels.
     Re-measured on hardware against the same export: stable 2026.3.1 builds the
     static pipeline in 2.0s and decodes, as do nightly 2026.4.0.dev20260805
     (the version that had been pinned) and 2026.5.0.dev20260831. The floor is
     now `openvino>=2026.3.1` from PyPI, and `[tool.uv.index]`,
     `[tool.uv.sources]` and `prerelease = "allow"` are all deleted.
  4. **`STATIC_PIPELINE=True` is what selects the NPU code path, and omitting
     it fails misleadingly.** Without it the NPU goes down the generic stateful
     path and raises `Stateful models without 'beam_idx' input are not
     supported in StatefulToStateless transformation`, which reads as a broken
     export and is not one. Cost an hour on 2026-08-31 while version-testing:
     three OpenVINO releases all "failed" identically until the control run
     showed the probe, not the wheels, was wrong.
- **Two generation-config levers look like they would help and do not.** Both
  confirmed dead 2026-08-03. `no_repeat_ngram_size` is a no-op for Whisper:
  `pipeline_static.cpp`, `whisper.cpp`, and `logit_processor.cpp(.hpp)` have
  zero references to "ngram" or "repeat", so the field exists on
  `WhisperGenerationConfig` but Whisper's decode loop never reads it.
  `initial_prompt` is hard-blocked on NPU with an explicit `RuntimeError` at
  `pipeline_static.cpp:1147`. Runaway repeats are cleaned up client-side in
  `stitch.collapse_repeats`, at character level rather than by word, because
  the degenerate case has no whitespace to split on ("youyouyouyou...").
- **The character-level collapse was never blind to whitespace, it is blind to
  normalization. Measured 2026-09-04.** The obvious reading of the above — that
  a space-separated repeat needs a word-level pass — is wrong: `"you "` is a
  repeating *character* unit exactly as `"you"` is, so `collapse_repeats`
  already folds `"you you you you"` and `"do things do things do things do
  things"`. What it cannot see is a loop whose reps differ in punctuation or
  capitalization (`"do things. do things, Do things"`), which is not an exotic
  input here — drifting punctuation on re-decoded audio is the documented
  cause of both the 2026-08-07 and 2026-09-01 anchor bugs. `collapse_word_repeats`
  closes that by comparing through `_norm`, the same normalization the anchor
  uses. It collapses *adjacent* runs only: a word recurring three times
  anywhere in a cycle is ordinary speech, and with an append-only transcript a
  false positive deletes a real word with no way to restore it. Both passes run
  on the raw cycle in `push`, not on the words about to be committed — cleaning
  only the commit would leave `_confirmed` holding a collapsed run while the
  next cycle's `curr` still holds the full one, which is the anchor mismatch
  that causes reprints in the first place.
- **The export is bit-reproducible on a fixed toolchain, and not across one.
  Measured 2026-09-04.** Two independent `optimum-cli export openvino` runs of
  whisper-small.en on the same machine and toolchain produced all 16 files
  byte-identical, which is the fact the digest-pinning design (dropped
  2026-12-19, see "Export digests dropped") rested on. Across
  toolchains, the 2026.3.1/2.1.0/5.5.4 export differed from the
  2026.2.1/2.0.0/5.0.0 one in 9 of 16 files, including both decoder `.bin`
  weights. `openvino_encoder_model.bin` was identical across both, as were the
  tokenizer `.bin` files and three of the JSON configs. So a pin outlived about
  one toolchain.

  **Not reproduced 2026-09-12, weeks later.** Re-exporting with every package
  the pin records (OpenVINO 2026.2.1, optimum-intel 2.0.0, optimum 2.2.0,
  transformers 5.0.0, torch 2.13.0, tokenizers 0.22.2) gave 6 decoder files
  that differ from the pin, which `integrity.py` then called a mismatch on the
  same toolchain. Unchecked suspects: packages the pin does not record (nncf,
  numpy) and the model revision on Hugging Face. Read "bit-reproducible" as
  "within a session's environment".
- **Model size is settled: whisper-small.en.** base.en (2.6x faster) and
  tiny.en (3.8x faster) both introduce real transcription errors. INT8 on
  small.en is free accuracy-wise but only buys ~10%, since the bottleneck is
  fixed compute over the 30s window, not weight memory bandwidth.
- **Capturing system audio needs `stream.capture.sink = true`.** Plain
  `pw-record` auto-connects to the default source (the mic), and
  `--target <sink>.monitor` alone is silently overridden back to the mic by
  WirePlumber's default policy for Capture-role streams.
- **The sink monitor is pre-volume AND pre-mute. Measured 2026-08-07, and this
  repo previously claimed the opposite in seven places, including two messages
  printed to the user.** Three `vinowhisper-doctor` runs, each comparing the
  default sink's monitor against a playing Chrome stream as a control: 100%
  volume, 0.01419 vs 0.02040 (0.70); 20% volume, 0.05739 vs 0.06610 (0.87);
  **muted, 0.08578 vs 0.08781 (0.98)**. The ratio is the measurement, since
  the content differed between runs, and it moves with neither the slider nor
  the mute button. `monitor.channel-volumes` is unset and PipeWire defaults it
  to `false`, so the prop and the levels agree on the volume half.

  This invalidates the "most-reported problem" and every mitigation built on
  it. What is actually capable of silencing the capture: muting the *app*
  (the app then writes silence into its own stream and no tap exists upstream
  of that, so `--target` cannot help either), targeting
  `effect_output.bass_eq`, or nothing playing.

  Method note worth keeping: the first muted run looked like proof that mute
  kills the monitor, reading 0.00000 everywhere. Nothing was playing. Without
  an audible app stream as a control, a muted run measures nothing at all.
- **`effect_output.bass_eq` is the trap in `--list-targets`.** It is the
  obvious-looking pick and the worst one: it sits on the output side of the EQ
  chain, downstream of the volume control, and measured 0.00034 at 20% volume
  against the sink monitor's 0.05739. It is the one node here that really is
  post-volume. Aim `--target` at an actual application.
- **Known upstream NPU rough edges** (as of 2026-07-30, not re-verified
  against 2026.3.1 stable): open `openvino.genai` issues report a
  Whisper-turbo model hanging on NPU and unclean pipeline shutdown on NPU.
  Neither hit yet, but live captioning holds the pipeline resident and calls
  it continuously, which is a meaningfully different usage pattern from
  one-shot benchmarking.
- **Early-silicon NPU driver risk.** This laptop (Wildcat Lake, stepping A0)
  has a history of NPU driver/tooling rough edges. See the AuthFace NPU work
  in `wildcat-lake-linux` (`face-unlock-authface/npu-openvino-backend.md`) for
  what that looked like there: hand-patched driver, missing compiler libs in
  Fedora's package.
- **A leftover socket unit's fd goes to `make_server(..., fd=fd)`**, not
  `run_simple`, which has no `fd` argument (werkzeug 3.1.8). It takes an
  AF_UNIX fd too (`unix://` host plus `fd=`), checked 2026-10-02 under
  `systemd-socket-activate`.

## Remaining questions

Ordered by what would most change the design.

1. **Answered 2026-09-12: 0.70s mean, 0.85s p90 at 12s on real speech**, and
   0.53s at 8s, 0.87s at 16s, with accuracy flat from 12s up and ~10% worse
   at 8s (table in `docs/latency.md`). The lag floor is therefore ~1.5s and
   the window is not the lever any more. The
   next one was trimming confirmed audio out of the buffer. **Checked
   2026-09-21: the NPU static pipeline supports both `return_timestamps`
   and `word_timestamps` on the existing export.** Word timestamps are
   accurate (20ms p90 across windows) but decode 2.8x slower, since the
   flag goes to the constructor and compiles a 447-input decoder, and the
   first load took 101s. Segment timestamps cost 0.1-0.5s a decode and
   turn off token streaming, which nothing on screen depends on. A buffer
   trimmed at timestamped sentence ends was prototyped and not adopted:
   see `docs/latency.md`, "Fast speech".
2. **Does the pipeline stay healthy under sustained continuous use?** Ten
   minutes and 806 back-to-back decodes on 2026-09-12 showed no drift in
   decode time. Longer is untested. A long `--record` session is
   the cheapest way to find out, since it leaves evidence either way.
3. **Does the status bar read well on a real pinned window?** It has been
   verified by rendering to a fixed-width buffer, never on a physical
   terminal. Column budgets at narrow widths are the likely rough edge.
4. **Answered 2026-09-12: both run.** CPU 2.30s mean / 2.68s p90 per 12s
   window on the Core 5 320 (stateful export, 43s to produce, 930MB), so lag
   lands near 4.6s. Xe3 iGPU 0.95s mean / 1.15-1.31s p90, loading in 2.0s warm
   and 8.0s cold. What is left is the intermittent segfault in the GPU plugin's
   `compile_model` (2 of 15 loads): does it recur under the on-demand server,
   and does `failed-devices.json` plus the next client's restart recover it
   cleanly (issue #7)?
5. **Are the non-Fedora package names right?** Eight families in `distro.py`,
   one of them confirmed by use. Each wrong name is a one-line fix and there is
   an issue template pointed at exactly this.
6. **Does the PulseAudio backend capture anything?** `parec` argv is unit-
   tested; it has never run against a PulseAudio server.
7. **Answered 2026-09-12: neither a global pin nor nothing, an export extra.**
   See the transformers section above.
8. **Answered 2026-09-12: no, for the export.** The stateful export builds
   under transformers 5.5.4 and decodes on the CPU. The break is in the NPU
   static pipeline's tensor lookup only.
9. **Does the overlay work anywhere but Plasma?** Sway, Hyprland, niri and
   COSMIC all offer layer-shell; none has been tried. (Releases attach a
   prebuilt static `vinowhisper-tray` from 0.4.0 on, installed and verified by
   `vinowhisper-setup --gui`, so installing it no longer needs cargo.)
10. **Is whisper.cpp over Vulkan fast enough, and does its wording drift break
    the stitcher?** It is the path to AMD and NVIDIA GPUs, and half
    OpenVINO's speed on CPU. Nobody has published small.en timings on an iGPU,
    and the stitcher is tuned against OpenVINO's drift across overlapping
    windows. This laptop can answer both once `spirv-headers-devel` is
    installed for the Vulkan build (glslc already is). Mesa 26.1.8 exposes the
    iGPU as a conformant Vulkan 1.4 device.
11. **When does an AMD NPU become worth supporting?** When FastFlowLM or Ryzen
    AI Software runs Whisper small or small.en on Linux. Until then an opt-in
    backend pointing at FastFlowLM's OpenAI-compatible endpoint is the most it
    is worth, and only if someone with XDNA2 hardware asks.

---

## 2026-12-25: a picked device falls back too

Reverses "an explicit `--device` is refused rather than downgraded" above, to
match the other vino apps. A picked device is tried first, then only the ones
after it (NPU, GPU, CPU), and the warning names the pick, the device in use and
the reason. Invalid names are still an error, and a missing export still stops
with the export command. Unit tests only; nothing was run on an NPU or GPU.
