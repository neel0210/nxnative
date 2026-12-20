#!/bin/sh
# Builds win/dist/nxnative-builder/nxnative-builder[.exe] (the native Rust GUI) with Cargo.
#
# Usage:
#   ./build.sh [--clean] [--toolchain NAME]
#     --clean           remove previous dist folder and run cargo clean first (full rebuild)
#     --toolchain NAME  rustup toolchain to use (default: auto-detect; on Windows falls back
#                       to stable-x86_64-pc-windows-gnu when MSVC link.exe is unavailable)
set -eu

CLEAN=0
TOOLCHAIN=${CARGO_TOOLCHAIN:-}
while [ $# -gt 0 ]; do
    case $1 in
        --clean|-Clean) CLEAN=1 ;;
        --toolchain|-Toolchain)
            [ $# -ge 2 ] || { echo "build.sh: $1 needs a toolchain name" >&2; exit 2; }
            TOOLCHAIN=$2; shift ;;
        --toolchain=*) TOOLCHAIN=${1#--toolchain=} ;;
        -h|--help)
            sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//'
            exit 0 ;;
        *) echo "build.sh: unknown option: $1 (try --help)" >&2; exit 2 ;;
    esac
    shift
done

REPO_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
CRATE_DIR=$REPO_DIR/win/gui_rs
MANIFEST=$CRATE_DIR/Cargo.toml
DIST_DIR=$REPO_DIR/win/dist/nxnative-builder

case $(uname -s) in
    MINGW*|MSYS*|CYGWIN*) IS_WIN=1; EXE_NAME=nxnative-builder.exe ;;
    *)                    IS_WIN=0; EXE_NAME=nxnative-builder ;;
esac
BUILT_EXE=$CRATE_DIR/target/release/$EXE_NAME
OUT_EXE=$DIST_DIR/$EXE_NAME

fail() { echo "build.sh: $*" >&2; exit 1; }
step() { echo "==> $*"; }

[ -f "$MANIFEST" ] || fail "missing $MANIFEST -- run this from a full repository checkout"
command -v cargo >/dev/null 2>&1 || fail "cargo not found on PATH (install Rust from https://rustup.rs)"
command -v rustc >/dev/null 2>&1 || fail "rustc not found on PATH (install Rust from https://rustup.rs)"

# Select toolchain on Windows when MSVC link.exe is absent (skip Git Bash's /usr/bin/link.exe)
has_msvc_link() {
    command -v link.exe >/dev/null 2>&1 || return 1
    case $(command -v link.exe) in
        /usr/bin/*|/bin/*) return 1 ;;
    esac
    link.exe 2>&1 | grep -qi 'Microsoft'
}

CARGO_TC=
if [ -n "$TOOLCHAIN" ]; then
    CARGO_TC="+$TOOLCHAIN"
elif [ "$IS_WIN" -eq 1 ] && ! has_msvc_link; then
    if command -v rustup >/dev/null 2>&1 && rustup toolchain list 2>/dev/null | grep -q '^stable-x86_64-pc-windows-gnu'; then
        if command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1 || command -v gcc >/dev/null 2>&1; then
            CARGO_TC='+stable-x86_64-pc-windows-gnu'
        fi
    fi
fi

run_cargo() {
    if [ -n "$CARGO_TC" ]; then
        cargo "$CARGO_TC" "$@"
    else
        cargo "$@"
    fi
}

step "Rust toolchain: $(run_cargo --version) (${CARGO_TC:-default})"

if [ "$CLEAN" -eq 1 ]; then
    if [ -e "$DIST_DIR" ]; then
        step "Clean: removing $DIST_DIR"
        rm -rf "$DIST_DIR"
    fi
    step "Clean: cargo clean"
    run_cargo clean --manifest-path "$MANIFEST" || fail "cargo clean failed"
fi

step "Building release binary (win/gui_rs)"
# x86-64-v2 (SSE4.2/popcnt, every CPU since ~2009): safe Windows tuning
# without risking illegal instructions on an older PC.
if [ "$IS_WIN" -eq 1 ]; then
    RUSTFLAGS="${RUSTFLAGS:-} -C target-cpu=x86-64-v2"
    export RUSTFLAGS
fi
run_cargo build --release --locked --manifest-path "$MANIFEST" || fail "cargo build failed"

[ -f "$BUILT_EXE" ] || fail "cargo finished but $BUILT_EXE does not exist"

mkdir -p "$DIST_DIR"
if [ -d "$DIST_DIR/_internal" ]; then
    step "Removing stale PyInstaller _internal/ directory"
    rm -rf "$DIST_DIR/_internal"
fi
cp -f "$BUILT_EXE" "$OUT_EXE" || fail "failed to copy $BUILT_EXE to $OUT_EXE"

for arg in --version --help; do
    step "Smoke check: $EXE_NAME $arg"
    "$OUT_EXE" "$arg" >/dev/null || fail "smoke check failed: $EXE_NAME $arg exited non-zero"
done

SIZE_MB=$(du -sm "$OUT_EXE" | cut -f1)
echo
echo "Built $OUT_EXE (~${SIZE_MB} MB, standalone)"
echo "Keep it inside win/dist/nxnative-builder, copy it to the repo root, or set NXW_REPO."
echo "The PC still needs Python 3.12+ for the build pipeline itself."
