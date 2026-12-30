# Hardware

vinoWhisper targets the Intel NPU so live captioning can run continuously without competing with the CPU or GPU. GPU and CPU fallbacks exist so a missing or broken NPU driver degrades latency instead of blocking use.

## Device selection

By default (`--device auto`), selection walks **NPU → GPU → CPU**. A picked device is tried first, then only the ones after it:

| Picked | Tried, in order |
| --- | --- |
| `NPU` | NPU, GPU, CPU |
| `GPU` | GPU, CPU |
| `CPU` | CPU |

If the picked device isn't there or fails to load, the next one is used, and the warning names the device you picked, the one in use and why. A name that isn't a device is an error. The same order applies to the cleanup and summary model.

A missing model export is not a device failure: the server stops and prints the command to run. After a fallback from the NPU that is the `stateful` export (see [Model exports](#model-exports)). `vinowhisper-setup --device NPU` on a machine where the NPU can't be used sets up the export for the device that will run, and says so.

Fallbacks are reported in `~/.local/state/vinowhisper/server.log`, `/health`, `vinowhisper-doctor`, and the UI status bar (red border and `⚠` warning).

## When a device fails to compile

OpenVINO can enumerate a device that fails later in `compile_model()` (for example, after a package update reverts a driver symlink). The server moves on to the next device in the same run, records the failed one and its error in `~/.config/vinowhisper/failed-devices.json`, and skips it on subsequent `--device auto` starts.

Device-lost resets (caused when another process faults the NPU) reload the pipeline on the same device without writing `failed-devices.json`, falling back only if the reload itself fails.

To clear failure marks after fixing a driver:

- Run `vinowhisper-doctor` (clears all marks), or
- Pass `--device NPU` explicitly (the picked device is tried despite its mark; a successful load clears it).

## Model exports

NPU and CPU/GPU exports are not interchangeable:

- **NPU (`--disable-stateful`):** Emits the separate `decoder_with_past` KV-cache submodel required by OpenVINO's static NPU pipeline. Running it on CPU fails with a `beam_idx` port error.
- **CPU / GPU (`stateful`):** Stored in a separate directory. `vinowhisper-setup`, `vinowhisper-doctor`, and the server verify that the export matches the active device.

```bash
./scripts/convert_model.sh --variant npu        # ~/.local/share/vinowhisper/models/whisper-small.en-ov
./scripts/convert_model.sh --variant stateful   # ...-ov-stateful
./scripts/convert_model.sh --variant both
./scripts/convert_model.sh --model openai/whisper-small   # multilingual, ...whisper-small-ov
```

Because `optimum` writes a full intermediate copy to `$TMPDIR` (and `/tmp` is often RAM-backed `tmpfs`), `convert_model.sh` and `vinowhisper-setup` point `TMPDIR` at `~/.cache/vinowhisper/export-tmp/` on disk and run under a `systemd-run` memory cap when available.

These are only needed to run Whisper; Cohere, the default, is one download for every device ([models.md](models.md)). `whisper-small.en` is the Whisper size used because `base.en` and `tiny.en` mishear words more frequently and `tiny.en` tends to loop. Multilingual `whisper-small` is stored in separate directories alongside the English export.

## When the GPU doesn't show up

OpenVINO uses OpenCL to drive Intel GPUs, which requires Intel's compute runtime (Mesa alone only provides graphics and Vulkan). Without `/etc/OpenCL/vendors` configured, OpenVINO hides the GPU without warning. `vinowhisper-doctor` compares sysfs PCI devices against OpenVINO's list and prints your distro's runtime install command (on Fedora: `sudo dnf install intel-compute-runtime`).

## Other vendors

- **AMD NPUs (`amdxdna`):** Detected and reported as unsupported (OpenVINO has no AMD NPU plugin). Detection checks the `amdxdna` driver and device IDs rather than PCI class, since Intel reuses the same class for telemetry devices.
- **AMD and NVIDIA GPUs:** Not supported by OpenVINO; would require a separate backend such as `whisper.cpp` over Vulkan.

`vinowhisper-setup` skips Intel NPU prompts when no Intel NPU is present and offers the Intel GPU runtime only when an Intel GPU lacks OpenCL support.

## When the NPU doesn't show up

`vinowhisper-doctor` checks NPU prerequisites in order:

1. `/dev/accel/accel0` exists (`intel_vpu` kernel driver bound).
2. Current user has read/write access on `/dev/accel/accel0` (`render` group membership).
3. `intel_vpu` in `/proc/modules` (advisory; may be built into the kernel).
4. Distro userspace driver package, with [Intel's linux-npu-driver releases](https://github.com/intel/linux-npu-driver/releases) as fallback.

## When the userspace half is missing

Even when `/dev/accel/accel0` exists and OpenVINO enumerates the NPU, `compile_model()` can fail for two userspace reasons:

- **Missing NPU compiler libraries:** Linux distros package only the Level Zero backend (`libze_intel_npu.so`), not Intel's NPU compiler (`libnpu_driver_compiler.so` on 1.32, or `libopenvino_intel_npu_compiler_loader.so` + `libopenvino_intel_npu_compiler.so` on 1.35+). Without it, every compile fails with `ZE_RESULT_ERROR_UNSUPPORTED_FEATURE`.
- **Stale Level Zero symlink:** Reinstalling a distro driver package can overwrite the `libze_intel_npu.so.1` symlink back to an older version, causing `Missing upper bound for one or more nodes` at compile time. `vinowhisper-doctor` checks library versions and prints the `ln -sf` fix.

For a missing compiler, install it without root using [ovfetch](https://github.com/karanshukla/ovfetch):

```bash
vinowhisper-setup --ovfetch
ovfetch npu install           # installs compiler (and driver for 1.35+) into ~/.local/lib/ovfetch-npu
```

vinoWhisper preloads libraries listed in `~/.local/lib/ovfetch-npu/ovfetch-preload.txt` with `RTLD_GLOBAL` before opening the NPU. Alternatively, extract the `.so` files manually from Intel's release `.deb`:

```bash
tar xf linux-npu-driver-*.tar.gz
dpkg-deb -x intel-driver-compiler-npu_*.deb extracted
sudo install -m 0755 $(find extracted -name '*compiler*.so') /usr/lib64/
sudo ldconfig
```

## Platform data from ovfetch

When `ovfetch` is on `PATH` (`vinowhisper-setup --ovfetch`), `vinowhisper-doctor` runs `ovfetch detect` offline to report the NPU platform and recorded compatible OpenVINO range. These checks are advisory: an out-of-range warning means untested rather than broken.

