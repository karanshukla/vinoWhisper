# The terminal captions

`vinowhisper-caption` prints confirmed words straight into terminal scrollback so the transcript survives quitting and works with native search and selection. Only the bottom status bar redraws in place (`rich.live.Live`).

- **Paragraph breaks:** Pauses and long runs of sentences start a new paragraph automatically, skipping common abbreviations like `"U.S."` or `"F.B.I."`.
- **Saving transcripts (`--transcript [PATH]`):** Saves confirmed words regardless of renderer (including `--json`). Omitting `PATH` writes to `$XDG_DATA_HOME/vinowhisper/transcripts/` as `YYYY-MM-DD-HHMMSS.txt` and bundles into `.vwsession` on exit ([sessions.md](sessions.md)); passing a file path appends to that file.

  ```
  vinoWhisper transcript, 2026-09-29 14:02, system audio, NPU

  [00:00] First paragraph of confirmed words ...

  [01:12] Next paragraph after a real pause ...
  ```

  Files are created on the first confirmed word with mode `0600` (`0700` dirs) and never auto-deleted. `Ctrl+C` (`SIGINT`) flushes pending words; `SIGTERM` or `SIGKILL` drops unconfirmed words. Dictation is never written to transcript files.
- **Scrollback width:** Already-printed lines keep the terminal width at the time they were printed when resizing.
- **Plain output:** `--plain`, `--debug`, and piped stdout emit plain lines without the status bar.

## Calls: `--source both`

`--source both` captions your microphone (`you`) and system audio (`them`) in two lanes, each with its own capture stream, speech gate, and stitcher. The loop schedules whichever lane has more un-transcribed audio first.

- Terminal and saved transcripts start a labeled paragraph on speaker changes (`[01:12] you: ...`). The overlay stacks `them` above `you` with pending words hidden so alternating lanes do not flicker.
- `--record DIR` writes `audio-you.wav` and `audio-them.wav` with one `events.jsonl`. `vinowhisper-replay --restitch` processes both lanes; `--sweep` requires `--lane you|them`.
- When using speakers without headphones, enable echo cancellation ([echo.md](echo.md)).

