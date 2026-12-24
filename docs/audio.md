# Audio capture

How vinoWhisper captures desktop and microphone audio, handles system mute, and filters silence and non-speech audio.

## Distro support

Audio capture selects a backend automatically:

- **PipeWire (`pw-record`):** Preferred, and the only backend that supports capturing a single application (`--target`).
- **PulseAudio (`parec`):** Fallback for full-sink and microphone capture (`--list-targets` lists monitor sources instead).

When `pactl` is available (including via `pipewire-pulse`), it queries the default sink and mute state; otherwise PipeWire's `default.audio.sink` metadata is used. Set `VINOWHISPER_CAPTURE_BACKEND=pipewire` or `pulseaudio` to override detection.

`vinowhisper/distro.py` maps audio, decoder, and driver packages across Fedora (including Atomic), Debian/Ubuntu, Arch, openSUSE (including Aeon/MicroOS), Void, Gentoo, Alpine, and NixOS using `/etc/os-release` (`ID`, then `ID_LIKE`). Only Fedora has been tested on hardware; other families come from package indexes, so `vinowhisper-setup` and `vinowhisper-doctor` print commands for confirmation instead of running them silently. Report wrong package names via [CONTRIBUTING.md](../CONTRIBUTING.md).

## System mute and volume behavior

System mute and volume sliders do **not** stop captions on PipeWire. PipeWire's `monitor.channel-volumes` defaults to `false`, so the default sink monitor taps audio pre-volume and pre-mute.

What actually silences capture:

1. **Muting the application itself:** Muting a browser tab or app in the mixer writes silence into its PipeWire stream, which `--target` cannot bypass.
2. **Targeting `effect_output.bass_eq`:** That node sits downstream of volume and mute controls and goes silent when muted; target an actual application stream instead.
3. **Nothing playing:** `vinowhisper-doctor` reports explicitly when all probed targets read silent.

Quiet audio is normalized up to `config.MAX_GAIN` before inference so low-volume web video still transcribes accurately.

## Silence

Audio below `config.SILENCE_RMS_THRESHOLD` is skipped to save NPU cycles. Because brief pauses are normal, the terminal displays a "no signal" troubleshooting notice only after sustained silence.

## Sound that is not speech

Whisper tries to transcribe non-speech audio if it passes the RMS gate. By default, the caption loop runs each chunk through Silero VAD (`vad.py`) on the CPU:

- Windows without enough detected speech are skipped (`Silence` with `no_speech` set), and the UI shows "no speech" instead of "no signal".
- During a pause, the window still holds the last speech. The loop stops decoding it after two decodes in a row with no words waiting to be confirmed, and starts again when Silero hears new speech.
- Non-speech gaps between utterances are attenuated before gain normalization so background music or hum does not reach Whisper.

Pass `--no-speech-gate` to disable Silero VAD. Pauses are then decoded too. Note that Silero detects voice-like energy rather than intelligible words, so mumbled or distorted speech still passes; filtering unintelligible speech would require token confidence scores that the NPU static pipeline does not expose.

