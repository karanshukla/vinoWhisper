"""Cohere Transcribe 2 Nano as a third speech model. No OpenVINO: the graphs are faked at
the infer request. The real decode was checked by hand on the NPU, CPU and GPU, 2026-12-29."""

import json
import sys
from types import ModuleType, SimpleNamespace

import numpy as np
import pytest

from vinowhisper import cohere, config, conformer, prebuilt, server
from vinowhisper.stitch import Stitcher

COHERE = config.PREBUILT_MODELS[config.COHERE_MODEL]
WORDS = ("▁good", "▁morning")


@pytest.fixture
def tokenizer(tmp_path):
    specials = [
        *cohere.PROMPT_HEAD[1:],
        "<|verbatim|>",
        "<|clean|>",
        *(f"<|{code}|>" for code in (*COHERE.languages, cohere.DETECT_LANGUAGE)),
    ]
    pieces = ["<unk>", "▁", "<pad>", "<|endoftext|>", *WORDS, *specials]
    path = tmp_path / "tokenizer.json"
    path.write_text(json.dumps({"model": {"vocab": {p: i for i, p in enumerate(pieces)}}}))
    return conformer.Detokenizer(path)


def transcriber(tokenizer, **choice):
    t = cohere.CohereTranscriber(**choice)
    t._tok = tokenizer
    return t


@pytest.mark.parametrize(
    ("language", "clean", "tail"),
    [
        ("en", False, ["<|verbatim|>", "<|en|>"]),
        ("en", True, ["<|clean|>", "<|en|>"]),
        ("auto", False, ["<|verbatim|>", "<|unklang|>"]),
    ],
)
def test_the_prompt_names_the_mode_and_language(tokenizer, language, clean, tail):
    prompt = transcriber(tokenizer, language=language).prompt(clean)
    assert [tokenizer.pieces[i] for i in prompt] == [*cohere.PROMPT_HEAD, *tail]


class _Request:
    """An infer request that remembers what each step was given."""

    def __init__(self, outputs):
        self.outputs, self.inputs, self.steps = outputs, {}, []

    def set_tensor(self, name, tensor):
        self.inputs[name] = tensor

    def get_tensor(self, name):
        return SimpleNamespace(data=self.outputs[name])

    def infer(self, inputs=None):
        self.steps.append({name: np.array(value) for name, value in self.inputs.items()})


class _Decoder(_Request):
    """Answers the prompt with WORDS, then ends."""

    def __init__(self, tokenizer, prompt_length):
        kv = np.ones((2 * cohere.LAYERS, 1, cohere.HEADS, 1, cohere.HEAD_DIM), np.float32)
        super().__init__({"new_kv": kv})
        self.answer = [*(tokenizer.id(word) for word in WORDS), conformer.EOS]
        self.prompt_length = prompt_length

    def infer(self, inputs=None):
        super().infer(inputs)
        logits = np.zeros((1, 1, 64), np.float32)
        said = len(self.steps) - self.prompt_length
        if said >= 0:
            logits[0, 0, self.answer[said]] = 1.0
        self.outputs["logits"] = logits


@pytest.fixture
def decoding(tokenizer, monkeypatch):
    openvino = ModuleType("openvino")
    openvino.Tensor = np.array
    monkeypatch.setitem(sys.modules, "openvino", openvino)
    t = transcriber(tokenizer)
    frames = cohere.ENCODED_FRAMES
    cross = (2 * cohere.LAYERS, 1, cohere.CROSS_HEADS, frames, cohere.HEAD_DIM)
    t._encoder = _Request(
        {"cross_kv": np.zeros(cross, np.float32), "enc_mask": np.ones((1, frames), np.int64)}
    )
    t._decoder = _Decoder(tokenizer, len(t.prompt()))
    t._pipeline = True
    return t


def test_a_window_decodes_to_its_words(decoding):
    said = []
    decoding._generate(np.full(16000, 0.1, np.float32), lambda piece: said.append(piece) or False)
    assert "".join(said) == "good morning"


def test_each_step_sees_only_the_tokens_before_it(decoding):
    decoding._generate(np.full(16000, 0.1, np.float32), lambda piece: False)
    for position, step in enumerate(decoding._decoder.steps):
        visible = step["self_mask"][0, 0, 0]
        assert step["position_ids"].item() == position
        assert visible[:position].all() and visible[conformer.CACHE_SLOTS]
        assert not visible[position : conformer.CACHE_SLOTS].any()
        assert step["past_kv"][:, :, :, :position].all()
        assert not step["past_kv"][:, :, :, position:].any()


def test_a_streamer_that_says_stop_ends_the_decode(decoding):
    said = []
    decoding._generate(np.full(16000, 0.1, np.float32), lambda piece: said.append(piece) or True)
    assert "".join(said) == "good"


def test_only_the_npu_runs_below_full_precision():
    t = cohere.CohereTranscriber()
    assert t._compile_options("NPU") == {}
    for kind in ("GPU", "CPU"):
        assert t._compile_options(kind) == {"INFERENCE_PRECISION_HINT": "f32"}


def test_it_detects_a_language_but_never_translates():
    config.check_language("auto", "transcribe", COHERE.name)
    config.check_language("ko", "transcribe", COHERE.name)
    with pytest.raises(ValueError, match="cannot translate.*whisper-small, canary-1b-v2"):
        config.check_language("fr", "translate", COHERE.name)


def test_a_model_flag_drops_a_saved_translate_it_cannot_do(monkeypatch, tmp_path):
    path = tmp_path / "language.json"
    config.save_language("fr", "translate", path)
    monkeypatch.setattr(config, "LANGUAGE_FILE", path)
    assert config.resolve_language(None, None, COHERE.name) == ("fr", "transcribe", COHERE.name)
    assert config.resolve_language(None, None, config.CANARY_MODEL)[1] == "translate"


def test_languages_captions_cannot_show_are_not_offered():
    assert not {"zh", "ja", "ar"} & set(config.languages(COHERE.name))
    stitcher = Stitcher()
    stitcher.push("很多人认为他们并非恐龙")
    assert stitcher.push("很多人认为他们并非恐龙因为他们有羽毛") == []


def test_every_device_shares_one_export():
    assert COHERE.repo("NPU") == COHERE.repo("CPU")
    assert COHERE.directories() == {config.model_dir("GPU", model=COHERE.name)}


def test_the_pin_covers_every_file():
    pinned = json.loads(prebuilt.pins_path(COHERE.name).read_text())["models"]
    assert set(pinned) == {COHERE.npu_repo}
    entry = pinned[COHERE.npu_repo]
    assert entry["base"].startswith(f"{COHERE.base_id}@")
    assert set(entry["files"]) == set(prebuilt.EXPORT_FILES)
    assert len(entry["revision"]) == 40


def test_a_missing_export_names_the_download(tmp_path):
    t = cohere.CohereTranscriber(model_dir=tmp_path, device="NPU")
    with pytest.raises(FileNotFoundError, match="vinowhisper-cohere model fetch"):
        t._check_export("NPU", tmp_path)


def test_the_server_can_load_every_model_it_offers():
    assert set(server.TRANSCRIBERS) == set(config.MODELS)
