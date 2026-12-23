# Contributing

vinoWhisper is developed on Fedora/KDE with an Intel NPU. Reports from other distributions, audio stacks, and hardware are welcome.

## Useful reports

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

If you changed `tray/`, `gui/` or `settings/`, also run this in that directory:

```bash
cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked
```

## Guidelines

- **Scope:** Keep each PR to one concern.
- **Hardware-free tests:** Tests run without an NPU, audio server, or OpenVINO. If a change needs hardware verification, say so in the PR instead of mocking it away.
- **Characterization tests:** A failing `test_characterization_*` test means an intentional behavior changed. Note in the PR whether that was intended.
- **Comments:** Extract helpers, name clearly, or pin invariants with tests before commenting, and cite governing tests from code. See [docs/comment-style.md](docs/comment-style.md), checked by the Doc Links CI job.
- **Commits:** Use Conventional Commits (`feat:`, `fix:`, `docs:`, etc.); `CHANGELOG.md` is generated with `git cliff`.

## LLM contributions

LLM contributions are welcome. Please follow these practices:

- **Keep changes small and specific.** One tightly scoped change per PR. Don't lump in multiple fixes unless they depend on each other.
- **Own all your code.** Be ready to explain it, take feedback and make changes.
- **Write simply.** PR descriptions and commit messages should be short and easy to understand. Technical details belong in self-documenting code.
- **Say when you're unsure.** Open a draft PR, and an issue that references it if you want to discuss the approach. Proofs of concept are welcome, but don't expect a quick merge.
- **Ask before introducing anything new.** New standards, architectures, languages and libraries need the maintainer's approval first. Open an issue to discuss them.
- **Refactor safely.** Smaller refactors are welcome if they make the code cleaner and better structured (SOLID principles). Add tests that cover the current behaviour first.
- **Always state your testing hardware and setup:** CPU/NPU/GPU, distro, desktop, and audio server. If you couldn't test something, say so.

See [docs/development.md](docs/development.md) for packaging, CI jobs, and releases.
