# CLAUDE.md

Live captions and dictation on an Intel NPU, for Linux desktops. A Python package (`vinowhisper/`)
captures audio and runs Whisper through OpenVINO in an on-demand server; Rust binaries draw the overlay
and tray (`tray/`) and the settings and sessions windows (`gui/`). `settings/` is the crate both read
`gui.json` and `language.json` through, and `echo/` is a uv workspace member bundled into the wheel.

`tray/CLAUDE.md` has the rules for the overlay, the shortcut and dictation typing.

## Where to read more

| Before you change                              | Read                                                                          |
| ---------------------------------------------- | ----------------------------------------------------------------------------- |
| the caption loop, the stitcher or window sizes | `docs/latency.md`                                                             |
| capture, silence, mute or the speech gate      | `docs/audio.md`                                                               |
| device selection, drivers or exports           | `docs/hardware.md`, `docs/models.md`                                          |
| the server or the Flatpak                      | `docs/architecture.md`, `docs/development.md`                                 |
| sessions, summaries or file import             | `docs/sessions.md`                                                            |
| anything that looks wrong but deliberate       | `docs/notes/engineering-log.md`: what was measured, tried and rejected, dated |

The log is long, so search it rather than reading it whole. When you settle something by measuring it or
rule out an approach, add a dated entry there and only the resulting rule here. Keep the investigation
record in the sibling repo, `wildcat-lake-linux/input/f5-voice-typing.md`, in step with real decisions.

## Commands

```bash
uv sync --extra export                        # runtime plus the export toolchain, Python < 3.14
uv run poe check                              # everything CI runs for Python: ruff, format, mypy, pytest
uv run pytest tests/test_stitch.py -k anchor  # one file, one test
uv run poe fix                                # ruff --fix and format

# in tray/, gui/ or settings/; there is no cargo workspace
cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked
```

To run an edited server, `vinowhisper-server --stop`; the next client starts the new code. Redeploying the
tray and window: `docs/development.md`.

## Tests

- **Nothing under `tests/` may import `openvino`.** CI has no NPU, no audio server and no OpenVINO.
  `transcriber.py` and `server.py` import it lazily so tests can load them with a fake pipeline.
- Anything that would shell out is monkeypatched at the `capture` boundary, and `tests/conftest.py` stops
  any test from starting the real server. The one exception is the pair in `tests/test_transcribe.py` that run the real ffmpeg when it
  is installed.
- **A `test_characterization_*` test pins behaviour that looks like a bug and isn't.** When one goes red, the
  question is whether the behaviour was meant to change, not which assertion to update. Its docstring starts
  with `characterization:` and says why the oddity is right and what breaks if it is "corrected". Add one
  whenever a comment would be the only thing defending such a behaviour.
- **Build level fixtures with `tests/pcm.py`, not `np.full`.** On a constant array rms and amplitude are the
  same number, so the assertion proves nothing. `pcm.chunks` reads its size off `Recorder` on purpose.
- Say plainly what ran on hardware and what only has unit tests. A green suite says nothing about the NPU.

## Conventions

- **Comments are a last resort** (`docs/comment-style.md`): extract, name, or pin the rule with a test pair,
  and cite the test as ``(pinned by `test_file.py::test_name`)``. The Doc Links job fails on a citation with no
  such test. No module, class or function docstrings in `vinowhisper/`.
- **A measured claim carries a date**, in docs and in the log.
- **An error names its fix**, and for anything environmental the command for the local distro
  (`distro.remediation`). A wheel install has no `scripts/`, no `docs/` and no repo, so never point a message
  at a path in the checkout; use `config.export_command()`.
- The README is a pitch and an index. Long-form text belongs in `docs/`, and its **Honest limits** section stays.
- Conventional commits. One version for the whole repo, moved by `bump-my-version`: the overlay's download URL
  is the Python package's version.
- Renaming `release.yml` or its `pypi` environment breaks PyPI publishing, because the trusted publisher names both.
- `/tmp` is tmpfs on the development machines, so put model downloads, exports, venvs and build output under
  `~/.cache/claude-scratch/<task>/`. An uncapped LLM export to `/tmp` has run the laptop out of memory.

## Captions

- **The loop emits events, it doesn't print.** `caption.caption_events` yields `events.*`, and every renderer and
  writer consumes them. Add a field to an event instead of a print. `tray/src/protocol.rs` reads the `--json`
  form, and `tests/test_caption.py` names every field it uses.
- **The loop is synchronous and self-pacing**: one request in flight, and the hop is whatever the last cycle took.
  LocalAgreement-2 needs two cycles to agree, so captions trail the audio by about twice the cycle time. Any
  latency work starts from that.
- **The transcript is append-only.** A printed word is never revised, so a false positive in the stitcher deletes
  a real word for good. Punctuation is Whisper's; only paragraphs are inferred, and a break is applied when the
  next word arrives.
- **A pause stops being decoded after two decodes with nothing pending.** Those cycles emit `Silence` with
  `elapsed_s` 0, so paragraph breaks and auto-hide keep their timing.
- The terminal UI is Rich, and it is meant to be turned on and left. Don't grow it into a Textual app.
- `Live.update()` needs `refresh=True`, or a redraw in between paints stale numbers.
- `collapse_repeats` and `collapse_word_repeats` run on the raw cycle in `push`, never only on the words about to
  be committed, or the next cycle's anchor no longer matches.
- `no_repeat_ngram_size` does nothing for Whisper in OpenVINO GenAI. `initial_prompt` and `hotwords` raise on the
  NPU static pipeline, which is why prompting there goes through our own loop (`whisper_step.py`).

## Audio

- **The sink monitor is pre-volume and pre-mute.** System mute doesn't silence captions; muting the app does, and
  no `--target` can get around that. Test mute claims with an app audibly playing, or the run measures nothing.
- System audio needs `stream.capture.sink = true`. With `--target <sink>.monitor` alone, WirePlumber hands back
  the microphone.
- `effect_output.bass_eq` in `--list-targets` is downstream of the volume control. Target an application instead.
- `--target` is PipeWire-only and is refused on PulseAudio, not reinterpreted.
- A `test_echo*` failure on the 2.7K reference means the port changed. Regenerate the fixture only with
  `echo/export/make_daf_reference.py` and LocalVQE's own CLI.

## Server and devices

- **On demand, never a daemon.** The first client starts the server (`launch.ensure`), and it exits after
  `IDLE_TIMEOUT_S`. Hiding the overlay has to stop the caption process, or scale-to-zero is lost.
- It listens only on a Unix socket under `$XDG_RUNTIME_DIR` (0600 in a 0700 directory) and refuses to run without
  that variable. A localhost port would let any local account send audio or take the user's.
- "auto" walks NPU, GPU, CPU. A picked `--device` is tried first, then only the ones after it, and the fallback
  warning names both and the reason. An unknown name is an error. Anything below the NPU carries a warning all
  the way to the status bar.
- **Two exports, not interchangeable.** The NPU needs `--disable-stateful`; CPU and GPU need the stateful one.
  `config.model_dir(kind)` picks the directory.
- **Pass `STATIC_PIPELINE=True` on the NPU.** Without it the error blames `beam_idx`, which reads as a broken export.
- An NPU that enumerates can still fail to compile, because distros don't package Intel's NPU compiler.
  `ZE_RESULT_ERROR_UNSUPPORTED_FEATURE` means that, not a driver and OpenVINO version ceiling.
- `ovfetch.preload()` has to run before any `openvino.Core()`, in the order its list gives.

## Models and pins

- **Move `openvino`, `openvino-genai` and `openvino-tokenizers` together**, in step with vinoSpeak and vinoPop, and
  decode on the NPU before trusting a bump. CI can't see that failure.
- **`transformers<5.4` in the export extra stays.** 5.4 stops emitting the `cache_position` tensor name that the NPU
  static pipeline looks up, so the model loads and then can't run. The open advisories need up to 5.25.0, and
  optimum-intel (2.4.1) caps transformers below 5.16, so a bump can't fix them all: a Dependabot PR that raises the
  pin past the cap makes uv fall back to an optimum that can't start. It lifts when `generate()` passes on an NPU.
- `requires-python` stays below 3.14, which breaks optimum's config classes.
- Downloads are pinned by revision and per-file SHA-256 (`model_sources.json`, `cleanup_model.json`,
  `canary_model.json`, `cohere_model.json`, `vad_model.json`, `speaker_models.json`, `echo_model.json`). Change the revision and the hashes together. Exports
  are checked for completeness and known-bad toolchains only (`export_checks.json`).
- `convert_model.sh` takes `--out`. Setting `OUT_DIR` in the environment is ignored, and the export overwrites the
  real model directory.
- LLM exports for the NPU need channel-wise INT4 (`--group-size -1`). A group-wise one never finishes compiling.
- NPU model memory isn't in RSS. Read `drm-resident-memory` in `/proc/<pid>/fdinfo/<accel fd>`.

## Sessions, cleanup and file import

- **`.vwsession` is a contract with vinoSearch**, which carries byte-for-byte copies of
  `tests/fixtures/session_v1*.vwsession`. New attestation fields are additive; a layout change needs
  `vinowhisper-session/2`.
- Summaries and file imports are background work and yield to live captions and dictation.
- Cleanup may only delete words, never add or reword. That is also why it has no repetition penalty.
- Facts in a summary that code can supply (timestamps, what was playing, the footer) are written by code, not asked
  of the model.
- The voice recordings in `~/aecbench` are Karan's. They are never fixtures.

## Settings and sessions windows (`gui/`)

- Keep `vsync: false`. With vsync, a swap waits on a frame callback that KWin holds back, and the window goes
  "Not Responding".
- The bundled Inter has no arrow glyphs, and a missing glyph has panicked egui. Check before using a symbol.
- The window sends `vinowhisper-tray reload` after each save. A page applies a model delete only once the status says
  the model is gone.
- `gui.json` keeps its name; both binaries read it.

## Packaging

- `overlay.py` downloads the tray and window only when a pin exists (`tray_release.json`, `gui_release.json`, written
  at release), and a mismatch installs nothing. No pin, no download.
- In the Flatpak each `flatpak run` is its own sandbox and shares only `$XDG_RUNTIME_DIR/app/<id>`. Sockets and
  summary files go there, and long-lived processes start through `flatpak-spawn --latest-version`.
- The bundle carries its own Python 3.13, and `no-debuginfo` is set manifest-wide because `eu-strip` breaks that binary.
- `install.sh --uninstall` deletes the installer's clone only when it is clean, fully pushed and has no stash.
