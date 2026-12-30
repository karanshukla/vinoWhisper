# Security

## Local data handling

Audio is captured from PipeWire or PulseAudio, transcribed locally, and shown in the terminal or overlay. Capture and transcription make no network calls, collect no telemetry, and use no cloud services.

OpenVINO bundles `openvino_telemetry`, which treats a missing consent file as opt-in. vinoWhisper blocks `openvino_telemetry` before importing `openvino` (without modifying `~/intel/openvino_telemetry`), and model export runs `optimum-cli` with `CI=true` (`disable_in_ci`). The only outbound network requests are user-triggered package installs and one-time hash-verified model downloads from Hugging Face.

Optional dictation LLM cleanup (`VINOWHISPER_CLEANUP=1` or Settings → Cleanup) also runs locally inside the server. Its model is downloaded once from Hugging Face, verified against commit and per-file SHA-256 hashes in `vinowhisper/cleanup_model.json`, and re-hashed before loading whenever a file's size, mtime, or inode changes. Output validation enforces word deletion only (never insertion or rewording), and requests have a server timeout.

- `--record` creates directories as `0700` and files as `0600`.
- `--transcript` (off by default) writes confirmed text with the same permissions and is never auto-deleted.

## Server trust boundary

The transcription server listens on `$XDG_RUNTIME_DIR/vinowhisper/server.sock` (mode `0600` in a `0700` directory), restricting access to your user account. Any process running as your user can send audio for transcription, run cleanup, query `/health`, or stop the server with `POST /quit`.

The server exits with an error if `XDG_RUNTIME_DIR` is unset (never falling back to `/tmp`), rejects TCP sockets from legacy units, and sets umask `0077` and `PR_SET_NO_NEW_PRIVS` on startup. Clients spawn the server on demand without a systemd unit.

## Model download and export verification

`vinowhisper-setup` and `scripts/convert_model.sh` verify models in two steps:

1. **Pinned source download (enforced):** `vinowhisper/model_sources.json` pins `openai/whisper-small.en` by commit and per-file SHA-256. `vinowhisper.source` downloads into `~/.local/share/vinowhisper/models/source/`, hashes every file, and aborts on any mismatch before `optimum-cli` runs offline (`HF_HUB_OFFLINE=1`).
2. **Export check (not a security control):** `vinowhisper/export_checks.json` lists the files the NPU export must contain and the export toolchains known to produce a broken model. Setup and `vinowhisper-doctor` refuse a partial export or one from a known-bad toolchain.

The exported files are not hashed. Their bytes change with every OpenVINO or optimum release, and the toolchain is read from metadata inside the files, so a digest could not tell tampering from an upgrade. The download check in step 1 is the integrity guarantee: the export is built offline from verified source files. Stateful (CPU/GPU) and custom `--model` exports have no entry and report `unchecked`.

### Open advisories in the export toolchain

`vinowhisper[export]` pins `transformers<5.4` (resolving 5.3.0) because 5.4.0+ exports a decoder that fails on the NPU. `optimum-intel` also caps `transformers` (below 5.16 as of 2.4.1), which rules out the last fix below on its own:

- [GHSA-fgcw-684q-jj6r](https://github.com/advisories/GHSA-fgcw-684q-jj6r) (CVE-2026-5241, fixed in 5.5.0): crafted model repository can run code on load even with `trust_remote_code` disabled.
- [GHSA-xrqw-3rrv-vx5w](https://github.com/advisories/GHSA-xrqw-3rrv-vx5w) (CVE-2026-9856, fixed in 5.10.0): crafted `tokenizer_config.json` can cause `save_pretrained()` to write outside the output directory.
- [GHSA-p9cj-vqc4-6qf6](https://github.com/advisories/GHSA-p9cj-vqc4-6qf6) (CVE-2026-145808, fixed in 5.25.0): `transformers serve` lets clients load models other than the pinned one. vinoWhisper never runs `transformers serve`.

The export also pulls in Pillow (through torchvision), which has no fixed release yet for [GHSA-rr9w-vmjp-9cg9](https://github.com/advisories/GHSA-rr9w-vmjp-9cg9) (CVE-2026-137940): an ImageMath division can crash the process. vinoWhisper doesn't use Pillow.

Nothing at runtime imports `transformers`; it runs only during one-time export. The default model is a pinned, SHA-256-verified download and needs no export; Whisper is exported from pinned, SHA-256-verified source files. Passing `--model` with an unpinned repository bypasses source verification; only export repositories you trust.

## Setup wizard and installer script

`vinowhisper-setup` prints every command (including `sudo`) and prompts before running it (`--yes` accepts automatically; `--dry-run` prints without running). Package names come from `vinowhisper/distro.py`.

`scripts/install.sh` checks out the latest release tag, installs a hash-pinned `uv` release if needed, runs `uv sync --locked`, and delegates system changes to `vinowhisper-setup`.

## Reporting a vulnerability

Open a [GitHub security advisory](https://github.com/karanshukla/vinoWhisper/security/advisories/new) instead of a public issue. As a personal project, responses are best-effort.

