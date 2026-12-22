# Overlay, tray and dictation (`tray/`)

`docs/tray.md` describes what it does and where it works. What was measured, and what was tried and dropped, is in
`docs/notes/engineering-log.md`.

- **It is another consumer of the caption events**, in its own process: it spawns `vinowhisper-caption --json` and
  `vinowhisper-dictate --json` and draws what comes back. Don't reimplement capture or stitching here.
- **Pure-Rust crates only.** The release build is a static musl binary that links nothing but libc, so no crate that
  needs libwayland, xkbcommon or fontconfig. That is also why the egui window is a separate glibc binary in `gui/`.
- No `//!` or item docs in `src/`. Cite a test as ``(pinned by `tests::name`)``.
- Tests have no compositor, tray or portal. They draw into memory and bind scratch sockets.

## Processes

- Start child sessions only from the main thread. `PR_SET_PDEATHSIG` fires when the _spawning thread_ exits, not the
  process.
- Hiding the overlay stops the caption process with SIGINT, so held words are flushed and the server can idle out.
- `flatpak-spawn` stays alive with its child and holds the caller's pipes, so `restart` kills it once the child answers.
- In the Flatpak a peer in another sandbox has pid 0 and `socket_peercred` errors, so `ipc::same_user` skips the check there.

## Overlay and icon

- Its look lives in vino-ui's `overlay` module; `paint.rs` only maps captions onto it. Change colours, sizes or fonts there.
- Don't turn on egui's `system_fonts`: it loads fontconfig, a C library. vino-ui's `overlay` finds fonts with `fontdb`.
- It is a `wlr-layer-shell` surface with an empty input region. GNOME has no layer-shell, so exit with a message there;
  don't fake it with a normal window.
- Icons are drawn as data in `icon.rs`. Regenerate the assets with `VINOWHISPER_BLESS_ICONS=1 cargo test`; a test fails
  when they are stale.

## Shortcut

- `APP_ID` never changes: portal bindings and the Flatpak id hang on it. Both portals also refuse an app with no
  `.desktop` file, which `install::ensure_launcher` writes on first run.
- A trigger in `gui.json` is a hint for the first bind only. The portal keeps the existing binding.

## Dictation

- **Typing goes through the RemoteDesktop portal only**, one keysym per character, native and Flatpak alike. Karan chose
  one input method over several, so don't bring back uinput, virtual-keyboard or a clipboard paste. Compositors without
  the portal don't type, and that cost is accepted.
- **Keep one portal session open** and close it after `typing_idle_minutes`. KDE posts a notification per session start.
  Replace a failed session once, and never after a key went out, or text is typed twice.
- Type line breaks and tabs as spaces. A typed Return runs the line in a terminal.
- The clipboard is the same session's Clipboard interface. Don't clear it after a read: KDE reads every offer the moment
  it is set, so that empties it before the user pastes.
- Hands-free is known only at the key's release, so the tray sends `hands-free` then, not as an argument to `start`.
- A press during Transcribing is ignored on purpose. `VINOWHISPER_TRAY_TRACE=1` logs keys and states, never text.
