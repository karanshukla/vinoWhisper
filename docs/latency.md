# Latency

Caption latency comes from decode cycle time and the two-cycle agreement rule that prevents unstable words from flashing on screen.

## Window size and cycle time

The caption loop is synchronous, so the hop between consecutive windows is the previous decode time, or the minimum hop when the decode was quicker. Because LocalAgreement-2 requires two windows to agree before printing a word, captions trail speech by roughly twice the cycle time.

Whisper's encoder always pads input to 30s, while the decoder runs one step per output token, so larger windows emit more tokens and decode slower. The default is 12s:

```bash
vinowhisper-caption --window 8      # lower lag, less context, more wording drift
vinowhisper-caption --window 20     # steadier wording, higher lag
```

- Decoding waits until the buffer holds at least `config.MIN_WINDOW_S` (1.5s) to avoid short-window hallucinations. On exit, held pending words are flushed.
- The minimum hop is 0.5s (`config.MIN_HOP_S`), and 0.3s for Cohere. On the Wildcat Lake NPU that prints Cohere's words 0.27s sooner on average and keeps the NPU busy 86% of the time instead of 52% (2026-12-29).
- Use `--debug` to inspect per-cycle window, hop, RMS, gain, first-token time, and total cycle time.
- Use `vinowhisper-replay DIR --sweep` to compare window sizes on your own recordings.

## Why captions drift across windows

Each cycle re-decodes an overlapping window with new right-context, so Whisper's phrasing often shifts until it settles. `stitch.py` applies LocalAgreement-2: a word prints only after two decodes agree on it, suppressing single-cycle hallucinations at the cost of the two-cycle lag floor. Priming with `initial_prompt` is blocked on OpenVINO's NPU pipeline (`RuntimeError: 'initial_prompt' parameter is not supported on NPU device`), so some cross-window drift remains.

## How the stitcher finds overlap

`stitch.py` pairs each rule with a recurring failure mode:

- **Bounded search tail:** Searches only the trailing confirmed words so an earlier common phrase cannot re-anchor the match.
- **Normalized comparison:** Ignores case and punctuation differences when matching anchors (preserving original formatting on output).
- **Furthest valid match:** Filters blocks by minimum match size first, then picks the furthest reach so one inserted word does not reprint an earlier block.
- **Short-decode scaling and boundary check:** Scales the minimum match length for short outputs and checks boundary prefixes directly when `SequenceMatcher` finds no internal match.
- **Re-spelled trailing words:** Compares confirmed words past the anchor as joined strings against the start of the new decode so minor edge re-spellings do not reprint.
- **Stall realignment:** Realigns against pending words if noise or speaker changes stall commits long enough for the confirmed tail to leave the window.
- **Minimum anchor coverage:** Rejects short recurring phrases that cover too little of the overlap.
- **Repeat collapse:** Folds runaway character and normalized word loops without deleting normal repeated speech.

## Translation drift and lookback agreement

In `--task translate`, phrasing alternates between equivalent translations across consecutive cycles, resetting strict consecutive agreement. `stitch.py` checks agreement against either of the last two decodes (`_LOOKBACK_DECODES`), trimming typical commit gaps while still requiring two decodes to agree.

## Fast speech and repetition caps

- **Token cap:** `config.max_new_tokens` limits decode output proportionally to audio duration (scaled by `config.MULTILINGUAL_TOKEN_FACTOR` for non-English) so looping decodes terminate quickly instead of hitting Whisper's 448-token limit.
- **Loops cut off early:** a caption decode that ends in the same phrase 8 times over (and at least 60 characters of it) is stopped instead of running to the token cap. Dictation and file imports run on, because they decode each piece once and would lose any words after the loop.
- **Fixed vs. variable buffers:** Trimming confirmed audio using Whisper word timestamps (`return_timestamps=True`) was prototyped and rejected because timestamp mode requires a larger compiled decoder on the NPU and degrades normal-speed accuracy due to shorter average context.

## Language switches and the stall breaker

With `--language auto`, captions can stall after a language switch while the previous language remains in the 12s window. `caption.stall_window_s` shrinks requests to `STALL_WINDOW_S` (6s) after `STALL_AFTER_S` (4s) without a commit until a word lands (silence resets the timer). The stall breaker is disabled in `--task translate`, where stalls come from translation phrasing drift rather than lingering audio.

