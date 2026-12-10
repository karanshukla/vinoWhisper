# Debugging

vinoWhisper provides session recording, offline replay, and system diagnostics so stitcher issues, window sizing, and audio problems can be debugged without live playback.

## Recording and offline replay

Passing `--record DIR` to `vinowhisper-caption` writes two files:

- `audio.wav`: 16 kHz mono 16-bit PCM audio.
- `events.jsonl`: one JSON event per cycle with `--debug` metrics and the raw pre-stitch transcript, flushed immediately.

Replay commands:

- `vinowhisper-replay DIR --restitch`: feeds recorded transcripts back through the stitcher without an NPU, server, or audio stack.
- `vinowhisper-replay DIR --sweep 8,12,16,20`: re-slices recorded audio against the running server to compare window sizes.

`tests/fixtures/espeak_12s_session.jsonl` holds recorded NPU decodes used by `test_a_real_session_prints_no_phrase_twice` to guard against stitcher regressions.

## Environment diagnostics (`vinowhisper-doctor`)

`vinowhisper-doctor` checks:

- OpenVINO devices and selected device
- Model export compatibility and digest verification
- Server reachability
- Audio capture backend, default sink, mute state, and `monitor.channel-volumes`
- Live input levels on the default sink monitor and playing apps (`--no-probe` skips this)

To test mute behavior, run `vinowhisper-doctor` once while audio plays normally and once muted. If the sink monitor drops to silence while an app stream stays audible, the doctor reports it.

