# Architecture

vinoWhisper splits audio capture and UI from model inference using an on-demand local server that starts automatically and exits when idle.

## On-demand server

Nothing runs in the background until a client needs inference:

1. Any client (captions, dictation, file transcription, or `vinowhisper-doctor`) connects to `$XDG_RUNTIME_DIR/vinowhisper/server.sock`.
2. If no server is listening, `vinowhisper/launch.py` spawns `vinowhisper-server` detached, acquires a lock file beside the socket so concurrent clients start only one instance, waits for the socket to accept, and retries.
3. The server exits automatically after `config.IDLE_TIMEOUT_S` (5 minutes) without requests, freeing mapped NPU model memory rather than relying on swap/zram.

`vinowhisper-caption` runs a `/health` check before entering the caption loop so a cold model load reports that it is waiting for the server instead of appearing hung.

- **Device config:** Stored in `~/.config/vinowhisper/server.json` (written by `vinowhisper-setup --device` and the Device setting on the Speech page; overridden by `--device` on `vinowhisper-server`). A picked device that can't be used falls back to the ones after it ([hardware.md](hardware.md#device-selection)).
- **Logs:** Written to `~/.local/state/vinowhisper/server.log` and rotated to `server.log.old` on startup.

To unload the model immediately without waiting for the idle timeout:

```bash
vinowhisper-server --stop
```

This sends `POST /quit` over the Unix socket and waits for exit, aborting any in-flight decode.

## Server internals

- **Audio endpoint:** `/transcribe` accepts raw little-endian float32 PCM (16 kHz mono, no WAV header) matching the rolling buffer, rejecting payloads past `MAX_WINDOW_S` with HTTP 413.
- **Process hardening:** The server sets umask `0077` and `PR_SET_NO_NEW_PRIVS` on startup. (`MemoryDenyWriteExecute` would break OpenVINO's JIT CPU plugin, and `PrivateDevices` would hide `/dev/accel` and `/dev/dri`.)
- **Concurrency:** Pipeline calls are serialized behind a lock because `WhisperPipeline` and the NPU static pipeline hold a single set of compiled requests; HTTP stays threaded only so `/health` responds mid-decode.
- **Unix socket transport:** The server binds `$XDG_RUNTIME_DIR/vinowhisper/server.sock` (`0600` inside a `0700` directory) and exits if `XDG_RUNTIME_DIR` is unset. You can query it directly:

  ```bash
  curl --unix-socket "$XDG_RUNTIME_DIR/vinowhisper/server.sock" http://localhost/health
  ```

## Why OpenVINO GenAI instead of ONNX Runtime

`WhisperPipeline` handles mel extraction, encoder execution, KV-cached autoregressive decoding, tokenization, and streaming directly, whereas ONNX Runtime only executes graphs and would require reimplementing the full decode loop while invoking the same OpenVINO NPU compiler underneath. ONNX Runtime would only be relevant for non-Intel hardware, where `whisper.cpp` over Vulkan is preferred ([hardware.md](hardware.md)).

## Power

- **Idle NPU:** The kernel suspends the NPU shortly after the last inference, and the caption loop skips inference below the silence gate. Holding a loaded model costs RAM, not NPU power.
- **Visible vs. hidden overlay:** Active sink-monitor capture keeps the audio hardware awake even in silence; hiding the overlay stops `vinowhisper-caption` so the speaker sink can suspend and the server can exit after its idle timeout.

