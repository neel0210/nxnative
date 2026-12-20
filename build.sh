#!/bin/sh
# Builds win/dist/nxnative-builder/nxnative-builder[.exe] (the builder GUI) with PyInstaller.
#
# The POSIX-shell twin of win/build_exe.ps1 (win/build_exe.bat): same Python check (3.12-3.14
# with tkinter), same build venv at win/build/venv, same pinned dependencies from
# win/requirements-build.txt, same spec (win/nxnative-builder.spec: onedir, windowed, no UPX),
# same --version/--help smoke check. Every step fails loudly: a non-zero exit means no usable
# binary. Runs in Git Bash/MSYS2 on Windows (produces nxnative-builder.exe) and on Linux/macOS
# (produces a native nxnative-builder for that OS; PyInstaller cannot cross-compile).
#
# The binary is the GUI only. It drives a repository checkout found beside/above it and runs the
# pipeline under the machine's own Python 3.12+; see "Windows executable" in win/README.md.
#
# Usage:
#   ./build.sh [--clean] [--python PATH]
#     --clean        delete the previous dist folder, PyInstaller work folder and build venv first
#     --python PATH  Python to build with (default: first usable python3.14/3.13/3.12, python3,
#                    python, or py -3 on PATH)
set -eu

CLEAN=0
PYTHON_OVERRIDE=${PYTHON:-}
while [ $# -gt 0 ]; do
    case $1 in
        --clean|-Clean) CLEAN=1 ;;
        --python|-Python)
            [ $# -ge 2 ] || { echo "build.sh: $1 needs a path" >&2; exit 2; }
            PYTHON_OVERRIDE=$2; shift ;;
        --python=*) PYTHON_OVERRIDE=${1#--python=} ;;
        -h|--help)
            sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'
            exit 0 ;;
        *) echo "build.sh: unknown option: $1 (try --help)" >&2; exit 2 ;;
    esac
    shift
done

REPO_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
WIN_DIR=$REPO_DIR/win
SPEC=$WIN_DIR/nxnative-builder.spec
REQS=$WIN_DIR/requirements-build.txt
DIST_DIR=$WIN_DIR/dist
APP_DIR=$DIST_DIR/nxnative-builder
WORK_DIR=$WIN_DIR/build/pyinstaller
VENV_DIR=$WIN_DIR/build/venv

case $(uname -s) in
    MINGW*|MSYS*|CYGWIN*) EXE_NAME=nxnative-builder.exe; VENV_PY=$VENV_DIR/Scripts/python.exe ;;
    *)                    EXE_NAME=nxnative-builder;     VENV_PY=$VENV_DIR/bin/python ;;
esac
EXE=$APP_DIR/$EXE_NAME

fail() { echo "build.sh: $*" >&2; exit 1; }
step() { echo "==> $*"; }

for f in "$SPEC" "$REQS" "$WIN_DIR/gui.pyw"; do
    [ -f "$f" ] || fail "missing $f -- run this from a full repository checkout"
done

# Prints "major.minor" when "$@" is a Python 3.12-3.14 with tkinter, else fails.
# 3.15+ is refused for now: several pinned dependencies have no cp315 wheels yet.
probe_python() {
    "$@" -c 'import sys, tkinter
v = sys.version_info
raise SystemExit(0 if (3, 12) <= v[:2] < (3, 15) else 1)' 2>/dev/null || return 1
    "$@" -c 'import sys; print("%d.%d" % sys.version_info[:2])' 2>/dev/null
}

# ---- find a Python to build with ----
BASE_PY=
BASE_VER=
# Word-splitting the candidate list is intended: "py -3" is one candidate with an argument.
# shellcheck disable=SC2086
for cand in ${PYTHON_OVERRIDE:+"$PYTHON_OVERRIDE"} python3.14 python3.13 python3.12 python3 python "py -3"; do
    # shellcheck disable=SC2086
    set -- $cand
    command -v "$1" >/dev/null 2>&1 || continue
    if ver=$(probe_python "$@"); then
        BASE_PY=$cand; BASE_VER=$ver; break
    fi
    echo "    $cand: not a usable Python 3.12-3.14 with tkinter, skipping"
done
[ -n "$BASE_PY" ] || fail 'no Python 3.12-3.14 with tkinter found. Install Python from python.org (on Linux, also your distro python3-tk package; on Windows, tick "Add python.exe to PATH" -- the Microsoft Store build may lack tkinter), or pass --python <path>.'
step "Building with $BASE_PY (Python $BASE_VER), repository at $REPO_DIR"

if [ "$CLEAN" -eq 1 ]; then
    for d in "$APP_DIR" "$WORK_DIR" "$VENV_DIR"; do
        if [ -e "$d" ]; then step "Clean: removing $d"; rm -rf "$d"; fi
    done
fi

# ---- venv + pinned dependencies ----
if [ ! -x "$VENV_PY" ]; then
    step "Creating build venv at $VENV_DIR"
    # shellcheck disable=SC2086
    $BASE_PY -m venv "$VENV_DIR" || fail "venv creation failed (on Linux, install your distro python3-venv package)"
    [ -x "$VENV_PY" ] || fail "venv creation produced no $VENV_PY"
fi

step 'Installing pinned dependencies (win/requirements-build.txt)'
"$VENV_PY" -m pip install --disable-pip-version-check --no-input -r "$REQS" \
    || fail 'installing pinned dependencies failed'

step 'Import-checking the pinned dependencies'
"$VENV_PY" -c "import sys, importlib, PyInstaller, capstone, lz4.block, fontTools, PIL, unicorn, zbic; assert capstone.cs_version()[0] == 5, 'capstone must be 5.x'; importlib.import_module('backports.zstd') if sys.version_info < (3, 14) else None; print('imports ok: PyInstaller', PyInstaller.__version__, '| capstone', capstone.__version__)" \
    || fail 'import check failed'

# ---- PyInstaller (onedir; see the spec for why not onefile/UPX) ----
step 'Running PyInstaller (win/nxnative-builder.spec)'
if [ "$CLEAN" -eq 1 ]; then
    "$VENV_PY" -m PyInstaller --noconfirm --clean --distpath "$DIST_DIR" --workpath "$WORK_DIR" "$SPEC" \
        || fail 'PyInstaller failed'
else
    "$VENV_PY" -m PyInstaller --noconfirm --distpath "$DIST_DIR" --workpath "$WORK_DIR" "$SPEC" \
        || fail 'PyInstaller failed'
fi

[ -f "$EXE" ] || fail "PyInstaller finished but $EXE does not exist"
[ -d "$APP_DIR/_internal" ] || fail "$APP_DIR/_internal is missing: this is not the onedir layout the spec asks for"

# ---- smoke check: --version/--help must exit 0 without opening a window ----
for arg in --version --help; do
    step "Smoke check: $EXE_NAME $arg"
    "$EXE" "$arg" >/dev/null || fail "smoke check failed: $EXE_NAME $arg exited non-zero"
done

SIZE_MB=$(du -sm "$APP_DIR" | cut -f1)
echo
echo "Built $EXE (${SIZE_MB} MB with _internal/)"
echo 'Keep the whole nxnative-builder folder together. It works as built (win/dist/nxnative-builder,'
echo 'the repository is found three folders up), copied into the repository root, or anywhere with'
echo "NXW_REPO set to the repository folder. The machine still needs Python 3.12+ for the pipeline itself."
