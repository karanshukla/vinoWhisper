"""Telling voices apart in an imported file (#235): the pins, the grouping and the turns.
A fake openvino stands in for both models; what they hear is only checked by hand."""

import hashlib
import json
import sys
from types import ModuleType

import numpy as np
import pytest

from tests import pcm
from tests.test_vad import BLOB, Session
from vinowhisper import speakers

RATE = speakers.RATE


def voice(*direction: float) -> np.ndarray:
    vector = np.array(direction, dtype=np.float32)
    return vector / np.linalg.norm(vector)


ANN, BOB = voice(1, 0, 0), voice(0, 1, 0)


def test_the_packaged_pins_name_two_files_at_commits():
    pins = speakers.pinned()
    assert set(pins) == {"segmentation", "voice"}
    assert all(len(pin.revision) == 40 and len(pin.sha256) == 1 for pin in pins.values())


@pytest.fixture
def pins(monkeypatch, tmp_path):
    entry = {
        "repo": "a/b",
        "revision": "abc123",
        "file": "m.onnx",
        "sha256": hashlib.sha256(BLOB).hexdigest(),
        "size": len(BLOB),
    }
    path = tmp_path / "speaker_models.json"
    path.write_text(json.dumps({"models": {"segmentation": entry, "voice": entry}}))
    monkeypatch.setattr(speakers, "PINS_PATH", path)
    return tmp_path / "models"


def test_both_models_are_downloaded_once(pins):
    session = Session()
    paths = speakers.model_paths(pins, session=session)
    assert {role: path.read_bytes() for role, path in paths.items()} == {
        "segmentation": BLOB,
        "voice": BLOB,
    }
    assert session.urls == ["https://huggingface.co/a/b/resolve/abc123/m.onnx"] * 2
    assert speakers.model_paths(pins, session=Session(fails=True)) == paths


def test_offline_or_tampered_models_are_a_speaker_error(pins):
    with pytest.raises(speakers.SpeakerError, match="offline"):
        speakers.model_paths(pins, session=Session(fails=True))
    with pytest.raises(speakers.SpeakerError, match="sha256"):
        speakers.model_paths(pins, session=Session(body=b"tampered"))


def test_without_the_models_the_import_goes_on_and_says_why(monkeypatch):
    def missing():
        raise speakers.SpeakerError("could not fetch the speaker models (offline)")

    monkeypatch.setattr(speakers, "model_paths", missing)
    said = []
    assert speakers.finder(said.append) is None
    assert said == ["could not fetch the speaker models (offline); speakers are not labelled"]


def test_voices_alike_are_one_speaker_and_unlike_are_two():
    voices = np.stack([ANN, BOB, voice(1, 0.1, 0), voice(0.1, 1, 0)])
    labels = speakers.cluster(voices, np.array([0, 1, 2, 3]), 0.6)
    assert labels[0] == labels[2] != labels[1] == labels[3]


def test_two_voices_of_one_window_are_never_one_speaker():
    labels = speakers.cluster(np.stack([ANN, ANN]), np.array([0, 0]), 0.6)
    assert labels[0] != labels[1]
    labels = speakers.cluster(np.stack([ANN, ANN]), np.array([0, 1]), 0.6)
    assert labels[0] == labels[1]


def test_clustering_agrees_with_the_plain_average_linkage_it_speeds_up():
    rng = np.random.default_rng(235)
    centres = rng.normal(size=(4, 16))
    voices = centres[rng.integers(4, size=60)] + 0.6 * rng.normal(size=(60, 16))
    voices /= np.linalg.norm(voices, axis=1, keepdims=True)
    windows = np.arange(60) // 2
    groups = [[index] for index in range(60)]
    distance = 1 - voices @ voices.T
    distance[windows[:, None] == windows] = speakers._NEVER_MERGE
    while len(groups) > 1:
        gaps = {
            (a, b): distance[np.ix_(groups[a], groups[b])].mean()
            for a in range(len(groups))
            for b in range(a + 1, len(groups))
        }
        (a, b), gap = min(gaps.items(), key=lambda item: item[1])
        if gap > 0.6:
            break
        groups[a] += groups.pop(b)
    labels = speakers.cluster(voices, windows, 0.6)
    found = {frozenset(np.flatnonzero(labels == label).tolist()) for label in set(labels)}
    assert found == {frozenset(group) for group in groups}


def test_a_voice_heard_too_little_joins_the_nearest_speaker():
    voices = np.stack([ANN, BOB, voice(0.2, 1, 0.8)])
    labels = speakers.fold_small(np.array([0, 1, 2]), voices, np.array([100.0, 100.0, 9.0]))
    assert labels.tolist() == [0, 1, 1]
    labels = speakers.fold_small(np.array([0, 1, 2]), voices, np.array([100.0, 100.0, 10.0]))
    assert labels.tolist() == [0, 1, 2]


def test_in_a_short_clip_a_few_seconds_make_a_speaker():
    labels = speakers.fold_small(np.array([0, 1]), np.stack([ANN, BOB]), np.array([5.0, 5.0]))
    assert labels.tolist() == [0, 1]


def talk(*runs: tuple[int, int | None]) -> np.ndarray:
    rows = [np.eye(3)[who] if who is not None else np.zeros(3) for n, who in runs for _ in range(n)]
    return np.array(rows, dtype=np.float32)


def starts(talking: np.ndarray, levels: np.ndarray | None = None) -> list[tuple[float, int]]:
    level = np.ones(len(talking)) if levels is None else levels
    return [(round(t.start_s, 1), t.speaker) for t in speakers.turns(talking, level)]


def test_an_interjection_is_left_with_whoever_holds_the_floor():
    just_under = talk((30, 0), (9, 1), (30, 0))
    assert starts(just_under) == [(0.0, 0)]
    long_enough = talk((30, 0), (10, 1), (30, 0))
    assert [who for _, who in starts(long_enough)] == [0, 1, 0]


def test_a_turn_starts_at_the_quietest_moment_near_the_change():
    levels = np.ones(60)
    levels[32] = 0.0
    assert starts(talk((30, 0), (30, 1)), levels) == [(0.0, 0), (3.2, 1)]
    levels = np.ones(60)
    levels[34] = 0.0
    assert starts(talk((30, 0), (30, 1)), levels)[1][0] < 3.4


def test_a_clip_of_nothing_but_short_words_has_one_speaker():
    assert starts(talk((5, 0), (8, 1), (5, 0))) == [(0.0, 1)]


def test_silence_alone_has_no_turns():
    assert starts(talk((30, None))) == []


@pytest.fixture
def runtime(monkeypatch):
    """Each window is Ann for its loud half and Bob for its quiet one."""
    windows: list[np.ndarray] = []

    class Core:
        def compile_model(self, path, device, options):
            assert device == "CPU"
            return self.segment if "segmentation" in path else self.embed

        def segment(self, batch):
            samples = batch[0, 0]
            windows.append(samples)
            middles = 495 + np.arange(589) * 270
            peaks = np.array([np.abs(samples[m - 100 : m + 100]).max() for m in middles])
            scores = np.zeros((1, 589, 7))
            scores[0, np.arange(589), np.select([peaks > 0.2, peaks > 0.02], [1, 2], 0)] = 1
            return [scores]

        def embed(self, features):
            loud = np.abs(windows[-1]).max() > 0.2 and not self.told
            self.told = loud
            return [(ANN if loud else BOB)[None]]

        told = False

    openvino = ModuleType("openvino")
    openvino.Core = Core
    monkeypatch.setitem(sys.modules, "openvino", openvino)
    return windows


def found_in(samples: np.ndarray, tmp_path) -> list[speakers.Turn]:
    finder = speakers.SpeakerFinder(
        {"segmentation": tmp_path / "segmentation", "voice": tmp_path / "voice"}
    )
    for chunk in pcm.chunks(samples, speakers.GRID_SAMPLES):
        finder.add(chunk)
    return finder.finish()


def test_a_clip_shorter_than_a_window_is_still_heard(runtime, tmp_path):
    clip = np.concatenate([pcm.sine(200.0, 4.0, 0.5), pcm.sine(200.0, 4.0, 0.1)])
    found = found_in(clip, tmp_path)
    assert [window.size for window in runtime] == [speakers.WINDOW_SAMPLES]
    assert len(found) == 2
    assert found[1].start_s == pytest.approx(4.0, abs=0.35)


def test_windows_overlap_by_half_and_reach_the_end(runtime, tmp_path):
    found_in(pcm.sine(200.0, 23.0, 0.5), tmp_path)
    assert len(runtime) == 4
    runtime.clear()
    found_in(pcm.sine(200.0, 20.0, 0.5), tmp_path)
    assert len(runtime) == 3


def test_an_empty_file_has_no_turns(runtime, tmp_path):
    assert found_in(np.zeros(0, dtype=np.float32), tmp_path) == []
