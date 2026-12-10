# Echo cancellation for two-lane captions (vinoEcho)

When using speakers instead of headphones, the microphone picks up remote speech and echoes it into the `you` lane of `--source both` ([terminal.md](terminal.md)). `vinoecho` (`echo/`) cancels far-end speaker echo from the mic lane and is licensed under Apache-2.0 with LocalVQE's notice.

## How it works

Two [LocalVQE](https://github.com/localai-org/LocalVQE) models run on a dedicated CPU thread:

- **Kalman filter (`daf.py`):** Removes far-end echo without a suppression mask so near-end speech stays intact for Whisper.
- **v1.2 gate (`v12.py`):** OpenVINO IR (pinned in `vinowhisper/echo_model.json`, downloaded on first use) used only to drive the speech gate, preventing faint residual echo from triggering Silero VAD while you are silent.

Filter state (excluding audio history) persists across sessions under `$XDG_STATE_HOME/vinowhisper/echo/` keyed by `(sink, port, mic source)` for faster convergence on warm starts.

## Controls

Controlled by `--echo-cancel auto|on|off` (default `auto`; the tray reads `echo_cancel` from `gui.json`):

- `auto` disables echo cancellation when the default sink is Bluetooth (`bluez5`), USB, or a headphone/headset port, following PipeWire filter-chain sinks to the underlying output device. Built-in speakers and HDMI stay enabled.
- The output device is re-checked periodically so switching to headphones mid-call toggles echo cancellation automatically.
- `vinowhisper-caption --echo-status` prints the current `auto` decision as JSON.

## Safety nets

- **Text deduplication (`echo_text.py`):** Drops `you` lines that fuzzy-match recent `them` speech, recording them in `Cycle.dropped`.
- **Headphones hint (`echo_meter.py`):** Emits a `Hint` event when far-end echo is detected in the mic while you appear silent.

`echo/export/export_v12.py` rebuilds the v1.2 OpenVINO IR from LocalVQE (requires `torch`, `einops`, `pyyaml`, and a LocalVQE checkout).

