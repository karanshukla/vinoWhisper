# Speech models

vinoWhisper defaults to Whisper small and also supports NVIDIA's [Canary 1B v2](https://huggingface.co/nvidia/canary-1b-v2). Select a model under **Settings → Speech → Speech model** or pass `--model whisper-small|canary-1b-v2` to `vinowhisper-server`. The choice lives in `~/.config/vinowhisper/language.json`; switching restarts the server.

Whisper is more accurate on stitched English captions, while Canary is stronger for translation into English and supports more European languages.

| Feature | Whisper small(.en) | Canary 1B v2 |
|---|---|---|
| Languages | `en`, `fr`, `de`, `es`, `auto` | European languages (`auto` translates to English only) |
| Translation | Into English | Into English (`en → X` disabled) |
| Installation | `convert_model.sh` | Settings → Speech, `vinowhisper-canary model fetch`, or `uv run scripts/export_canary.py` |
| License | MIT | CC-BY-4.0 |

## Downloading and deleting models

- **Canary:** Download via **Settings → Speech**, `vinowhisper-setup --model canary-1b-v2`, or `vinowhisper-canary model status|fetch|delete` (outputs JSON lines). Fetches pinned INT8 exports for NPU ([arankays/canary-1b-v2-int8-ov](https://huggingface.co/arankays/canary-1b-v2-int8-ov)) or fp16 exports for CPU/GPU ([arankays/canary-1b-v2-fp16-ov](https://huggingface.co/arankays/canary-1b-v2-fp16-ov)), verified against `vinowhisper/canary_model.json`. Deleting Canary while active switches back to Whisper.
- **Whisper:** **Settings → Speech → Whisper small** (or `vinowhisper-whisper model status|delete|delete-source`) manages the Whisper exports, step exports, and source download. Deleting the source leaves active models working; deleting Whisper stops the server if Whisper is selected. Silero VAD is shared by both models and removed only on uninstall.

## Other languages

French, German, and Spanish work offline with Whisper's multilingual `whisper-small` model (`vinowhisper-setup --language fr`, or switch **Language** and **Translate to English** in the tray menu). `en` keeps `whisper-small.en`.

- `--task translate` translates supported languages into English (translating into other languages is not supported).
- `--language auto` detects language per window; name the language when known to avoid mid-caption flips.

## Detect automatically

With Whisper, the overlay and terminal show the detected language (`auto: fr` or `auto: fr → en`) once two consecutive windows agree. Clients opt in via `X-Vinowhisper-Language: 1`, and the server appends a NUL byte and the language code after the text.

Canary lacks native detection, so "Detect automatically" always translates to English using `config.CANARY_AUTO_SOURCE` (`fr`). Auto-language transcription is Whisper-only.

That works because the source tag is a weak hint when the output is English: the encoder hears the audio the same whatever the tag says. #143 checked it on two windows each (2026-11-06): French named German and German named French translated correctly, and French named English let French words through, since English is also the output. So the auto tag is never `en`.

Spanish was first run on 2026-12-18: a live Dominican baseball broadcast (fast commentary, crowd noise) read well on the NPU both with Spanish named and through Detect automatically, where Whisper small had struggled with it. That is one session judged by eye, not a WER measurement.

## Exporting and running Canary

```bash
uv run scripts/export_canary.py
```

`export_canary.py` is a PEP 723 script with its own `transformers` dependency (Canary requires `transformers>=5.15`, whereas Whisper NPU export requires `transformers<5.4`). It verifies pinned files from `model_sources.json`, validates the decoder wrapper, writes fp16 and per-channel INT8 IRs, and runs under a `systemd-run` memory cap.

At runtime, `vinowhisper/canary.py` drives the encoder (static 12s window + valid-frame mask) and stateless single-token decoder with a NumPy port of Parakeet's mel extractor. Long dictations split at quiet pauses before each 12s boundary. On CPU, `canary.py` forces `INFERENCE_PRECISION_HINT=f32` because `AVX512_BF16` hosts otherwise default to `bfloat16` and emit end-of-text immediately. `Stitcher.push` drops decodes with a zlib compression ratio above 2.0 to guard against Canary startup repetition loops.

## Custom Whisper step decode loop

Because `WhisperPipeline` blocks decoder prompts on the NPU, vocabulary prompting on the NPU uses a custom export (`scripts/export_whisper.py`) and pure Python/NumPy decode loop (`vinowhisper/whisper_step.py`).

- `scripts/export_whisper.py` traces Whisper directly (avoiding `optimum` and `transformers<5.4`) into fp16 and INT8 `encoder.xml`, `decoder.xml`, and `prefill.xml` (single-call prompt prefill using a one-hot mask); the server loads the fp16 export (`config.STEP_MODEL_DIR`) for exact parity with `WhisperPipeline`.
- When the step export exists, language is not `auto`, and `vocabulary.txt` is non-empty, the server pre-compiles the step models on Whisper NPU startup so the first dictation does not hit a cold compile.

