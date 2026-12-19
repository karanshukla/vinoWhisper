"""Checks on the model export: complete, and not from a known-bad toolchain.

No OpenVINO here and none needed: the module is stdlib file checks plus a
regex over the rt_info block every OpenVINO IR carries, so a handful of files
in tmp_path is a faithful stand-in for a 1.5GB export.

Per-file digests of the export were dropped 2026-12-19: every OpenVINO bump
needed a re-export and re-pin on NPU hardware, and the digests were only
advisory across toolchains. The known_bad list is what caught a real failure.
"""

import tomllib
from pathlib import Path

import pytest

from vinowhisper import config, integrity

# A stripped IR tail: real exports put rt_info after several hundred KB of layers.
_RT_INFO = """\
	<rt_info>
		<info name="OpenVINO Runtime" value="{runtime}" />
		<Runtime_version value="{runtime}" />
		<conversion_parameters>
			<framework value="pytorch" />
		</conversion_parameters>
		<optimum>
			<optimum_intel_version value="{intel}" />
			<optimum_version value="{optimum}" />
			<pytorch_version value="2.13.0" />
			<transformers_version value="{transformers}" />
		</optimum>
	</rt_info>
</net>
"""

_FILES = (
    "openvino_encoder_model.xml",
    "openvino_encoder_model.bin",
    "openvino_decoder_with_past_model.xml",
    "openvino_decoder_with_past_model.bin",
    "generation_config.json",
)


def make_export(
    directory: Path,
    runtime: str = "2026.2.1-21919",
    intel: str = "2.0.0",
    optimum: str = "2.2.0",
    transformers: str = "5.0.0",
) -> Path:
    """An export directory shaped like optimum's: flat, .xml/.bin, plus JSON."""
    directory.mkdir(parents=True, exist_ok=True)
    graph = '<?xml version="1.0"?>\n<net name="Model0" version="11">\n' + "\t<layers/>\n" * 200
    tail = _RT_INFO.format(runtime=runtime, intel=intel, optimum=optimum, transformers=transformers)
    for stem in ("openvino_encoder_model", "openvino_decoder_with_past_model"):
        (directory / f"{stem}.xml").write_text(graph + tail, encoding="utf-8")
        (directory / f"{stem}.bin").write_bytes(b"weights")
    (directory / "generation_config.json").write_text('{"max_length": 448}', encoding="utf-8")
    return directory


def checks_for(variant: str = "npu", model_id: str = config.MODEL_ID, known_bad=()):
    """A check table for this model only, so tests never read the shipped file."""
    return {f"{model_id}/{variant}": integrity.ExportCheck(files=_FILES, known_bad=list(known_bad))}


# --- reading the toolchain out of the export -------------------------------


def test_the_toolchain_is_read_out_of_the_export_itself(tmp_path):
    directory = make_export(tmp_path / "npu", runtime="2026.3.1-22476", intel="2.1.0")
    found = integrity.read_toolchain(directory)
    assert found["OpenVINO Runtime"] == "2026.3.1-22476"
    assert found["optimum_intel_version"] == "2.1.0"
    assert found["transformers_version"] == "5.0.0"
    assert "Runtime_version" not in found


def test_an_export_with_no_readable_rt_info_reports_nothing(tmp_path):
    directory = tmp_path / "npu"
    directory.mkdir()
    (directory / "openvino_encoder_model.xml").write_text("<net/>", encoding="utf-8")
    assert integrity.read_toolchain(directory) == {}


def test_the_toolchain_merges_what_each_graph_knows(tmp_path):
    """optimum stamps the model graphs; openvino-tokenizers stamps the pair."""
    directory = make_export(tmp_path / "npu")
    (directory / "openvino_tokenizer.xml").write_text(
        '<net name="t">\n\t<rt_info>\n'
        '\t\t<info name="OpenVINO Runtime" value="2026.2.1-21919" />\n'
        '\t\t<tokenizers_version value="0.22.2" />\n'
        "\t</rt_info>\n</net>\n",
        encoding="utf-8",
    )
    found = integrity.read_toolchain(directory)
    assert found["optimum_intel_version"] == "2.0.0"
    assert found["tokenizers_version"] == "0.22.2"


def test_graphs_disagreeing_makes_the_toolchain_unknown(tmp_path):
    """Two graphs from different toolchains are not one export; claim nothing."""
    directory = make_export(tmp_path / "npu")
    graph = directory / "openvino_encoder_model.xml"
    graph.write_text(
        graph.read_text(encoding="utf-8").replace('value="2.0.0"', 'value="9.9.9"'),
        encoding="utf-8",
    )
    assert integrity.read_toolchain(directory) == {}


# --- verify ------------------------------------------------------------------


def test_a_complete_export_from_a_good_toolchain_is_ok(tmp_path):
    result = integrity.verify(make_export(tmp_path / "npu"), "npu", checks=checks_for())
    assert result.status == integrity.OK
    assert not result.severe
    assert result.summary() == (
        "export complete, toolchain openvino 2026.2.1, optimum-intel 2.0.0, transformers 5.0.0"
    )


def test_characterization_an_export_nothing_describes_is_unchecked_not_failed(tmp_path):
    """characterization: no entry is not a failure, on purpose.

    Failing hard on an unrecognised (model, variant) would make `--model
    openai/whisper-base.en`, the multilingual model and the stateful export
    unusable. If this goes red because UNCHECKED became severe, the question is
    whether every export without an entry was meant to stop working.
    """
    result = integrity.verify(make_export(tmp_path / "npu"), "npu", checks={})
    assert result.status == integrity.UNCHECKED
    assert not result.severe
    assert integrity.UNCHECKED not in integrity.SEVERE


def test_a_missing_expected_file_is_a_partial_export(tmp_path):
    """An export stopped partway leaves some files; it must not load."""
    directory = make_export(tmp_path / "npu")
    (directory / "openvino_decoder_with_past_model.bin").unlink()

    result = integrity.verify(directory, "npu", checks=checks_for())
    assert result.status == integrity.INCOMPLETE
    assert result.severe
    assert result.missing == ("openvino_decoder_with_past_model.bin",)


def test_extra_files_are_fine(tmp_path):
    directory = make_export(tmp_path / "npu")
    (directory / "notes.txt").write_text("mine", encoding="utf-8")
    assert integrity.verify(directory, "npu", checks=checks_for()).status == integrity.OK


def test_an_unreadable_toolchain_is_unchecked_not_ok(tmp_path):
    """No rt_info means known_bad could not run, so do not claim the export is fine."""
    directory = make_export(tmp_path / "npu")
    for path in directory.glob("*.xml"):
        path.write_text("<net/>", encoding="utf-8")
    result = integrity.verify(directory, "npu", checks=checks_for(known_bad=_BAD))
    assert result.status == integrity.UNCHECKED
    assert "could not run" in result.summary()


# --- toolchains measured to produce a broken export ------------------------

_BAD = [{"match": {"optimum_intel_version": "2.1.0"}, "reason": "cache_position"}]


def test_a_known_bad_export_toolchain_is_severe(tmp_path):
    """The case this exists for: the files are all there, the toolchain is broken.

    Measured 2026-09-04: transformers >= 5.4 exports a graph the NPU static
    pipeline compiles and then cannot run (`Port for tensor name
    cache_position was not found`).
    """
    directory = make_export(tmp_path / "npu", intel="2.1.0")
    result = integrity.verify(directory, "npu", checks=checks_for(known_bad=_BAD))
    assert result.status == integrity.KNOWN_BAD
    assert result.severe
    assert "cache_position" in result.summary()


def test_a_partial_export_is_reported_before_a_known_bad_toolchain(tmp_path):
    """Re-exporting fixes a partial export; it is the cheaper thing to say first."""
    directory = make_export(tmp_path / "npu", intel="2.1.0")
    (directory / "generation_config.json").unlink()
    result = integrity.verify(directory, "npu", checks=checks_for(known_bad=_BAD))
    assert result.status == integrity.INCOMPLETE


def test_a_partial_toolchain_overlap_does_not_fire(tmp_path):
    """Every key in `match` has to agree, or a shared minor version alarms."""
    directory = make_export(tmp_path / "npu", intel="2.1.0")
    bad = [{"match": {"optimum_intel_version": "2.1.0", "transformers_version": "5.5.4"}}]
    assert integrity.verify(directory, "npu", checks=checks_for(known_bad=bad)).status == (
        integrity.OK
    )


def test_a_version_floor_covers_everything_from_that_release_on():
    """`at_least`, for a regression with no known upper bound."""
    check = integrity.ExportCheck(
        known_bad=[{"at_least": {"transformers_version": "5.4.0"}, "reason": "cache_position"}]
    )
    assert not check.bad_toolchain({"transformers_version": "5.3.0"})
    assert check.bad_toolchain({"transformers_version": "5.4.0"})
    assert check.bad_toolchain({"transformers_version": "5.16.1"})


def test_a_floor_on_a_version_the_export_does_not_report_never_fires():
    """An unreadable rt_info is unknown, and unknown is not an accusation."""
    check = integrity.ExportCheck(known_bad=[{"at_least": {"transformers_version": "5.4.0"}}])
    assert not check.bad_toolchain({})
    assert not check.bad_toolchain({"optimum_version": "2.3.0"})


def test_an_empty_rule_never_fires():
    assert not integrity.ExportCheck(known_bad=[{"reason": "nothing to match"}]).bad_toolchain(
        {"transformers_version": "5.5.4"}
    )


def test_exact_versions_and_a_floor_both_have_to_hold():
    check = integrity.ExportCheck(
        known_bad=[
            {
                "match": {"optimum_intel_version": "2.1.0"},
                "at_least": {"transformers_version": "5.4.0"},
            }
        ]
    )
    assert check.bad_toolchain({"optimum_intel_version": "2.1.0", "transformers_version": "5.5.4"})
    assert not check.bad_toolchain(
        {"optimum_intel_version": "2.0.0", "transformers_version": "5.5.4"}
    )
    assert not check.bad_toolchain(
        {"optimum_intel_version": "2.1.0", "transformers_version": "5.3.0"}
    )


@pytest.mark.parametrize(
    "version, floor, expected",
    [
        ("5.4.0", "5.4.0", True),
        ("5.5.4", "5.4.0", True),
        ("5.16.1", "5.4.0", True),  # 16 > 4, not "1.6"
        ("5.3.0", "5.4.0", False),
        ("2026.3.1-22476-759c5a6ab8c-releases/2026/3", "2026.3.0", True),
        (None, "5.4.0", False),
    ],
)
def test_version_comparison_is_numeric_and_ignores_the_build_suffix(version, floor, expected):
    assert integrity._at_least(version, floor) is expected


@pytest.mark.parametrize("status", integrity.SEVERE)
def test_every_severe_status_prints_the_export_command(tmp_path, status):
    result = integrity.Verification(
        status=status,
        model_id=config.MODEL_ID,
        variant="npu",
        directory=tmp_path,
        missing=("openvino_encoder_model.bin",),
        known_bad_reason="cache_position",
    )
    assert config.export_command("npu") in "\n".join(result.lines())


# --- the shipped file ----------------------------------------------------------


def _shipped_npu() -> integrity.ExportCheck:
    return integrity.load_checks()[f"{config.MODEL_ID}/npu"]


def test_the_shipped_checks_name_the_transformers_release_that_breaks_the_export():
    """Regression guard on the finding, not just on the mechanism.

    Bisected on hardware 2026-09-04, everything else held fixed: transformers
    5.0.0, 5.2.0 and 5.3.0 build and decode on the NPU; 5.4.0 and 5.5.4 fail
    identically at `generate()`.
    """
    check = _shipped_npu()
    assert not check.bad_toolchain({"transformers_version": "5.3.0"})
    assert "cache_position" in check.bad_toolchain({"transformers_version": "5.4.0"})
    assert check.bad_toolchain({"transformers_version": "5.5.4"})


def test_the_shipped_npu_entry_lists_the_graphs_and_weights():
    """An empty list would let a partial export through."""
    files = set(_shipped_npu().files)
    for stem in ("encoder_model", "decoder_model", "decoder_with_past_model"):
        assert {f"openvino_{stem}.xml", f"openvino_{stem}.bin"} <= files


def test_a_missing_checks_file_degrades_to_unchecked(tmp_path):
    """A wheel built without the data file must not break every export."""
    assert integrity.load_checks(tmp_path / "absent.json") == {}


def test_a_corrupt_checks_file_degrades_to_unchecked(tmp_path):
    path = tmp_path / "export_checks.json"
    path.write_text("{ not json", encoding="utf-8")
    assert integrity.load_checks(path) == {}


def test_the_checks_file_is_declared_as_package_data():
    """load_checks() swallows a missing file, so a packaging slip is silent."""
    config_text = Path("pyproject.toml").read_bytes()
    package_data = tomllib.loads(config_text.decode())["tool"]["setuptools"]["package-data"]
    assert integrity.CHECKS_PATH.name in package_data["vinowhisper"]
    assert integrity.CHECKS_PATH.is_file()


# What uv.lock calls each package the export records, by its rt_info key.
_LOCKED_AS = {
    "openvino_version": "openvino",
    "openvino_tokenizers_version": "openvino-tokenizers",
    "optimum_intel_version": "optimum-intel",
    "optimum_version": "optimum",
    "transformers_version": "transformers",
    "pytorch_version": "torch",
    "tokenizers_version": "tokenizers",
}


def test_the_locked_export_toolchain_is_not_known_bad():
    """A lock bump onto a known-bad toolchain fails here, not on a user's NPU.

    The export extra keeps transformers below 5.4; this is what notices if
    that bound is loosened.
    """
    lock = tomllib.loads((Path(__file__).resolve().parent.parent / "uv.lock").read_text("utf-8"))
    locked = {package["name"]: package["version"] for package in lock["package"]}
    toolchain = {key: locked[name] for key, name in _LOCKED_AS.items() if name in locked}
    assert "transformers_version" in toolchain
    assert _shipped_npu().bad_toolchain(toolchain) == ""
