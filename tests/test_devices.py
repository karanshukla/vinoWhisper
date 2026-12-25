"""Device selection and the fallback policy.

`available()` needs OpenVINO, so every test here passes an inventory in. That
is also the honest split: selection is policy and is testable; enumeration is
a driver question and isn't.
"""

import os

import pytest

from vinowhisper import devices, distro, failures


def test_kind_strips_the_instance_suffix():
    assert devices.kind_of("GPU.1") == "GPU"
    assert devices.kind_of("npu") == "NPU"


def test_npu_wins_when_present(inventory):
    selection = devices.select("auto", inventory("CPU", "GPU", "NPU"))
    assert selection.device.kind == "NPU"
    assert not selection.degraded
    assert selection.warnings == ()


def test_gpu_is_preferred_over_cpu(inventory):
    selection = devices.select("auto", inventory("CPU", "GPU"))
    assert selection.device.kind == "GPU"
    assert selection.degraded
    assert any("not the NPU" in warning for warning in selection.warnings)


def test_cpu_fallback_is_loud(inventory):
    selection = devices.select("auto", inventory("CPU"))
    assert selection.device.kind == "CPU"
    assert selection.degraded
    joined = " ".join(selection.warnings)
    assert "CPU" in joined
    assert "vinowhisper-doctor" in joined


def test_none_and_auto_mean_the_same_thing(inventory):
    devices_list = inventory("CPU", "NPU")
    assert devices.select(None, devices_list).device == devices.select("auto", devices_list).device


def test_a_picked_device_that_is_absent_falls_back_and_says_so(inventory):
    selection = devices.select("NPU", inventory("CPU", "GPU"))
    assert selection.device.name == "GPU"
    assert selection.requested == "NPU"
    assert selection.warnings[0] == (
        "You picked NPU, but it is not available (have: CPU, GPU). Running on GPU instead."
    )


def test_a_picked_device_never_falls_back_to_one_before_it(inventory):
    assert devices.select("GPU", inventory("NPU", "CPU")).device.name == "CPU"
    with pytest.raises(devices.DeviceError, match="nothing after it"):
        devices.select("CPU", inventory("NPU", "GPU"))


def test_a_picked_device_that_failed_this_run_gives_way_to_the_next(inventory):
    tried = marked("NPU")
    selection = devices.select("NPU", inventory("NPU", "GPU", "CPU"), tried=tried)
    assert selection.device.name == "GPU"
    assert "NPU failed to load (compile failed). Running on GPU instead." in selection.warnings[0]


def test_a_fallback_skips_a_marked_device_but_the_pick_does_not(inventory):
    found = inventory("NPU", "GPU", "CPU")
    failed = marked("GPU")
    assert devices.select("GPU", found, failed=failed).device.name == "GPU"
    selection = devices.select("NPU", found, failed=failed, tried=marked("NPU"))
    assert selection.device.name == "CPU"
    assert any("Skipping it" in warning for warning in selection.warnings)


@pytest.mark.parametrize("name", ["TPU", "NPU1", "GPU.x"])
def test_a_name_that_is_no_device_is_an_error(inventory, name):
    with pytest.raises(devices.DeviceError, match="not available"):
        devices.select(name, inventory("NPU", "GPU", "CPU"))


def test_an_absent_gpu_index_falls_back_to_the_cpu(inventory):
    assert devices.select("GPU.3", inventory("NPU", "GPU.0", "CPU")).device.name == "CPU"


def test_an_explicit_device_can_be_a_full_name(inventory):
    devices_list = [devices.Device(name="GPU.1", kind="GPU", full_name="Arc")]
    assert devices.select("gpu.1", devices_list).device.name == "GPU.1"


def test_an_empty_inventory_is_an_error_not_a_cpu_fallback():
    with pytest.raises(devices.DeviceError):
        devices.select("auto", [])


def test_an_unknown_device_kind_is_taken_but_flagged():
    exotic = [devices.Device(name="MYRIAD", kind="MYRIAD", full_name="")]
    selection = devices.select("auto", exotic)
    assert selection.device.name == "MYRIAD"
    assert selection.degraded
    assert any("tested" in warning for warning in selection.warnings)


def test_preflight_reports_a_missing_accel_node(monkeypatch):
    monkeypatch.setattr(devices, "accel_nodes", lambda: [])
    monkeypatch.setattr(devices, "_module_loaded", lambda name: False)
    notes = devices.npu_preflight()
    assert notes[0].ok is False
    assert "/dev/accel" in notes[0].detail
    assert any("modprobe" in note.detail for note in notes)


def test_preflight_reports_a_permission_problem(monkeypatch, tmp_path):
    node = tmp_path / "accel0"
    node.write_text("")
    node.chmod(0o000)
    monkeypatch.setattr(devices, "accel_nodes", lambda: [node])
    notes = devices.npu_preflight()
    assert notes[0].ok is True
    # As root the check passes, so the hint is only asserted when it fails.
    permission = notes[1]
    assert permission.label == "device permissions"
    if permission.ok is False:
        assert "render" in permission.detail


def test_fedora_atomic_gets_the_group_copy_before_usermod(monkeypatch, tmp_path):
    node = tmp_path / "accel0"
    node.write_text("")
    monkeypatch.setattr(devices, "accel_nodes", lambda: [node])
    monkeypatch.setattr(devices.os, "access", lambda path, mode: False)
    atomic = distro.Distro(
        id="fedora", name="Kinoite", version="45", family="fedora", image="ostree"
    )
    detail = devices.npu_preflight(atomic)[1].detail
    assert "/usr/lib/group" in detail and "/etc/group" in detail and "usermod" in detail
    plain = distro.Distro(id="fedora", name="Fedora", version="45", family="fedora")
    assert "/usr/lib/group" not in devices.npu_preflight(plain)[1].detail


def test_missing_npu_help_ends_with_the_distro_remediation(monkeypatch):
    monkeypatch.setattr(devices, "accel_nodes", lambda: [])
    monkeypatch.setattr(devices, "_module_loaded", lambda name: None)
    lines = devices.npu_missing_help()
    assert lines
    assert any("linux-npu-driver" in line for line in lines)


def fake_lib(path, marker: str = "") -> None:
    """A stand-in .so: real enough for the marker scan, 200 bytes rather than 127MB."""
    path.write_bytes(b"\x7fELF" + b"\x00" * 64 + marker.encode() + b"\x00" * 64)


# What `strings` found in each driver, 2026-09-28.
DRIVER_1_35 = "npu-linux-driver-ci-1.35.0.20260722\0libopenvino_intel_npu_compiler_l\0libnpu_driver_compiler.so"
DRIVER_1_32 = "npu-linux-driver-ci-1.32.0.20260402\0libnpu_driver_compiler.so"


COMPILER_BUILD = "2026.3.0-22159-4089686065a-0722.205447"


def backend(libdir, version: str, marker: str = "") -> None:
    fake_lib(libdir / f"libze_intel_npu.so.{version}", marker)
    (libdir / "libze_intel_npu.so.1").symlink_to(f"libze_intel_npu.so.{version}")


@pytest.fixture
def libdir(monkeypatch, tmp_path):
    monkeypatch.setattr(devices, "library_dirs", lambda: [tmp_path])
    return tmp_path


def labelled(notes, label):
    return next(note for note in notes if note.label == label)


def test_userspace_reports_both_libraries_and_their_versions(libdir):
    backend(libdir, "1.35.0", DRIVER_1_35)
    fake_lib(libdir / devices.COMPILER_LIB)
    fake_lib(libdir / devices.COMPILER_LOADER, COMPILER_BUILD)

    notes = devices.npu_userspace()
    level_zero = labelled(notes, "level-zero NPU backend")
    assert level_zero.ok is True
    assert "1.35.0.20260722" in level_zero.detail

    compiler = labelled(notes, "NPU compiler")
    assert compiler.ok is True
    assert "2026.3.0-22159-4089686065a" in compiler.detail


def test_the_compiler_version_drops_build_metadata_past_the_git_hash(libdir):
    backend(libdir, "1.35.0", DRIVER_1_35)
    fake_lib(libdir / devices.COMPILER_LIB)
    fake_lib(libdir / devices.COMPILER_LOADER, COMPILER_BUILD)

    detail = labelled(devices.npu_userspace(), "NPU compiler").detail
    assert "OpenVINO 2026.3.0-22159-4089686065a)" in detail


def missing_compiler(libdir) -> devices.Note:
    backend(libdir, "1.35.0", DRIVER_1_35)
    return labelled(devices.npu_userspace(), "NPU compiler")


def test_a_missing_compiler_is_a_failure_carrying_the_extraction_steps(libdir):
    compiler = missing_compiler(libdir)
    assert compiler.ok is False
    assert "dpkg-deb" in compiler.detail
    assert "linux-npu-driver/releases" in compiler.detail


def test_a_missing_compiler_warns_that_the_npu_still_enumerates(libdir):
    assert "still enumerates" in missing_compiler(libdir).detail


def test_a_missing_compiler_offers_ovfetch_before_the_hand_steps(libdir):
    detail = missing_compiler(libdir).detail
    assert detail.index("ovfetch npu install") < detail.index("dpkg-deb")


def test_the_ovfetch_prefix_is_searched_first_once_it_holds_a_preload_list(monkeypatch, tmp_path):
    """Its libraries are what vinowhisper loads, ahead of the system's."""
    prefix = tmp_path / "ovfetch-npu"
    prefix.mkdir()
    monkeypatch.setattr(devices, "OVFETCH_NPU_PREFIX", prefix)
    monkeypatch.setattr(devices.os, "environ", {"LD_LIBRARY_PATH": str(tmp_path)})
    assert devices.ovfetch_npu_prefix() is None
    assert devices.library_dirs()[0] == tmp_path

    (prefix / devices.OVFETCH_PRELOAD_LIST).write_text("x\n", encoding="utf-8")
    assert devices.ovfetch_npu_prefix() == prefix
    assert devices.library_dirs()[:2] == [prefix, tmp_path]


def test_driver_1_32_is_satisfied_by_its_own_compiler(libdir):
    backend(libdir, "1.32.0", DRIVER_1_32)
    fake_lib(libdir / devices.LEGACY_COMPILER_LIB, "2026.0.0-20965-abcdef01234")

    compiler = labelled(devices.npu_userspace(), "NPU compiler")
    assert compiler.ok is True
    assert devices.LEGACY_COMPILER_LIB in compiler.detail


def test_characterization_driver_1_32_is_not_satisfied_by_the_newer_compiler(libdir):
    """characterization: Fedora's 1.32.0 rpm next to a hand-installed 1.35 compiler.

    The newer compiler is on the path and the check still fails, because 1.32.0
    only ever dlopen()s libnpu_driver_compiler.so. Measured 2026-09-28: that
    exact setup fails every compile with ZE_RESULT_ERROR_UNSUPPORTED_FEATURE,
    on every OpenVINO from 2025.4 to 2026.4, which is what was once mistaken for
    a driver/OpenVINO version ceiling. Accepting any compiler here would pass it.
    """
    backend(libdir, "1.32.0", DRIVER_1_32)
    fake_lib(libdir / devices.COMPILER_LIB)
    fake_lib(libdir / devices.COMPILER_LOADER)

    compiler = labelled(devices.npu_userspace(), "NPU compiler")
    assert compiler.ok is False
    assert devices.LEGACY_COMPILER_LIB in compiler.detail
    assert "UNSUPPORTED_FEATURE" in compiler.detail


def test_the_loader_without_the_compiler_it_loads_is_a_failure(libdir):
    backend(libdir, "1.35.0", DRIVER_1_35)
    fake_lib(libdir / devices.COMPILER_LOADER)

    assert labelled(devices.npu_userspace(), "NPU compiler").ok is False


def test_a_driver_naming_no_known_compiler_is_unknown_not_ok(libdir):
    backend(libdir, "1.99.0")
    fake_lib(libdir / devices.COMPILER_LIB)
    fake_lib(libdir / devices.COMPILER_LOADER)

    assert labelled(devices.npu_userspace(), "NPU compiler").ok is None


def test_a_reverted_soname_symlink_is_caught_and_named(libdir):
    """What `dnf reinstall intel-npu-driver` does to a hand-installed backend."""
    fake_lib(libdir / "libze_intel_npu.so.1.32.0")
    fake_lib(libdir / "libze_intel_npu.so.1.35.0")
    (libdir / "libze_intel_npu.so.1").symlink_to("libze_intel_npu.so.1.32.0")
    fake_lib(libdir / devices.COMPILER_LIB)
    fake_lib(libdir / devices.COMPILER_LOADER)

    version = labelled(devices.npu_userspace(), "level-zero version")
    assert version.ok is False
    assert "libze_intel_npu.so.1.35.0" in version.detail
    assert "ln -sf" in version.detail


def test_the_newest_backend_being_selected_raises_nothing(libdir):
    """The same two files, with the symlink the right way round: no warning."""
    fake_lib(libdir / "libze_intel_npu.so.1.32.0")
    backend(libdir, "1.35.0")
    fake_lib(libdir / devices.COMPILER_LIB)
    fake_lib(libdir / devices.COMPILER_LOADER)

    assert all(note.label != "level-zero version" for note in devices.npu_userspace())


def test_a_missing_level_zero_backend_says_the_device_will_not_enumerate(libdir):
    backend = labelled(devices.npu_userspace(), "level-zero NPU backend")
    assert backend.ok is False
    assert "will not enumerate" in backend.detail


def test_library_dirs_puts_ld_library_path_first(monkeypatch, tmp_path):
    """A vendored toolkit sourced through setupvars.sh has to win over /usr/lib64."""
    vendored = tmp_path / "opt" / "openvino" / "lib"
    vendored.mkdir(parents=True)
    monkeypatch.setenv("LD_LIBRARY_PATH", f"{vendored}{os.pathsep}/does/not/exist")

    dirs = devices.library_dirs()
    assert dirs[0] == vendored
    assert all(directory.is_dir() for directory in dirs)


def marked(*names: str) -> dict[str, failures.Failure]:
    return {
        name: failures.Failure(name, "2026-09-16T17:00:00+00:00", "compile failed")
        for name in names
    }


def test_auto_skips_a_marked_device_and_says_so_first(inventory):
    selection = devices.select("auto", inventory("NPU", "GPU", "CPU"), failed=marked("NPU"))
    assert selection.device.kind == "GPU"
    assert selection.degraded
    assert selection.warnings[0].startswith("NPU failed on 2026-09-16")
    assert "vinowhisper-doctor" in selection.warnings[0]


def test_an_unmarked_inventory_selects_as_before(inventory):
    with_marks = devices.select("auto", inventory("NPU", "CPU"), failed={})
    without = devices.select("auto", inventory("NPU", "CPU"))
    assert with_marks == without


def test_every_device_marked_is_an_error_naming_the_way_out(inventory):
    with pytest.raises(devices.DeviceError, match="vinowhisper-doctor"):
        devices.select("auto", inventory("NPU", "CPU"), failed=marked("NPU", "CPU"))


def test_an_explicit_device_is_tried_despite_its_mark(inventory):
    selection = devices.select("NPU", inventory("NPU", "CPU"), failed=marked("NPU"))
    assert selection.device.kind == "NPU"
    assert "asked for it explicitly" in selection.warnings[0]


def test_the_mark_is_keyed_on_the_instance_name(inventory):
    devices_list = [
        devices.Device(name="GPU.0", kind="GPU", full_name="Arc"),
        devices.Device(name="GPU.1", kind="GPU", full_name="Arc"),
    ]
    assert devices.select("auto", devices_list, failed=marked("GPU.0")).device.name == "GPU.1"
