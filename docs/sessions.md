# Saved sessions and summaries

Recording is opt-in: caption sessions run with **Save transcripts** enabled (or `vinowhisper-caption --transcript` pointing to a directory) are bundled into `.vwsession` archives and summarised locally.

## Session lifecycle

1. **Live capture:** Words write to `~/.local/share/vinowhisper/transcripts/YYYY-MM-DD-HHMMSS.txt` ([terminal.md](terminal.md)) while holding an `flock` lock.
2. **Bundling:** On exit, `vinowhisper-caption` packages the `.txt` into `YYYY-MM-DD-HHMMSS.vwsession` and removes the raw `.txt`. (Explicit file targets like `--transcript notes.txt` append directly and are not bundled.)
3. **Background summarisation:** `POST /summaries` queues sessions newest-first. Summaries start after `summary.QUIET_S` without caption/dictation requests, yield on the next token (`llm.Preempted`) if live requests arrive, and keep the server alive until the queue empties.
4. **Completion:** The summary writes atomically, the model unloads once the queue clears, and the tray posts a notification with an **Open** action.

Crash leftovers are bundled on the next server start; transcripts predating the first summariser run stay untouched in `~/.local/state/vinowhisper/sessions.json` until backfilled in the sessions window. Toggle automatic summaries under Settings → Sessions (`~/.config/vinowhisper/summaries.json`).

## Transcribing audio and video files (`vinowhisper-transcribe`)

Convert recordings into `.vwsession` bundles without playing them back:

```bash
vinowhisper-transcribe FILE [--model …] [--language …] [--task …] [-o DIR] [--json]
```

You can also click **Import audio or video…** in the sessions window.

- **Audio decoding:** Streams via `ffmpeg`, falling back to `gst-launch-1.0`, or stdlib `wave` for 16 kHz mono WAV.
- **Chunking and Silero VAD:** Splits at quiet pauses without overlap (`FILE_PIECE_MIN_S` to `MAX_WINDOW_S`), using Silero VAD (`vad.py`, pinned in `vad_model.json`) on CPU to split around non-speech noise and pause gaps. Falls back to RMS silence gating with a warning if VAD fails.
- **Server checks and priority:** `--model`, `--language`, and `--task` verify the running server instead of switching models silently. Pieces send `X-Vinowhisper-Priority: background`, yield to live captions/dictation, and shrink to shorter pieces while `/health` reports `live_active`.
- **Resilience:** Hashes the file up front, retries pieces if the server restarts, and saves nothing on cancel or silent input. `-o DIR` writes outside the managed transcripts folder.

## Bundle format (`.vwsession`)

A standard zip container modeled on `.odt`/`.epub` with deterministic `1980-01-01` entry timestamps and mode `0600`:

```
mimetype           application/vnd.vinowhisper.session+zip   (first entry, uncompressed, no extra field)
transcript.txt     exact captured transcript including header line
summary.md         present once summarised
attestation.json   provenance metadata and file hashes
```

`vinoSearch` relies on the uncompressed first `mimetype` entry, `format == "vinowhisper-session/1"`, RFC 3339 `session.started` with timezone offset, integer `session.duration_s`, `files["summary.md"].made_by == "ai-generated-summary"`, and `^\[(\d{2,}):(\d{2})\] ` paragraph timestamps (`tests/test_bundle.py`).

### Attestation

```json
{
  "format": "vinowhisper-session/1",
  "generator": {"name": "vinoWhisper", "version": "1.1.0"},
  "session": {"started": "2026-10-27T14:05:12-04:00", "duration_s": 2530,
              "source": "system audio", "language": "en", "task": "transcribe"},
  "files": {
    "transcript.txt": {"made_by": "speech-to-text", "model": "openai/whisper-small.en",
      "revision": "<40-char commit>", "device": "NPU", "sha256": "…"},
    "summary.md": {"made_by": "ai-generated-summary", "model": "HuggingFaceTB/SmolLM3-3B",
      "export": "arankays/SmolLM3-3B-int4-cw-ov@<40-char commit>", "device": "NPU",
      "generated": "2026-10-27T14:48:03-04:00", "sha256": "…"}
  }
}
```

Attestation records unsigned provenance and SHA-256 digests verifiable with `vinowhisper-session verify`. Optional `session` fields:

- **`file` (imported files):** `{name, sha256, bytes}` with `source` set to the filename.
- **`heard_language`:** Majority detected language in Whisper `--language auto` mode.
- **`playing` (live system audio):** Active MPRIS players (via `busctl`) and PipeWire streams (`app`, `title`, `artist` only — no URLs, art, or IDs). `_Playing: …_` is inserted into summaries by code so the LLM never sees titles.

## How summaries are generated

`vinowhisper/summary.py` runs SmolLM3-3B inside the server ([tray.md](tray.md)):

- Splits transcripts on `[MM:SS]` boundaries into chunks, generates bullet points per chunk (`-`), selects points across all chunks, and runs short passes for the `#` title and overview.
- Drops bullets introducing proper names or numbers absent from their source chunk (unless all bullets in the chunk would be dropped).
- Wraps transcript input in `<transcript>` / `<notes>` tags treated strictly as data, derives timestamps from paragraph word overlap, and appends a machine-written footer.
- Retries transient failures up to `MAX_FAILURES`; a missing model pauses the queue.

## Sessions window and `vinowhisper-session` CLI

Open with `vinowhisper-gui --sessions`, from Settings → Sessions, or enable **Show saved sessions in the app menu**.

Sessions are grouped by day. Click a row to open its summary, or its transcript if it has none. In a narrow window the row's buttons are in its **More** menu.

```bash
vinowhisper-session list [--json]
vinowhisper-session show BUNDLE [--part transcript|summary|attestation]
vinowhisper-session export BUNDLE [--part both|summary|transcript] [--format md|txt|odt]
                              [-o PATH] [--force | --reuse] [--json] [--print-path]
vinowhisper-session summarise|delete-summary|delete|verify BUNDLE...
vinowhisper-session backfill
```

Open a specific bundle or timestamp externally:

```bash
vinowhisper-gui --open <bundle>[#transcript[@MM:SS]|#summary]
vinowhisper-gui <bundle>.vwsession
```

### Exporting sessions

| `--format` | Output |
|---|---|
| `md` (default) | YAML frontmatter (`date`, `duration`, `source`, `language`, `model`, `summary_model`, `vinowhisper_session`, `tags`), `# title`, `## Summary`, `## Transcript` |
| `txt` | Plain text header block, `SUMMARY`, `TRANSCRIPT` |
| `odt` | OpenDocument Text (`.odt`) with headings, bullets, and custom `meta.xml` properties |

- If `--format` is omitted, it is inferred from `-o`'s extension (default `md`). Without `-o`, files write to `$XDG_DOCUMENTS_DIR/vinoWhisper/` (falling back to `~/Documents`) without overwriting unless `--force` is passed.
- `--reuse` keeps an existing export belonging to the same session (matched via `vinowhisper_session` metadata).
- SRT/VTT and DOCX are not supported.

### Open in… and Read aloud

- **Open in…** exports with `--reuse` to `$XDG_DOCUMENTS_DIR/vinoWhisper/` (`odt` for word processor, `md` for text editor) and launches via the `OpenURI` portal (or `xdg-open`).
- **Read aloud** appears when `vinospeak` is on `PATH`, invoking `vinospeak --file BUNDLE --part summary|transcript`.

## File type association

On first start, the tray registers `~/.local/share/mime/packages/io.github.karanshukla.vinowhisper-session.xml` for `*.vwsession` and adds `%f` handling to the settings `.desktop` entry, which is hidden from the app menu (`--export-desktop` emits the same XML for packagers).

