# PyInstaller spec for nxnative-builder.exe: win/gui.pyw as a windowed, onedir executable.
# Build it with win/build_exe.ps1 (or build_exe.bat, or ./build.sh), not by hand: the script pins the dependencies
# (win/requirements-build.txt), puts dist/ and the work folder in the right places and smoke-checks the exe.
#
# Onedir, not onefile: onefile unpacks the whole bundle to a temp folder on every start (slow, and a
# common antivirus trigger -- a self-extracting unsigned exe writing executables to %TEMP%), while
# onedir starts in place. The cost is a folder instead of a single file; keep the folder together.
# UPX is off for the same reason (packed executables draw AV heuristics) and because UPX corruption
# of a DLL surfaces as a crash on someone else's PC, not at build time. Strip is off: it is a Unix
# operation PyInstaller does not safely apply to Windows PE files, and the size saving is small.
# The repository is not bundled: the exe is the GUI only and drives a checkout found beside/above it
# (gui.pyw find_repo), because the pipeline spawns `sys.executable <script>.py` throughout and needs
# the repository's sources, a writable win/build and the PC's own Python 3.12+ (win/README.md).
import re
from pathlib import Path

WIN = Path(SPECPATH)   # the folder holding this spec (win/)
REPO = WIN.parent

# One version source: GUI_VERSION in gui.pyw, shown by `nxnative-builder.exe --version`
_m = re.search(r"^GUI_VERSION = '([\d.]+)'", (WIN / 'gui.pyw').read_text(encoding='utf-8'), re.M)
VERSION = _m.group(1) if _m else '1.0.0'
_vers = tuple(int(x) for x in (VERSION.split('.') + ['0', '0', '0'])[:4])

# No .ico exists in the repository (gui/make_icon.swift draws the macOS app icon), so the exe carries
# PyInstaller's default icon until someone drops win/nxnative.ico in -- then it is picked up here.
ICON = next((str(p) for p in (WIN / 'nxnative.ico', REPO / 'nxnative.ico') if p.is_file()), None)


def _version_info():
    """The Windows VERSIONINFO resource (Properties > Details), or None where it cannot be built."""
    try:
        from PyInstaller.utils.win32.versioninfo import (FixedFileInfo, StringFileInfo, StringStruct,
                                                         StringTable, VarFileInfo, VarStruct, VSVersionInfo)
    except Exception:
        return None
    return VSVersionInfo(
        ffi=FixedFileInfo(filevers=_vers, prodvers=_vers, mask=0x3F, flags=0x0, OS=0x40004, fileType=0x1, subtype=0x0, date=(0, 0)),
        kids=[StringFileInfo([StringTable('040904B0', [
                  StringStruct('CompanyName', 'nxnative'),
                  StringStruct('FileDescription', 'NXNative for Windows: build an IPA from Switch game files'),
                  StringStruct('FileVersion', VERSION),
                  StringStruct('InternalName', 'nxnative-builder'),
                  StringStruct('LegalCopyright', 'See LICENSE in the repository'),
                  StringStruct('OriginalFilename', 'nxnative-builder.exe'),
                  StringStruct('ProductName', 'NXNative for Windows'),
                  StringStruct('ProductVersion', VERSION)])]),
              VarFileInfo([VarStruct('Translation', [1033, 1200])])])


a = Analysis(
    [str(WIN / 'gui.pyw')],
    pathex=[str(WIN)],
    binaries=[],
    datas=[],   # nothing bundled: gui.pyw reads no data files, and the repository stays outside the exe
    hiddenimports=['doctor', 'toolchain'],   # imported inside gui.pyw's _doctor(); pure Python, kept as a fallback
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    # The pipeline's runtime modules: installed in the build venv (requirements-build.txt) and used by
    # the PC's own Python, never by this exe. Excluding them keeps a stray import from silently
    # bundling tens of MB (unicorn alone) that the frozen doctor must not mistake for the real thing.
    excludes=['capstone', 'unicorn', 'lz4', 'PIL', 'fontTools', 'zbic', 'backports', 'numpy'],
    noarchive=False,
    optimize=2,   # -OO: drop docstrings and asserts from the bundled bytecode
)
pyz = PYZ(a.pure)

exe = EXE(
    pyz,
    a.scripts,
    [],
    exclude_binaries=True,   # onedir: binaries live beside the exe, in _internal/
    name='nxnative-builder',
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=False,
    console=False,   # a window, no console (gui.pyw --version/--help still exit 0 for the smoke check)
    disable_windowed_traceback=False,
    argv_emulation=False,
    target_arch=None,
    codesign_identity=None,
    entitlements_file=None,
    icon=ICON,
    version=_version_info(),
)

coll = COLLECT(
    exe,
    a.binaries,
    a.datas,
    strip=False,
    upx=False,
    upx_exclude=[],
    name='nxnative-builder',
)
