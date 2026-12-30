import json
import math
import re
from collections.abc import Callable
from pathlib import Path

import numpy as np

from . import config, devices, ovfetch
from .transcriber import BaseTranscriber

# One decoder step: a token and its position in, the logits for the next token out.
Step = Callable[[int, int], np.ndarray]

# Fixed by the export (scripts/export_canary.py, cohere.py): the encoder takes exactly this many frames.
SAMPLE_RATE_HZ = 16_000
HOP = 160
N_FFT = 512
WIN = 400
N_MELS = 128
PREEMPHASIS = 0.97
LOG_GUARD = 2.0**-24
NORM_EPSILON = 1e-5
WINDOW_S = 12.0
FRAMES = int(WINDOW_S * SAMPLE_RATE_HZ) // HOP + 1
CACHE_SLOTS = 192
EOS = 3
# Longer audio (a dictation piece, up to MAX_WINDOW_S) is cut near this into WINDOW_S chunks.
CHUNK_SEARCH_S = 3.0


def _hz_to_mel(hz: np.ndarray) -> np.ndarray:
    # Slaney: linear to 1 kHz, logarithmic above (librosa's default, which Parakeet uses).
    f_sp, min_log_hz = 200.0 / 3, 1000.0
    min_log_mel, logstep = min_log_hz / f_sp, math.log(6.4) / 27.0
    mel = hz / f_sp
    above = hz >= min_log_hz
    mel[above] = min_log_mel + np.log(hz[above] / min_log_hz) / logstep
    return mel


def _mel_to_hz(mel: np.ndarray) -> np.ndarray:
    f_sp, min_log_hz = 200.0 / 3, 1000.0
    min_log_mel, logstep = min_log_hz / f_sp, math.log(6.4) / 27.0
    hz = f_sp * mel
    above = mel >= min_log_mel
    hz[above] = min_log_hz * np.exp(logstep * (mel[above] - min_log_mel))
    return hz


def mel_filters() -> np.ndarray:
    fft_hz = np.linspace(0, SAMPLE_RATE_HZ / 2, N_FFT // 2 + 1)
    mel_hz = _mel_to_hz(
        np.linspace(
            _hz_to_mel(np.array([0.0]))[0],
            _hz_to_mel(np.array([SAMPLE_RATE_HZ / 2]))[0],
            N_MELS + 2,
        )
    )
    fdiff = np.diff(mel_hz)
    ramps = mel_hz[:, None] - fft_hz[None, :]
    lower = -ramps[:-2] / fdiff[:-1, None]
    upper = ramps[2:] / fdiff[1:, None]
    weights = np.maximum(0, np.minimum(lower, upper))
    weights *= (2.0 / (mel_hz[2:] - mel_hz[:-2]))[:, None]
    return weights.astype(np.float32)


_FILTERS: np.ndarray | None = None


# Parakeet's extractor without torch; an unmasked pad moves the encoder's output.
def features(samples: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    global _FILTERS
    if _FILTERS is None:
        _FILTERS = mel_filters()
    x = np.asarray(samples, dtype=np.float32)[: FRAMES * HOP]
    n = x.size
    x = np.concatenate([x[:1], x[1:] - PREEMPHASIS * x[:-1]])
    x = np.pad(x, (N_FFT // 2, N_FFT // 2))
    frames = 1 + n // HOP
    window = np.zeros(N_FFT, dtype=np.float32)
    left = (N_FFT - WIN) // 2
    window[left : left + WIN] = np.hanning(WIN)
    idx = np.arange(N_FFT)[None, :] + HOP * np.arange(frames)[:, None]
    spec = np.fft.rfft(x[idx] * window, axis=-1)
    power = (spec.real**2 + spec.imag**2).astype(np.float32)
    mel = np.log(power @ _FILTERS.T + LOG_GUARD)
    valid = max(1, n // HOP)
    real = mel[:valid]
    mean = real.mean(axis=0)
    std = np.sqrt(((real - mean) ** 2).sum(axis=0) / max(valid - 1, 1))
    mel = (mel - mean) / (std + NORM_EPSILON)
    out = np.zeros((1, FRAMES, N_MELS), dtype=np.float32)
    out[0, :valid] = mel[:valid]
    mask = np.zeros((1, FRAMES), dtype=np.int64)
    mask[0, :valid] = 1
    return out, mask


_BYTE = re.compile(r"^<0x([0-9A-Fa-f]{2})>$")


class Detokenizer:
    def __init__(self, tokenizer_json: Path) -> None:
        raw = json.loads(tokenizer_json.read_text(encoding="utf-8"))
        vocab: dict[str, int] = dict(raw["model"]["vocab"])
        for added in raw.get("added_tokens", []):
            vocab[added["content"]] = added["id"]
        self.ids = vocab
        self.pieces = {i: p for p, i in vocab.items()}
        self.special = {a["id"] for a in raw.get("added_tokens", []) if a.get("special")}
        self.special |= {i for p, i in vocab.items() if p.startswith("<|") and p.endswith("|>")}

    def id(self, piece: str) -> int:
        try:
            return self.ids[piece]
        except KeyError:
            raise ValueError(f"the tokenizer has no {piece}") from None

    def decode(self, ids: list[int]) -> str:
        out = bytearray()
        for i in ids:
            if i in self.special:
                continue
            piece = self.pieces.get(i, "")
            byte = _BYTE.match(piece)
            out += bytes([int(byte.group(1), 16)]) if byte else piece.encode("utf-8")
        return out.decode("utf-8", errors="replace").replace("▁", " ").lstrip(" ")


def chunks(samples: np.ndarray) -> list[np.ndarray]:
    limit = int(WINDOW_S * SAMPLE_RATE_HZ)
    out = []
    rest = samples
    step = SAMPLE_RATE_HZ // 10
    while rest.size > limit:
        lo = limit - int(CHUNK_SEARCH_S * SAMPLE_RATE_HZ)
        energy = [
            float(np.square(rest[s : s + step]).mean()) for s in range(lo, limit - step + 1, step)
        ]
        cut = lo + step * int(np.argmin(energy)) + step // 2
        out.append(rest[:cut])
        rest = rest[cut:]
    out.append(rest)
    return out


REQUIRED_FILES = ("encoder.xml", "decoder.xml", "tokenizer.json")


# What Canary and Cohere Transcribe share: a fixed encoder window, then our own greedy loop.
class ConformerTranscriber(BaseTranscriber):
    def __init__(
        self,
        model_dir: Path | None = None,
        device: str | None = None,
        language: str = config.DEFAULT_LANGUAGE,
        task: str = config.DEFAULT_TASK,
    ) -> None:
        super().__init__(model_dir, device, language, task)
        self._encoder: object | None = None
        self._decoder: object | None = None
        self._tok: Detokenizer | None = None

    def _prompt_pieces(self, clean: bool) -> tuple[str, ...]:
        raise NotImplementedError

    def _listen(self, samples: np.ndarray) -> Step:
        raise NotImplementedError

    def _compile_options(self, kind: str) -> dict[str, str]:
        raise NotImplementedError

    def _graph(self, core: object, path: Path) -> object:
        return str(path)

    def _default_model_dir(self, kind: str) -> Path:
        return config.model_dir(kind, model=self.model)

    def _check_export(self, kind: str, model_dir: Path) -> None:
        variant = "npu" if kind == "NPU" else "stateful"
        missing = [name for name in REQUIRED_FILES if not (model_dir / name).is_file()]
        if missing:
            label = config.PREBUILT_MODELS[self.model].label
            raise FileNotFoundError(
                f"no {label} export at {model_dir} (missing {', '.join(missing)})\n"
                f"  run: {config.export_command(variant, model=self.model)}"
            )

    def _build(self, selection: devices.Selection, model_dir: Path) -> None:
        import openvino as ov

        try:
            ovfetch.preload()
        except ovfetch.OvfetchError:
            if selection.kind == "NPU":
                raise
        core = ov.Core()
        self._tok = Detokenizer(model_dir / "tokenizer.json")
        options = self._compile_options(selection.kind)
        self._encoder, self._decoder = (
            core.compile_model(
                self._graph(core, model_dir / name), selection.device.name, options
            ).create_infer_request()
            for name in ("encoder.xml", "decoder.xml")
        )
        self._pipeline = True

    def _unload(self) -> None:
        self._encoder = self._decoder = None
        self._pipeline = None

    def prompt(self, clean: bool = False) -> list[int]:
        tok = self._tok
        if tok is None:
            raise RuntimeError("call load() before prompt()")
        return [tok.id(piece) for piece in self._prompt_pieces(clean)]

    def _generate(
        self,
        samples: np.ndarray,
        streamer: Callable[[str], bool],
        biased: bool = False,
        clean: bool = False,
    ) -> str:
        if self._pipeline is None:
            self.load()
        pieces = chunks(np.asarray(samples, dtype=np.float32))
        for n, piece in enumerate(pieces):
            if n and streamer(" "):
                break
            if self._decode(piece, streamer, self.prompt(clean)):
                break
        return ""

    def _decode(
        self, samples: np.ndarray, streamer: Callable[[str], bool], prompt: list[int]
    ) -> bool:
        tok = self._tok
        if self._encoder is None or self._decoder is None or tok is None:
            raise RuntimeError(f"no {self.model} model on {self.device} after load()")
        step = self._listen(samples)
        budget = min(
            config.max_new_tokens(samples.size / SAMPLE_RATE_HZ, self.multilingual),
            CACHE_SLOTS - len(prompt),
        )
        tokens, shown, t = list(prompt), "", 0
        while t < CACHE_SLOTS and len(tokens) - len(prompt) < budget:
            logits = step(tokens[t], t)
            t += 1
            if t < len(tokens):
                continue
            nxt = int(np.argmax(logits))
            if nxt == EOS:
                break
            tokens.append(nxt)
            text = tok.decode(tokens[len(prompt) :])
            # A byte-fallback character arrives over several tokens; wait until it is whole.
            if text.endswith("\ufffd") or not text.startswith(shown):
                continue
            if text != shown:
                stop = streamer(text[len(shown) :])
                shown = text
                if stop:
                    return True
        return False
