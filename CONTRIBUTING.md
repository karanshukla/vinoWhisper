# Contributing

vinoWhisper is developed on Fedora/KDE with an Intel NPU. Reports from other distributions, audio stacks, and hardware are welcome.

## High-value reports

1. **Distribution package fixes:** `vinowhisper/distro.py` maps dependencies across several distro families, but only Fedora has been tested directly. If a suggested command is wrong for your distro, [open a distro issue](https://github.com/karanshukla/vinoWhisper/issues/new?template=distro_support.yml).
2. **PulseAudio testing:** The `parec` capture backend is unit-tested, not hardware-tested against a live PulseAudio server.
3. **Other hardware:** Reports from other Intel NPU generations, Arc GPUs, or CPU fallbacks. Include `vinowhisper-doctor --json` and a few cycles of `vinowhisper-caption --debug`.

## Development setup

You do not need OpenVINO to work on the stitcher, terminal UI, distro tables, or capture logic. CI uses this minimal environment:

```bash
uv venv
uv pip install --group dev
.venv/bin/python -m pytest
```

For full runtime and model export dependencies:

```bash
uv sync --extra export
uv run vinowhisper-setup --dry-run
```

The overlay (`tray/`) and settings window (`gui/`) are standard Cargo projects; run `cargo test` in either directory. See [Running your own build](docs/development.md#running-your-own-build).

## Before pushing

```bash
uv run poe check    # ruff, ruff format --check, mypy, pytest
```

- Tests run without an NPU, audio server, or OpenVINO. If a change needs hardware verification, say so in the PR instead of mocking it away.
- A failing `test_characterization_*` test means an intentional behavior changed; note in the PR whether that was intended.
- Extract helpers, name clearly, or pin invariants with tests before commenting, and cite governing tests from code ([docs/comment-style.md](docs/comment-style.md), checked by Doc Links CI).
- Use conventional commits (`feat:`, `fix:`, `docs:`, etc.) for `CHANGELOG.md` generation.

See [docs/development.md](docs/development.md) for packaging, CI jobs, and releases.

