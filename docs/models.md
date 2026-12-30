# Speech models

New installs use Cohere's [Transcribe 2 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano). Whisper small and NVIDIA's [Canary 1B v2](https://huggingface.co/nvidia/canary-1b-v2) are also supported. Select a model under **Settings → Speech → Speech model** or pass `--model whisper-small|canary-1b-v2|cohere-transcribe-2.0-nano` to `vinowhisper-server`. The choice lives in `~/.config/vinowhisper/language.json`; switching restarts the server. If no model has been saved there and a Whisper export is on disk, Whisper is used, so upgrading doesn't change the model you run.

Cohere is the fastest of the three on the NPU and close to Whisper on English. Whisper is the most accurate on stitched English captions. Canary supports the most European languages and is the strongest at translating into English. Cohere can't translate, and it doesn't use your vocabulary list while decoding, only to correct spelling afterwards. For either, use `vinowhisper-setup --model whisper-small`.

| Feature | Whisper small(.en) | Canary 1B v2 | Cohere Transcribe 2 Nano |
|---|---|---|---|
| Languages | `en`, `fr`, `de`, `es`, `auto` | 25 European languages (`auto` translates to English only) | `en`, `nl`, `fr`, `de`, `el`, `it`, `ko`, `pl`, `pt`, `es`, `vi`, `auto` |
| Translation | Into English | Into English (`en → X` disabled) | None |
| Installation | `vinowhisper-setup --model whisper-small` | Settings → Speech, `vinowhisper-canary model fetch`, or `uv run scripts/export_canary.py` | Settings → Speech or `vinowhisper-cohere model fetch` |
| Download | Exported locally | 972 MB (NPU) | 452 MB |
| License | MIT | CC-BY-4.0 | Apache 2.0 |

Measured on the Wildcat Lake NPU with 12 s windows (Cohere on 2026-12-29; the other two decodes are from 2026-11-06, replayed through the same stitcher). The text is 4.6 minutes of one LibriVox reader, so treat WER differences under a point as a tie.

| | Whisper small.en | Canary 1B v2 | Cohere Transcribe 2 Nano |
|---|---|---|---|
| Stitched English WER | 4.8% | 5.8% | 5.2% |
| Mean decode | 0.66 s | 0.83 s | 0.29 s |

## Downloading and deleting models

- **Canary:** Download via **Settings → Speech**, `vinowhisper-setup --model canary-1b-v2`, or `vinowhisper-canary model status|fetch|delete` (outputs JSON lines). Fetches pinned INT8 exports for NPU ([arankays/canary-1b-v2-int8-ov](https://huggingface.co/arankays/canary-1b-v2-int8-ov)) or fp16 exports for CPU/GPU ([arankays/canary-1b-v2-fp16-ov](https://huggingface.co/arankays/canary-1b-v2-fp16-ov)), verified against `vinowhisper/canary_model.json`. Deleting the model in use switches to another installed one.
- **Cohere:** Download via **Settings → Speech**, `vinowhisper-setup` (add `--model cohere-transcribe-2.0-nano` if another model is already set up), or `vinowhisper-cohere model status|fetch|delete`. Every device uses the same INT8 export ([arankays/cohere-transcribe-2.0-nano-int8-ov](https://huggingface.co/arankays/cohere-transcribe-2.0-nano-int8-ov)), verified against `vinowhisper/cohere_model.json`.
- **Whisper:** **Settings → Speech → Whisper small** (or `vinowhisper-whisper model status|delete|delete-source`) manages the Whisper exports, step exports, and source download. Deleting the source leaves active models working; deleting Whisper stops the server if Whisper is selected. Silero VAD is shared by all models and removed only on uninstall.

## Other languages

Cohere covers its 11 languages with one download (`vinowhisper-setup --language fr`). With Whisper, French, German, and Spanish need the multilingual `whisper-small` model (`vinowhisper-setup --model whisper-small --language fr`, or switch **Language** and **Translate to English** in the tray menu). `en` keeps `whisper-small.en`.

- `--task translate` translates supported languages into English with Whisper or Canary (translating into other languages is not supported).
- `--language auto` detects language per window; name the language when known to avoid mid-caption flips.

## Detect automatically

With Whisper, the overlay and terminal show the detected language (`auto: fr` or `auto: fr → en`) once two consecutive windows agree. Clients opt in via `X-Vinowhisper-Language: 1`, and the server appends a NUL byte and the language code after the text.

Canary lacks native detection, so "Detect automatically" always translates to English using `config.CANARY_AUTO_SOURCE` (`fr`). Cohere detects the language and transcribes in it, but does not say which one it heard, so the status shows `auto` alone. Cohere recommends naming the language for clips under 4 s.

That works because the source tag is a weak hint when the output is English: the encoder hears the audio the same whatever the tag says. #143 checked it on two windows each (2026-11-06): French named German and German named French translated correctly, and French named English let French words through, since English is also the output. So the auto tag is never `en`.

Spanish was first run on 2026-12-18: a live Dominican baseball broadcast (fast commentary, crowd noise) read well on the NPU both with Spanish named and through Detect automatically, where Whisper small had struggled with it. That is one session judged by eye, not a WER measurement.

## Exporting and running Canary

```bash
uv run scripts/export_canary.py
```

`export_canary.py` is a PEP 723 script with its own `transformers` dependency (Canary requires `transformers>=5.15`, whereas Whisper NPU export requires `transformers<5.4`). It verifies pinned files from `model_sources.json`, validates the decoder wrapper, writes fp16 and per-channel INT8 IRs, and runs under a `systemd-run` memory cap.

At runtime, `vinowhisper/canary.py` drives the encoder (static 12s window + valid-frame mask) and stateless single-token decoder with a NumPy port of Parakeet's mel extractor. Long dictations split at quiet pauses before each 12s boundary. On CPU, `canary.py` forces `INFERENCE_PRECISION_HINT=f32` because `AVX512_BF16` hosts otherwise default to `bfloat16` and emit end-of-text immediately. `Stitcher.push` drops decodes with a zlib compression ratio above 2.0 to guard against Canary startup repetition loops.

## Running Cohere Transcribe

`vinowhisper/cohere.py` shares `conformer.py` with Canary: the same mel features, tokenizer reader, 12 s window and greedy loop. The IR takes any length, so it is reshaped to the fixed window when it loads.

- **Provenance:** our Hugging Face repo is a byte-for-byte copy of [jinhwan000's port](https://huggingface.co/jinhwan000/cohere-transcribe-2.0-nano-ov) at `9532ede`. Its weights were compared with Cohere's `model.safetensors` on 2026-12-29. The fp16 port matches, and INT8 is within about half a quantization step.
- **GPU and CPU** run with `INFERENCE_PRECISION_HINT=f32`. At f16, the Xe3 iGPU fails on the encoder's last `Concat` with OpenVINO 2026.5.1. That makes the GPU the slowest: a caption cycle took 0.25 s on the NPU, 0.34 s on the CPU and 1.09 s on the GPU (2026-12-29). Without an NPU, pick **CPU** under Settings → Speech → Device.
- **Clean decodes:** with **Clean up dictation** on, Cohere leaves out fillers and stammers as it decodes (`X-Vinowhisper-Clean: 1`). Spoken edits ("no wait", "scratch that") still need the cleanup model.
- **Full stops:** Cohere ends most windows in a full stop, finished or not. Captions hold a sentence-ending last word until a third decode ends on it.
- **Not offered:** Chinese and Japanese have no spaces, so the stitcher sees one long word. Arabic needs right-to-left text, which egui doesn't lay out. Detect automatically can still print them.

## Custom Whisper step decode loop

Because `WhisperPipeline` blocks decoder prompts on the NPU, vocabulary prompting on the NPU uses a custom export (`scripts/export_whisper.py`) and pure Python/NumPy decode loop (`vinowhisper/whisper_step.py`).

- `scripts/export_whisper.py` traces Whisper directly (avoiding `optimum` and `transformers<5.4`) into fp16 and INT8 `encoder.xml`, `decoder.xml`, and `prefill.xml` (single-call prompt prefill using a one-hot mask); the server loads the fp16 export (`config.STEP_MODEL_DIR`) for exact parity with `WhisperPipeline`.
- When the step export exists, language is not `auto`, and `vocabulary.txt` is non-empty, the server pre-compiles the step models on Whisper NPU startup so the first dictation does not hit a cold compile.

