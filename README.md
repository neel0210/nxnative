<p align="center">
  <img src="docs/images/logo.png" width="180" alt="NXNative logo">
</p>

<h1 align="center">NXNative for Windows</h1>

<p align="center">
  Build <strong>nxnative</strong> IPAs on a <strong>Windows 10/11 PC — no Mac required</strong>.<br>
  Pick your own legally dumped game files and <code>prod.keys</code>, press <strong>Build IPA</strong>,
  and sideload the result to your iPhone or iPad.
</p>

<p align="center">
  <img src="docs/images/windows/gui-start.png" width="32%" alt="The builder window before picking files">
  <img src="docs/images/windows/gui-building.png" width="32%" alt="A build in progress: the button is the progress bar">
  <img src="docs/images/windows/gui-done.png" width="32%" alt="A finished build with its IPA">
</p>

## What this is

[nxnative](https://github.com/seedds/nxnative) is not an emulator: the game's own ARM64 code runs
directly on the Apple chip, and the Switch graphics are rebuilt on Metal. Upstream builds IPAs only
on a Mac with Xcode. This fork adds a complete Windows build path in [`win/`](win/) while changing
as little of upstream as possible, so it can keep following upstream's recent commits.

**Honest limit:** this project builds IPAs on Windows. It does **not** run games on Windows or on a
PC GPU — the games run on your iPhone or iPad, exactly as upstream intends.

This repository contains no games, no game files, no keys, and no firmware. You supply files you
dumped yourself from hardware and software you legally own. The project has no ties to Nintendo,
Apple, or any game publisher.

## Features

- **No Mac** — Metal Developer Tools for Windows, LLVM (clang, ld64.lld), and the iPhoneOS SDK
  extracted from `Xcode.xip` replace every macOS-only step.
- **Jet-black builder window** — pick game files and `prod.keys`, choose single IPA or
  app + data folder, press Build. The button is the progress bar; staging and builds run off the
  UI thread, so the window never freezes.
- **Windows executable** — `win\build_exe.bat` (or `./build.sh` in Git Bash) packages the
  builder GUI into an optimised `nxnative-builder.exe` (see [Quick start](#quick-start)).
- **Fast rebuilds** — verified pack reuse on NTFS, link/sign caching, compile caching, and
  write-if-changed generated files. A no-change rebuild does not redo finished work.
- **All cores minus one** — compile, shader, scan, and hash jobs use every CPU core except one,
  which stays free for Windows and the GUI. On battery, CPU jobs halve; builds run at
  below-normal priority so the desktop stays responsive. Your power plan is never touched.
  Override with `NXW_CORES` / `NXW_PRIORITY`.
- **GPU only when needed** — no build step needs the GPU (every shader tool is an offline CPU
  compiler), so by default nothing wakes your discrete GPU: build subprocesses run with CUDA
  hidden and PRIME offload off, and the GUI registers Windows' power-saving GPU preference.
  `NXW_GPU=on` is the explicit opt-in if a GPU step ever lands. Nvidia cards are detected from
  the registry only — no driver load, no wakeup — with a tuned profile for the GTX 1650
  (4 GB VRAM cap on any future GPU work).
- **A16 and older GPUs** — BC1–BC7 textures are transcoded on the CPU at upload, so games that
  close on upstream IPAs on these chips load here.
- **Small IPAs** — split builds: a small app IPA plus a data folder the app imports itself.
- **Memory guard** — Increased Memory Limit entitlement, texture memory saver, and an in-game
  HUD with fps, GPU time, and memory left.
- **Mods** — emulator-layout mods (`exefs` IPS / pchtxt, `romfs`) from a `mods` folder, applied
  after a build-ID check.
- **Linux too** — the same driver runs on Linux with native tools and Apple's Metal compiler
  under Wine: [win/LINUX.md](win/LINUX.md).

## Requirements

- **Windows 10 or 11 (x64)** with free disk space of about twice your game files plus 10 GB.
  Tools and SDK take about 5 GB more.
- **iPhone or iPad on iOS / iPadOS 26 or later.** A17 Pro or newer iPhones and M1 or newer iPads
  read BC textures on the GPU; A16 and older decode them on the CPU (slower loads, more memory).
- **Your own game dump** (NSP, XCI, NSZ, or XCZ: base game, plus update and DLC if you have them)
  and **your own `prod.keys`**.
- **A free Apple ID**, for two downloads from Apple and for signing with Sideloadly.

## Quick start

### 1. Install the tools

Open **PowerShell** and run:

```powershell
winget install --id LLVM.LLVM -e
winget install --id Microsoft.DotNet.SDK.10 -e
winget install --id KhronosGroup.VulkanSDK -e
winget install --id Meta.Zstandard -e
python -m pip install lz4 capstone fonttools pillow "backports.zstd; python_version < '3.14'"
```

Python 3.12 or later from [python.org](https://www.python.org/downloads/) — tick
"Add python.exe to PATH" during install.

### 2. Download two files from Apple

Sign in at [developer.apple.com/download](https://developer.apple.com/download/all/) with your
Apple ID:

1. **Metal Developer Tools for Windows** (5.x or 6.x) — install it anywhere.
2. **Xcode 26 or 27** (`Xcode_27.1.xip`, about 2 GB) — only its iPhoneOS SDK is used. Extract it
   once from the repository folder:

   ```powershell
   python win\sdk\extract_xip.py E:\ProjectIOS\Xcode_27.1.xip
   ```

   The SDK lands in `win\sdk\out\iPhoneOS.sdk`. Apple's Xcode and Apple SDKs Agreement covers
   these files; read it before using them on non-Apple hardware.

### 3. Get the repository and point it at the tools

```powershell
git clone https://github.com/neel0210/nxnative.git
cd nxnative
```

Copy `win\toolchain.example.json` to `win\toolchain.json` and fix the paths. Tools in their
default install folders are found without it. Every key can also be set as an environment
variable `NXW_<KEY>`, for example `NXW_IOS_SDK`.

### 4. Download & setup all dependencies

In the GUI, press **Download & Setup All** (Doctor / environment panel), or run:

```powershell
python win\setup_all.py
```

It installs every winget/pip dependency, then handles the two Apple downloads:
Apple requires a free Apple ID sign-in for Xcode and Metal Developer Tools and
offers no public mirror or package-manager route, so the script opens the exact
Apple download pages, you sign in once and click download for each, and it watches
your Downloads folder, extracts the iPhoneOS SDK, runs the Metal installer, writes
`win\toolchain.json`, and rechecks with the doctor. Re-running resumes where it
stopped. Already downloaded them? `python win\setup_all.py --xip <Xcode.xip> --metal-exe <installer.exe>`.

### 5. Check everything

```powershell
python win\doctor.py
```

Every line should read `[ok ]`, ending with `everything a build needs is there`. The doctor also
reports the core/power policy and the detected GPU profile.

### 6. Build an IPA

**With the window:** double-click **`Build-IPA-GUI.bat`**, pick your game files and `prod.keys`,
choose the package type, and press **Build IPA**.

**As an executable:** build the optimised GUI exe once, then run it:

```powershell
win\build_exe.bat
win\dist\nxnative-builder\nxnative-builder.exe
```

In Git Bash (or on Linux/macOS, where it produces a native binary for that OS instead —
PyInstaller cannot cross-compile), the same build is:

```sh
./build.sh            # add --clean for a full rebuild, --python PATH to pick the Python
```

The exe is the builder window; it drives this repository checkout (found beside/above the exe,
or via `NXW_REPO`) under your PC's Python 3.12+ (`NXW_PYTHON` names it). It is unsigned, so
Windows SmartScreen may ask once.

**From a terminal:**

```powershell
python win\build_ipa_windows.py "E:\Games\MarioWonder" -k "E:\Games\prod.keys"
```

One game per folder. The IPA appears in that folder; the `<title ID>_build\` work folder stays
beside it so later builds reuse the shader cache. `-h` lists all options (`-o`, `--app-name`,
`--bundle-id`, `-l`, `--split-data`, `--entitlements` / `--no-entitlements`, and more).

### 6. Install on your iPhone or iPad

1. Install **[Sideloadly](https://sideloadly.io/)** on Windows (with iTunes and iCloud from
   Apple's website, not the Microsoft Store versions).
2. Connect the device, drag the `.ipa` onto Sideloadly, enter your Apple ID, press **Start**.
   Leave Sideloadly's *Bundle ID* and *App Name* fields empty.
3. In *Advanced options*, enable **Increased Memory Limit** when offered — bigger games need it.
4. On the device: **Settings → Privacy & Security → Developer Mode** on, restart, then trust
   your Apple ID under **Settings → General → VPN & Device Management**.
5. Open the app and press **Play**. With a free Apple ID, re-sign every 7 days.

## Performance and power policy

| Policy | Default | Override |
|---|---|---|
| CPU jobs (compile / shader / scan / hash) | all cores minus one | `NXW_CORES` |
| IO jobs (link / copy pools) | capped so the disk is not oversubscribed | — |
| On battery | CPU jobs halve | — |
| Build priority | below normal, desktop stays responsive | `NXW_PRIORITY=normal` |
| GPU | never woken; CUDA hidden from build tools | `NXW_GPU=on` |
| Shader workers | CPU/RAM-sized (compilers hold system RAM, not VRAM) | — |

No affinity pinning: Windows' hybrid P/E-core scheduler places threads better than a static
mask. Your power plan is never read for changes or modified.

## Status and honest limits

- Builds the same kind of IPA as upstream, from a Windows PC. Games verified with this fork
  include Tears of the Kingdom and Balatro on an A16 iPad; upstream's tested list is in
  [README.nxnative.md](README.nxnative.md) and [dm/games/README.md](dm/games/README.md#games).
- Some games compile shaders only at run time; those are captured on your device with a
  capture IPA, then rebuilt — the build prints the exact steps when this applies.
- Games without an upstream profile get a provisional profile; the IPA is a best effort and may
  not boot.
- Use the game version upstream tested. Other versions build, but profile fixes (60 fps
  patches and others) may not apply, and the build says so.
- Full engineering status, audit results, and ranked open items: [PORTING_WINDOWS.md](PORTING_WINDOWS.md).

## Troubleshooting

| Symptom | What to do |
|---|---|
| `doctor.py` shows `MISSING` | Install what the `get it:` line names, or set its path in `win\toolchain.json`. |
| "shaders are captured on your device" | Follow the three steps the message prints: capture IPA, play to the title screen, copy the capture folder back, build again. |
| `[RED] this IPA uses vX, which game profile … was not brought up on` | Add the update named in upstream's games table and build again. |
| The app closes right after *Play* | Check `log.txt` in the game's folder in the Files app; [docs/agents/symptoms.md](docs/agents/symptoms.md) indexes known messages. |
| A stage failed | Its full log is in `<title ID>_build\logs\` next to the game files. |
| SmartScreen warns about the exe | It is unsigned and built by you from this source; choose "More info → Run anyway", or use `Build-IPA-GUI.bat` instead. |

## Repository layout

| Path | What it is |
|---|---|
| `Build-IPA-GUI.bat` | starts the builder window |
| `win/gui.pyw` | the jet-black builder window (Tkinter) |
| `build.sh` | same exe build from Git Bash / Linux / macOS (`--clean`, `--python PATH`) |
| `win/build_exe.bat` / `win/build_exe.ps1` | builds the optimised `nxnative-builder.exe` |
| `win/build_ipa_windows.py` | the Windows driver around upstream's NSP pipeline |
| `win/build_app.py` | the app build that replaces `build_ipa.sh` / Xcode |
| `win/cores.py`, `win/gpu.py` | core/power policy and GPU policy |
| `win/doctor.py` | toolchain and policy check |
| `win/LINUX.md` | building on Linux, step by step |
| `win/README.md` | technical notes on the port |
| `PORTING_WINDOWS.md` | status, audits, and ranked open items |
| everything else | upstream nxnative ([README.nxnative.md](README.nxnative.md)) |

## Credits

- **[seedds/nxnative](https://github.com/seedds/nxnative)** — the original project: NSO rewriter,
  Horizon HLE host, NVN-to-Metal translation, game profiles, and everything it builds on
  (Ryujinx, Atmosphère, yuzu, LibHac, SPIRV-Cross, glslang, deko3d; see
  [README.nxnative.md](README.nxnative.md#acknowledgements)).
- **[zenvyzenshiro/NXNativeWindows](https://github.com/zenvyzenshiro/NXNativeWindows)** — the
  original Windows builder this fork's `win/` path is based on.
- **Apple's** Metal Developer Tools for Windows and iPhoneOS SDK are downloaded by each user
  under Apple's terms and are not part of this repository.
- **[LLVM](https://llvm.org/)** builds the app on Windows and Linux;
  **[Wine](https://www.winehq.org/)** runs Apple's Metal compiler on Linux.

## License

MIT, as upstream — see [LICENSE](LICENSE).

## Legal notice

This is an independent, unofficial developer tool for interoperability and preservation
research. It is not affiliated with, endorsed by, or sponsored by Nintendo, Apple, or any game
publisher. All trademarks and game titles belong to their owners and are named only to describe
compatibility.

This repository contains no games, no game files, no keys, no firmware, and no means of
bypassing copy protection. You must supply files you dumped yourself from hardware and software
you legally own. Do not use this project to obtain or share copyrighted material, and do not
open issues asking for game files or keys.
