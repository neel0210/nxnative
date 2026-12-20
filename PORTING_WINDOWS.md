# Windows port — status and plan

Branch `windows`, based on upstream `seedds/nxnative` main `6870c56f`
(2026-12-20), with the Windows work of the `zenvyzenshiro/NXNativeWindows`
fork cherry-picked on top (53 of its 54 non-merge commits; see below).
Local branch only; nothing pushed.

## What "Windows" means here — read this first

The fork is a **Windows builder**, not a Windows runtime. It builds the
same iOS IPA upstream builds on a Mac, from a Windows 10/11 PC with no
Mac: Metal Developer Tools for Windows, LLVM (clang, ld64.lld), the
iPhoneOS SDK extracted from `Xcode.xip`, and replacements for upstream's
Mac-host steps (offline LÖVE shaders, Oodle/LZ5/GLSLC run in an emulated
ARM64 machine, run-time shader capture on the device). The game still
runs on iPhone/iPad, on Metal (NVN → Metal, unchanged).

**There is no NVN → Vulkan/D3D12 backend and no Nvidia runtime path.**
That is not an oversight in the fork; it follows from nxnative's design:
the game's own ARM64 code runs directly on the Apple chip. On an x64
Windows PC (e.g. GTX 1650) the game code cannot run natively at all —
a Windows runtime would need an ARM64 JIT/emulator plus a full
NVN → Vulkan translation layer plus Win32 host services (input, audio,
filesystem, threading). That is emulator-scale work (the Ryujinx class
of project), not a port of this codebase. The Nvidia GPU would only
matter inside such a Vulkan backend. Anyone wanting Switch games
running on a Windows/Nvidia PC today should use an emulator; this
branch's value is building IPAs on Windows for Apple devices.

## What was cherry-picked

Fork base was upstream `fdea829c` (2026-10-28); upstream had moved
3,530 commits by the time of this branch. All 54 fork non-merge commits
were considered:

- **53 picked**, conflicts resolved favouring newer upstream code plus
  the fork's Windows additions (bundle ID `org.nxnativewindows.<title ID>`,
  BC-texture soft decode for A16-and-older GPUs, split builds, mods,
  launcher/memory work, `win/` builder + GUI, Linux build path).
- **1 skipped:** `5311aa38` (Octopath Traveler 0 fixed-address fps-lock
  rows) — upstream superseded fixed addresses with structural cvar
  lookup (`dm/tools/ue_cvar.py`).
- **3 empty picks kept for correspondence:** shader-chain lock and
  AnyCPU `dmsh_xlate.dll` (upstream deleted the DLLs, moved to a native
  `dmsh_xlate` binary with a newer lock; fork's lock lines are below
  upstream's minimum Metal), and a gl_shaders slash fix upstream
  already had.

Fixes applied after the picks, on this branch:

- `shader_split.source_files` sorts by the portable label while keeping
  physical paths intact (upstream test expectation).
- `win/build_app.py:host_sources()` parses `dm/host/Makefile` SRC/GFX
  lines instead of exact-matching them, so upstream source additions
  flow in; include dirs gained dav1d/opus.
- `pack_ipa.py --exec` entries get mode 755 on every host, not only
  when packing on Windows.

## Verification done (Linux VM, 2026-12-20)

- `win/tests/test_win.py`: 9 ran, OK (3 skipped — Windows-only paths).
- `dm/tools/tests/test_romfs_read.py`: 19 ran, 2 skipped, 1 error
  (environment: Python 3.12 has no `compression.zstd`; needs 3.14+ or
  `backports.zstd`). No failures.
- `py_compile` clean on all changed Python files; no conflict markers;
  no game files or keys in the diff.

Not verified: any actual Windows build, Mac build, iOS build, or device
run. No mingw cross-compiler on the VM; the builder targets Windows
Python + LLVM + Metal Tools, which only a Windows PC can exercise.

## Known risks / open items

1. **Translator binary:** upstream replaced `dmsh_xlate.dll` with a
   native binary; the win pipeline's translator invocation needs recon
   against that (lock fingerprint will flag until rebuilt/relocked on a
   suitable machine).
2. **Fork merge-commit deltas:** cherry-picking non-merge commits drops
   resolutions that existed only in the fork's upstream-sync merges.
   Known: `win/ios/Launcher.m` lacks the fork's sections/reset
   structure. Others may exist in `win/` files.
3. **Auto SDK cuts** (`win/sdk_auto_cuts.py`) may shadow upstream's
   structural `MATCH_CUTS` rules for unregistered SDK builds on Windows.
4. **`DM_OPMODE=docked_unless_touch`** overrides profile defaults for
   non-touch games that deliberately default to handheld.
5. **Launcher `disabled` JSON field** and toggle on/off values not
   verified against upstream's Swift launcher schema.
6. **BC-soft/ASTC paths** adapted to upstream's upload code but not
   runtime-tested; partial-upload reuse is disabled for BC-soft as a
   safety measure.
7. README's upstream-sync paragraph describes the fork's 2026-10-27
   sync; it is historical on this base and should be rewritten.

## Next steps, ranked

1. On a Windows PC: install the toolchain per `win/README.md`
   (Python, LLVM, .NET SDK, Vulkan SDK tools, Metal Developer Tools,
   Xcode.xip SDK extraction), run `win/doctor.py`, then build one known
   game end to end and sideload it. This is the only real proof.
2. Reconcile the shader translator invocation (item 1 above) — likely
   the first build break.
3. Diff `win/` against the fork's tree to catch merge-only deltas
   (item 2).
4. Decide auto-cuts behaviour vs upstream structural rules (item 3).
5. Rewrite the README sync paragraph for this branch.
6. If a Windows/Nvidia **runtime** is ever wanted, scope it as a
   separate emulator-class project (ARM64 JIT + NVN → Vulkan); do not
   grow it inside this branch.
