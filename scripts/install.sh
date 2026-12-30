#!/usr/bin/env bash
# vinoWhisper bootstrap installer.
#
#   curl -fsSL https://raw.githubusercontent.com/karanshukla/vinoWhisper/main/scripts/install.sh | bash
#
# or, from a checkout:
#
#   ./scripts/install.sh [--dir DIR] [--ref REF] [--yes] [--dry-run] [--gui|--no-gui]
#
# What it does and why: docs/install.md
set -euo pipefail

# Bumped by hand, in a reviewed commit: the binary it fetches is run as you.
# The tarball is checked against these, not against the .sha256 file beside it
# on the same host, so a compromised release or mirror installs nothing (#95).
# Bump: gh api repos/astral-sh/uv/releases/tags/$UV_VERSION \
#         -q '.assets[]|select(.name|test("linux-musl.tar.gz$"))|"\(.digest) \(.name)"'
UV_VERSION="0.12.20"
UV_SHA256_X86_64="14114d66a094f1907af0fcbc863f34226bbb7f5e430e13dce6676ba40dcc6891"
UV_SHA256_AARCH64="94bb13feeebc6b59a4124016c957cdc9ee406d1476ce2b2ce2991e95b8e820b7"

say()  { printf '\033[1m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[33m warn\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[31m error\033[0m %s\n' "$*" >&2; exit 1; }

run() {
    if [[ $DRY_RUN -eq 1 ]]; then
        printf '   would run: %s\n' "$*"
        return 0
    fi
    "$@"
}

usage() {
    cat <<'EOF'
vinoWhisper installer.

  --dir DIR     where to keep the checkout (default ~/.local/share/vinowhisper/src)
  --ref REF     branch or tag to install (default: the latest vX.Y.Z release tag;
                --ref main for unreleased code)
  --yes         pass --yes to vinowhisper-setup: no prompts, sudo included
  --dry-run     print what would happen, change nothing
  --no-setup    stop after `uv sync`, do not run the setup wizard
  --no-gui      only the commands: no overlay, tray or settings window, removing
                them if they're there
  --gui         build them (needs cargo) for an install that left them out
                With neither, a new install builds them and a re-run keeps
                what's there
EOF
}

# uv's release tarball, hashed, instead of piping astral.sh's install.sh to sh.
# musl, so one static binary runs on any glibc.
install_uv() {
    local arch sha
    case "$(uname -m)" in
        x86_64)        arch=x86_64;  sha="$UV_SHA256_X86_64" ;;
        aarch64|arm64) arch=aarch64; sha="$UV_SHA256_AARCH64" ;;
        *) die "no pinned uv for $(uname -m); install uv yourself (https://docs.astral.sh/uv/) and re-run" ;;
    esac
    local name="uv-$arch-unknown-linux-musl"
    local url="https://github.com/astral-sh/uv/releases/download/$UV_VERSION/$name.tar.gz"
    local bin="${XDG_BIN_HOME:-$HOME/.local/bin}"
    if [[ $DRY_RUN -eq 1 ]]; then
        printf '   would download: %s (sha256 %s)\n' "$url" "$sha"
        printf '   would install: %s/uv, %s/uvx\n' "$bin" "$bin"
        return 0
    fi
    command -v sha256sum >/dev/null 2>&1 || die "sha256sum is required to check the uv download"
    local tmp
    tmp="$(mktemp -d)"
    # EXIT, not RETURN: die exits without returning. Expanded now: tmp is local.
    # shellcheck disable=SC2064
    trap "rm -rf '$tmp'" EXIT
    curl -fLsS --proto '=https' --tlsv1.2 -o "$tmp/uv.tar.gz" "$url" \
        || die "could not download $url"
    printf '%s  %s\n' "$sha" "$tmp/uv.tar.gz" | sha256sum --check --status \
        || die "uv $UV_VERSION download does not match its pinned sha256; installed nothing"
    tar -xzf "$tmp/uv.tar.gz" -C "$tmp"
    install -Dm755 "$tmp/$name/uv" "$bin/uv"
    install -Dm755 "$tmp/$name/uvx" "$bin/uvx"
    export PATH="$bin:$PATH"
}

# git, not the GitHub API: no rate limit, no JSON, and it honours VINOWHISPER_REPO.
latest_release() {
    git ls-remote --tags --refs "$1" 'v*' \
        | awk '{ sub("refs/tags/", "", $2); print $2 }' \
        | { grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' || true; } \
        | sort -V \
        | tail -n 1
}

# Empty when piped into bash: there is no checkout to use, only this text.
own_checkout() {
    local script="${BASH_SOURCE[0]:-}"
    [[ -n "$script" && -f "$script" ]] || return 1
    local root
    root="$(cd "$(dirname "$script")/.." && pwd)"
    grep -q '^name = "vinowhisper"' "$root/pyproject.toml" 2>/dev/null || return 1
    printf '%s\n' "$root"
}

# All in one function, called on the last line, so a download cut short runs nothing.
main() {
    REPO_URL="${VINOWHISPER_REPO:-https://github.com/karanshukla/vinoWhisper}"
    INSTALL_DIR="${VINOWHISPER_DIR:-$HOME/.local/share/vinowhisper/src}"
    REF=""
    SETUP_ARGS=()
    DRY_RUN=0
    RUN_SETUP=1
    GUI=""

    while [[ $# -gt 0 ]]; do
        case "$1" in
            --gui)      GUI=1; shift ;;
            --no-gui)   GUI=0; shift ;;
            --dir)      INSTALL_DIR="${2:?--dir needs a path}"; shift 2 ;;
            --ref)      REF="${2:?--ref needs a branch or tag}"; shift 2 ;;
            --yes|-y)   SETUP_ARGS+=(--yes); shift ;;
            --dry-run|-n) DRY_RUN=1; SETUP_ARGS+=(--dry-run); shift ;;
            --no-setup) RUN_SETUP=0; shift ;;
            -h|--help)  usage; exit 0 ;;
            *) die "unknown argument: $1 (try --help)" ;;
        esac
    done

    if [[ -z "$GUI" ]]; then
        GUI=1
        if [[ -x "$HOME/.local/bin/vinowhisper-setup" && ! -x "$HOME/.local/bin/vinowhisper-tray" ]]; then
            GUI=0
        fi
    fi
    [[ $GUI -eq 1 ]] || SETUP_ARGS+=(--no-gui)

    # --- sanity -----------------------------------------------------------

    [[ "$(uname -s)" == "Linux" ]] || die "vinoWhisper is Linux-only (PipeWire/PulseAudio + Intel NPU)."

    if [[ -r /etc/os-release ]]; then
        # shellcheck disable=SC1091
        . /etc/os-release
        say "Detected ${PRETTY_NAME:-$ID}"
    else
        warn "no /etc/os-release; the setup wizard will use generic package advice"
    fi

    if ! grep -qi 'intel' /proc/cpuinfo 2>/dev/null; then
        warn "this does not look like an Intel CPU — there will be no NPU, and the"
        warn "CPU fallback is much slower than the design assumes"
    fi

    # --- uv ---------------------------------------------------------------

    if command -v uv >/dev/null 2>&1; then
        say "uv $(uv --version 2>/dev/null | awk '{print $2}') already installed"
    else
        say "Installing uv $UV_VERSION (github.com/astral-sh/uv release, sha256-pinned)"
        command -v curl >/dev/null 2>&1 || die "curl is required to install uv"
        install_uv
        command -v uv >/dev/null 2>&1 || [[ $DRY_RUN -eq 1 ]] || die "uv installed but not on PATH"
    fi

    # --- checkout ---------------------------------------------------------

    local checkout=""
    if [[ ! -d "$INSTALL_DIR/.git" ]]; then
        checkout="$(own_checkout || true)"
    fi

    if [[ -z "$checkout" && -z "$REF" ]]; then
        command -v git >/dev/null 2>&1 || die "git is required"
        REF="$(latest_release "$REPO_URL")" \
            || die "could not list the release tags of $REPO_URL; pass --ref vX.Y.Z (or --ref main)"
        [[ -n "$REF" ]] || die "$REPO_URL has no vX.Y.Z release tag; pass --ref"
        say "Installing $REF, the latest release (--ref main for unreleased code)"
    fi

    if [[ -n "$checkout" ]]; then
        INSTALL_DIR="$checkout"
        say "Using this checkout at $INSTALL_DIR"
    elif [[ -d "$INSTALL_DIR/.git" ]]; then
        say "Updating checkout at $INSTALL_DIR to $REF"
        # FETCH_HEAD, so a tag and a branch update the same way, tags included.
        run git -C "$INSTALL_DIR" fetch --quiet origin "$REF"
        run git -C "$INSTALL_DIR" -c advice.detachedHead=false checkout --quiet FETCH_HEAD
    else
        command -v git >/dev/null 2>&1 || die "git is required"
        say "Cloning $REPO_URL ($REF) into $INSTALL_DIR"
        run mkdir -p "$(dirname "$INSTALL_DIR")"
        run git -c advice.detachedHead=false clone --quiet --branch "$REF" "$REPO_URL" "$INSTALL_DIR"
    fi

    # --- environment ------------------------------------------------------

    say "Building the environment (uv sync)"
    say "  This pulls the OpenVINO wheels; expect a few minutes."
    # Only a Whisper export needs the export extra, and vinowhisper-setup offers it then.
    # A plain sync would remove one already installed.
    local extras=()
    if [[ -x "$INSTALL_DIR/.venv/bin/optimum-cli" ]]; then
        extras=(--extra export)
    fi
    # --locked: install exactly what uv.lock pins, and fail rather than re-resolve.
    run uv sync --locked "${extras[@]}" --project "$INSTALL_DIR"

    # --- desktop overlay (optional) ----------------------------------------

    if [[ $GUI -eq 1 ]]; then
        if command -v cargo >/dev/null 2>&1; then
            say "Building the desktop overlay (a few minutes the first time)"
            run cargo build --release --locked --manifest-path "$INSTALL_DIR/tray/Cargo.toml"
            run install -Dm755 "$INSTALL_DIR/tray/target/release/vinowhisper-tray" \
                "$HOME/.local/bin/vinowhisper-tray"
            # The settings and sessions window; the wizard keeps one already installed.
            run cargo build --release --locked --manifest-path "$INSTALL_DIR/gui/Cargo.toml"
            run install -Dm755 "$INSTALL_DIR/gui/target/release/vinowhisper-gui" \
                "$HOME/.local/bin/vinowhisper-gui"
            # The shortcut portal needs the launcher entry
            run "$HOME/.local/bin/vinowhisper-tray" --install --autostart
            # A running tray keeps the old binary, and its dictation child the old Python.
            run "$HOME/.local/bin/vinowhisper-tray" restart \
                || warn "quit vinowhisper-tray from its menu and start it again to use this version"
        else
            warn "the overlay and settings window need a Rust toolchain (cargo), which is not installed:"
            warn "  https://rustup.rs, or your distro's rust/cargo package, then re-run with --gui"
        fi
    fi

    if [[ $GUI -eq 0 && -x "$HOME/.local/bin/vinowhisper-tray" ]]; then
        say "Removing the desktop overlay and settings window"
        run "$HOME/.local/bin/vinowhisper-tray" quit || true
        run "$HOME/.local/bin/vinowhisper-tray" --uninstall || true
        run rm -f "$HOME/.local/bin/vinowhisper-tray" "$HOME/.local/bin/vinowhisper-gui"
    fi

    # --- hardware-specific setup -------------------------------------------

    if [[ $RUN_SETUP -eq 0 ]]; then
        say "Skipping the setup wizard (--no-setup)."
        say "Run it later with: uv run --project $INSTALL_DIR vinowhisper-setup"
        exit 0
    fi

    # A release or PyPI install is a uv tool, which owns the same commands in
    # ~/.local/bin; left in place, it's what keeps being found and updated.
    # The setup wizard links the checkout's commands in its place.
    if uv tool list 2>/dev/null | grep -q '^vinowhisper '; then
        say "Removing the release/PyPI install (uv tool vinowhisper)"
        run uv tool uninstall vinowhisper
    fi
    run rm -f "${XDG_BIN_HOME:-$HOME/.local/bin}/vinowhisper-upgrade"

    # A running server keeps the old code; vinowhisper-setup stops it, and the next
    # use starts the new one.

    say "Handing over to vinowhisper-setup"
    run uv run --project "$INSTALL_DIR" vinowhisper-setup "${SETUP_ARGS[@]}"
}

main "$@"
