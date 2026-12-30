import numpy as np

from . import config, prebuilt
from .conformer import CACHE_SLOTS, ConformerTranscriber, Step, features

LAYERS = 8
HEADS = 8
HEAD_DIM = 128
# <|startofcontext|><|startoftranscript|><|emo:undefined|> src tgt <|pnc|><|noitn|><|notimestamp|><|nodiarize|>
PROMPT_HEAD = ("<|startofcontext|>", "<|startoftranscript|>", "<|emo:undefined|>")
PROMPT_TAIL = ("<|pnc|>", "<|noitn|>", "<|notimestamp|>", "<|nodiarize|>")
MASKED = -1e4


class CanaryTranscriber(ConformerTranscriber):
    model = config.CANARY_MODEL

    def _compile_options(self, kind: str) -> dict[str, str]:
        # A CPU with AVX512_BF16 defaults to bfloat16, and the decoder then answers nothing.
        return {"INFERENCE_PRECISION_HINT": "f32"} if kind == "CPU" else {}

    def _prompt_pieces(self, clean: bool) -> tuple[str, ...]:
        auto = self.language == config.AUTO_LANGUAGE
        source = config.CANARY_AUTO_SOURCE if auto else self.language
        target = "en" if self.task == "translate" else source
        return (*PROMPT_HEAD, f"<|{source}|>", f"<|{target}|>", *PROMPT_TAIL)

    def _listen(self, samples: np.ndarray) -> Step:
        import openvino as ov

        enc, dec = self._encoder, self._decoder
        feats, fmask = features(samples)
        result = enc.infer({"feats": feats, "fmask": fmask})  # type: ignore[union-attr, attr-defined]
        outputs = [result[o].copy() for o in enc.model_outputs]  # type: ignore[union-attr, attr-defined]
        dec.set_tensor("cmask", ov.Tensor(outputs[0]))  # type: ignore[union-attr, attr-defined]
        for j, cross in enumerate(outputs[1:]):
            dec.set_tensor(f"cross_{'kv'[j % 2]}{j // 2}", ov.Tensor(cross))  # type: ignore[union-attr, attr-defined]

        past = [np.zeros((1, HEADS, CACHE_SLOTS, HEAD_DIM), np.float32) for _ in range(2 * LAYERS)]
        mask = np.full((1, 1, 1, CACHE_SLOTS + 1), MASKED, np.float32)
        mask[..., CACHE_SLOTS] = 0

        def step(token: int, position: int) -> np.ndarray:
            dec.set_tensor("ids", ov.Tensor(np.array([[token]], np.int64)))  # type: ignore[union-attr, attr-defined]
            dec.set_tensor("pos", ov.Tensor(np.array([position], np.int64)))  # type: ignore[union-attr, attr-defined]
            dec.set_tensor("mask", ov.Tensor(mask))  # type: ignore[union-attr, attr-defined]
            for j in range(2 * LAYERS):
                dec.set_tensor(f"past_{'kv'[j % 2]}{j // 2}", ov.Tensor(past[j]))  # type: ignore[union-attr, attr-defined]
            dec.infer()  # type: ignore[union-attr, attr-defined]
            for j in range(2 * LAYERS):
                past[j][:, :, position] = dec.get_output_tensor(1 + j).data[:, :, 0]  # type: ignore[union-attr, attr-defined]
            mask[..., position] = 0
            return dec.get_output_tensor(0).data[0]  # type: ignore[union-attr, attr-defined]

        return step


def main(argv: list[str] | None = None) -> int:
    return prebuilt.main(config.CANARY_MODEL, argv)
