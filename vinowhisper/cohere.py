from pathlib import Path

import numpy as np

from . import config, prebuilt
from .conformer import CACHE_SLOTS, FRAMES, N_MELS, ConformerTranscriber, Step, features

LAYERS = 4
HEADS = 4
CROSS_HEADS = 8
HEAD_DIM = 128
SUBSAMPLING = 8
ENCODED_FRAMES = (FRAMES - 1) // SUBSAMPLING + 1
PROMPT_HEAD = ("\u2581", "<|startofcontext|>", "<|startoftranscript|>", "<|pnc|>")
DETECT_LANGUAGE = "unklang"

# The export takes any length; the NPU needs one.
_SHAPES = {
    "encoder.xml": {"input_features": [1, FRAMES, N_MELS], "attention_mask": [1, FRAMES]},
    "decoder.xml": {
        "input_ids": [1, 1],
        "position_ids": [1, 1],
        "self_mask": [1, 1, 1, CACHE_SLOTS + 1],
        "past_kv": [2 * LAYERS, 1, HEADS, CACHE_SLOTS, HEAD_DIM],
        "cross_kv": [2 * LAYERS, 1, CROSS_HEADS, ENCODED_FRAMES, HEAD_DIM],
        "cross_mask": [1, 1, 1, ENCODED_FRAMES],
    },
}


class CohereTranscriber(ConformerTranscriber):
    model = config.COHERE_MODEL

    def _compile_options(self, kind: str) -> dict[str, str]:
        # At f16 the Xe3 iGPU fails on the encoder's last Concat (OpenVINO 2026.5.1, 2026-12-29).
        return {} if kind == "NPU" else {"INFERENCE_PRECISION_HINT": "f32"}

    def _graph(self, core: object, path: Path) -> object:
        graph = core.read_model(str(path))  # type: ignore[attr-defined]
        graph.reshape(_SHAPES[path.name])
        return graph

    def _prompt_pieces(self, clean: bool) -> tuple[str, ...]:
        auto = self.language == config.AUTO_LANGUAGE
        language = DETECT_LANGUAGE if auto else self.language
        mode = "clean" if clean else "verbatim"
        return (*PROMPT_HEAD, f"<|{mode}|>", f"<|{language}|>")

    def _listen(self, samples: np.ndarray) -> Step:
        import openvino as ov

        enc, dec = self._encoder, self._decoder
        feats, mask = features(samples)
        enc.infer({"input_features": feats, "attention_mask": mask})  # type: ignore[union-attr, attr-defined]
        cross = enc.get_tensor("cross_kv").data.copy()  # type: ignore[union-attr, attr-defined]
        heard = enc.get_tensor("enc_mask").data.astype(bool)[:, None, None, :]  # type: ignore[union-attr, attr-defined]
        dec.set_tensor("cross_kv", ov.Tensor(cross))  # type: ignore[union-attr, attr-defined]
        dec.set_tensor("cross_mask", ov.Tensor(np.ascontiguousarray(heard)))  # type: ignore[union-attr, attr-defined]

        past = np.zeros((2 * LAYERS, 1, HEADS, CACHE_SLOTS, HEAD_DIM), np.float32)
        visible = np.zeros((1, 1, 1, CACHE_SLOTS + 1), bool)
        visible[..., CACHE_SLOTS] = True

        def step(token: int, position: int) -> np.ndarray:
            dec.set_tensor("input_ids", ov.Tensor(np.array([[token]], np.int64)))  # type: ignore[union-attr, attr-defined]
            dec.set_tensor("position_ids", ov.Tensor(np.array([[position]], np.int64)))  # type: ignore[union-attr, attr-defined]
            dec.set_tensor("self_mask", ov.Tensor(visible))  # type: ignore[union-attr, attr-defined]
            dec.set_tensor("past_kv", ov.Tensor(past))  # type: ignore[union-attr, attr-defined]
            dec.infer()  # type: ignore[union-attr, attr-defined]
            past[:, :, :, position] = dec.get_tensor("new_kv").data[:, :, :, 0]  # type: ignore[union-attr, attr-defined]
            visible[..., position] = True
            return dec.get_tensor("logits").data[0, -1]  # type: ignore[union-attr, attr-defined]

        return step


def main(argv: list[str] | None = None) -> int:
    return prebuilt.main(config.COHERE_MODEL, argv)
