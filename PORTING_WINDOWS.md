# Windows port — status and plan

Branch `windows`, based on upstream `seedds/nxnative` main `6870c56f`
(2026-12-20), with the Windows work of the `zenvyzenshiro/NXNativeWindows`
fork cherry-picked on top (53 of its 54 non-merge commits; see below).
Pushed to the `neel0210/nxnative` fork, where `windows` is the default branch.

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

## Deep audit + fix pass (2026-12-20, after `62ef9231`)

Two independent audits (builder, runtime host) at `62ef9231`. Builder
verdict: the pipeline almost certainly could not complete a build at
all — upstream had moved contracts the Windows layer had not followed.
Fixes landed in local commits:

- `1d234886` builder responsiveness/stale-reuse: split-data and mods
  overlay signatures cover every file (same-size edits no longer reuse
  stale data); compile progress counts finished files; header mtimes
  cached, missing header forces rebuild; GUI log pump bounded/batched,
  button repaints skipped, cancel non-blocking; SDK canary scan closes
  files. Measured: dep check 0.035s → 0.014s (200 objects x 50 headers).
- `001435dd` gfx: BC-soft ASTC packing word-level (was bit-at-a-time),
  symmetric covariance, BC7 tables hoisted; texture discard madvises
  after releasing its lock and coalesces duplicate ranges. Measured
  single-thread 2048x2048 decode-to-ASTC, output hashes identical:
  BC7 159→88ms, BC3 119→71ms, BC1 67→37ms, BC2 118→70ms, BC5 17→6ms.
- `a50917a9` unblock vs upstream contracts: `win/proc_group_win.py`
  Windows process-group stand-in; driver names POSIX signals, keeps
  fork pools in-process (`DMSH_PROCS=0`, `DM_REWRITE_J=1` — slower,
  stated), forwards `rewrite(romfs/dlc_roms)`, builds `nx_extract`
  with dotnet cached by source sha, refuses Mac-host captures clearly;
  `build_app` honours/refuses `build_ipa.sh` env keys (multi-program,
  overlay, variant refuse; `DM_COPY_ROMFS=NO`, `GFXAPI=none`,
  `DM_SHADER_FILES` honoured; html/jit/romfs_programs packed; map
  order matches build_ipa.sh); shim replace-drop only on identical
  bytes; mods exefs-only + other-title trees skipped + IPS bounds;
  toolchain lookups cached; contract tests pin patch signatures.
- `7a6e8d84` tool-lock: Windows Metal (32023.850) is below upstream's
  minimum (32023.920), so the driver defaults allow-other-metal with
  own_compilers' untested-compiler note, and the shim forgives only
  the spirv-cross lock line (native Windows binary vs Mac fingerprint;
  translator/Metal lines still check). Doctor: Python 3.12+, zbic,
  Capstone 5.x, parallel version probes. Shader workers capped by RAM.
  Compile object key covers clang version + SDK identity.
- Runtime host: `front_progress` coalesced to one pending main-queue
  block with cached formatter (was one block + formatter per update);
  pad/keyboard input published before AppKit cursor work; rumble log
  env flag cached (getenv takes the libc environment lock).

Still open from the audits (ranked): NTFS pack reuse (APFS-only today,
every rebuild rewrites the IPA at RomFS scale) and `.idx` skip;
GUI staging copy on the UI thread + same-size staged-file identity;
link/sign redo and `macho_sign` whole-file hashing; emulator serial
scans in mods/oodle/glslc paths; runtime structural items needing
device A/B before touching — waiter indexing under the global sync
lock, FS path-lock scope + overlay negative cache, save-commit lock
scope, BC-soft partial re-upload, PSO prebuild budget on 6 GB devices,
all-interactive QoS vs sustained thermals. Present pacing itself lives
in `dm/gfx/nvn/nvn_mtl.m` and was not audited beyond upload call sites.

## Improvement pass (2026-12-20, after `d87e91e9`)

Ranked answers to "what can we do to improve it", biggest first, and what
landed:

1. **NTFS pack reuse** — done. `pack_ipa.py` reuse modes: APFS trusted
   fingerprint, NTFS/ReFS verified (fingerprint + CRC32 of the source
   against the old IPA's central directory, restat after), other file
   systems off. Stored entries are not reused on NTFS (verify+copy is
   more I/O than a fresh stored copy); the kept-prefix run stays
   APFS-clone-only, so NTFS rewrites the prefix but skips deflate.
   Measured synthetic 158 MiB: 0.97 s reuse vs 1.70 s full pack,
   identical archive hash. `os.pread` (absent on Windows) replaced.
2. **All cores minus one** — done. `win/cores.py`: `cpu_jobs()` =
   max(1, cores-1) for compile/shader/scan/hash work, `io_jobs()` =
   min(16, 2x cpu) for link/copy pools so the disk is not
   oversubscribed, RAM cap stays (~1 shader worker/GiB). One core is
   left for the OS and GUI. `NXW_CORES` overrides.
3. **Power distribution** — done, without fighting user settings: on
   battery (definite AC-offline) CPU jobs halve; the build process
   runs at BELOW_NORMAL priority on Windows (`NXW_PRIORITY=normal`
   opts out) so the desktop stays responsive; no affinity pinning —
   on hybrid P/E CPUs the Windows scheduler places threads better
   than a static mask, and `cores.hybrid_counts()` only reports the
   P/E split (doctor line). Power plan itself is never changed.
4. **No-change rebuild cost** — done: `Gen/` no longer wiped and
   generated files are write-if-changed (the wipe defeated the compile
   cache every build), `.incbin` deps tracked, source sidecar hashes
   for touched-identical files, `compat_rt.o` compile-if-stale, and a
   keyed link+sign cache (hit = hard link, no relink, no re-sign).
5. **GUI staging** — done: staging copies run off the UI thread with
   progress and cancel, chunked via `.partial` + rename; same-size
   staged files are identity-checked (samefile, or size+mtime_ns)
   instead of trusted by size alone.
6. **Serial scans** — done where cheap: mods module build IDs read
   from headers with lazy image load, Oodle decoder search single
   pass (32 MiB text 2.22 s -> 0.73 s), `glslc_done` header-only.
   `win/glslc_emu.py` is wired-dead but validated WIP (Portal), now
   quarantine-marked instead of deleted; git history is not the only
   copy of that knowledge. Fork-pool guardrails: preset
   `DMSH_PROCS>0` / `DM_REWRITE_J>1` clamp with a warning instead of
   crashing on Windows.
7. **Windows exe** — `win/build_exe.bat` (or `build_exe.ps1 -Clean`)
   builds `win/dist/nxnative-builder/nxnative-builder.exe`: PyInstaller
   onedir (onefile self-extraction is slow and AV-prone), no console,
   optimize=2, UPX off (AV/DLL risk), version info, pinned deps in
   `win/requirements-build.txt`, venv, import checks, smoke check.
   The exe is the GUI; the pipeline still needs this checkout and a
   system Python 3.12+ (it spawns scripts as programs). No `.ico`
   exists in the repo yet, so the exe carries the default icon.

Still open, ranked: real Windows end-to-end build + exe build on a
Windows PC (the only proof for kernel32 paths, PyInstaller output,
AV behaviour); spawn-pool extraction for `patch_nso` (single huge
module rewrites on one core; medium effort, byte-identical proof
needed); `dmsh_build` spawn extraction only if profiling shows
GIL-bound shader finishes; Oodle job sharding for UE archives;
runtime structural items needing device A/B (listed above); fork
merge-only deltas; translator invocation recon; README sync
paragraph rewrite.

## Verification done (Linux VM, 2026-12-20)

- `win/tests/test_win.py`: 14 ran, OK (3 skipped — Windows-only paths),
  including new contract tests; run twice, also with
  `-W error::ResourceWarning`.
- `dm/tools/tests/test_romfs_read.py`: 19 ran, 2 skipped, 1 error
  (environment: Python 3.12 has no `compression.zstd`; needs 3.14+ or
  `backports.zstd`). No failures.
- `py_compile` clean on all changed Python files; no conflict markers;
  no game files or keys in the diff.

Not verified: any actual Windows build, Mac build, iOS build, or device
run. No mingw cross-compiler on the VM; the builder targets Windows
Python + LLVM + Metal Tools, which only a Windows PC can exercise.

## GPU usage — only when needed (2026-12-20)

No step in this branch needs a GPU, and none opens one. The audit, step by step:

| Step | Tool | GPU? |
| --- | --- | --- |
| Shader translate/compile | `metal`, `metallib`, `metal-tt` (Metal Developer Tools for Windows), spirv-cross, glslangValidator, dmsh translator | No — offline compilers; source in, library out, on the CPU |
| Pipeline archive | `pso_offline.py` driving `metal-tt` | No — same offline compile |
| Host compile/link/sign | clang, ld64.lld, macho_sign | No |
| Extract/decode/pack | nx_extract, Oodle/LZ5 emulation, zip pack | No |
| GUI | tkinter (GDI) | No device opened; Windows' compositor may place the window on the integrated GPU. Idle polls at 400 ms and redraws nothing |
| Doctor | version probes + registry adapter names | No — names are read from the registry; no driver library is loaded, no adapter enumerated through a graphics API, so a sleeping discrete GPU is not woken by checking |

There is no CUDA, NVENC or ffmpeg path anywhere in `win/`. The guard that keeps it
that way is `win/gpu.py`: by default (`NXW_GPU=auto`, or `off`) build subprocesses
inherit `CUDA_VISIBLE_DEVICES=-1` and PRIME-offload-off, so no present or future tool
can wake the discrete GPU by accident, and the GUI exe registers Windows'
power-saving GPU preference for itself. `NXW_GPU=on` is the explicit opt-in for a
future GPU step; it leaves the environment untouched. A mistyped value falls back to
`auto`, never to `on`.

### Nvidia profile (GTX 1650 class)

Detection is registry name matching only (`gpu.nvidia_profile()`), never a CUDA
context or device open, so it is safe at startup and in the doctor. Known profiles
carry VRAM, compute capability and NVENC generation; an unlisted Nvidia card gets a
conservative 2 GiB profile. For the GTX 1650 (Turing, 4 GiB, compute 7.5, NVENC
gen 6):

- Shader compile parallelism stays CPU/RAM-sized (`cores.ram_capped_jobs()`, all
  cores minus one): the compilers hold system RAM, not VRAM, so the 4 GiB card is
  not the limit and is left alone entirely.
- If an opt-in GPU step ever lands, `gpu.gpu_jobs()` caps concurrent GPU contexts
  at one per 2 GiB of VRAM — 2 on the 1650 — so VRAM cannot be oversubscribed
  alongside the desktop, and it returns 0 unless `NXW_GPU=on`.
- NVENC: no video-encode path exists to prefer it in. If one is added, gen 6
  H.264/HEVC encode is the assumption, behind the same opt-in.
- Driver-friendliness is mostly absence: no adapter enumeration, no CUDA context,
  no graphics API in the builder, so there is nothing for the driver to schedule,
  and the discrete GPU can stay in its low-power state through a whole build.

Confirming on the PC: Task Manager → Performance → GPU (the discrete one) during a
build should show ~0% and no `nxnative-builder`/python entries under Processes'
GPU column; `win/doctor.py` prints the policy and detected profile.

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
