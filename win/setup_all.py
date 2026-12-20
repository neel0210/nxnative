#!/usr/bin/env python3
"""Download & setup ALL nxnative Windows dependencies, as one-click as legitimately possible.

What is automatic:
  - winget installs: Python 3.12, .NET SDK 10, LLVM, zstd, Vulkan SDK (spirv-cross/glslang)
  - pip installs: lz4, capstone 5, fonttools, zbic, backports.zstd, pillow, unicorn
  - iPhoneOS SDK: once Xcode_<ver>.xip is in Downloads (or passed with --xip), it is
    extracted (win/sdk/extract_xip.py) and written into win/toolchain.json
  - Metal Developer Tools: once the installer .exe is in Downloads (or --metal-exe),
    it is run, then the install folder is located and written into win/toolchain.json
  - final doctor recheck; exit 0 only when every required check is green

What cannot be automatic (Apple's rules, no workaround): the two Apple downloads
themselves sit behind a free Apple ID sign-in at developer.apple.com/download.
There is no public direct link, winget/choco/scoop package, or legitimate mirror
for Xcode.xip or Metal Developer Tools for Windows. So this script opens the exact
Apple search pages in your browser, you sign in once and click download for each,
and the script watches your Downloads folder, then does everything after that.
State is saved (win/.setup-state.json) so re-running resumes instead of redoing.

Usage: python win/setup_all.py [--xip PATH] [--metal-exe PATH] [--no-browser]
       [--watch-seconds N] [--dry-run]
"""
import argparse, json, os, shutil, subprocess, sys, time, urllib.request, webbrowser
from pathlib import Path

WIN = Path(__file__).resolve().parent
REPO = WIN.parent
STATE = WIN / '.setup-state.json'
CONFIG = WIN / 'toolchain.json'
WINDOWS = os.name == 'nt'

APPLE_XCODE_URL = 'https://developer.apple.com/download/all/?q=xcode'
APPLE_METAL_URL = 'https://developer.apple.com/download/all/?q=metal%20developer%20tools%20for%20windows'
XCODE_RELEASES_JSON = 'https://xcodereleases.com/data.json'

WINGET = [('Python 3.12', 'Python.Python.3.12'), ('.NET SDK 10', 'Microsoft.DotNet.SDK.10'),
          ('LLVM (clang + ld64.lld)', 'LLVM.LLVM'), ('zstd', 'Meta.Zstandard'),
          ('Vulkan SDK (spirv-cross, glslang)', 'KhronosGroup.VulkanSDK')]
PIP = ['lz4', 'capstone>=5,<6', 'fonttools', 'zbic', 'backports.zstd', 'pillow', 'unicorn']


def log(msg): print(msg, flush=True)


def load_state():
    try: return json.loads(STATE.read_text(encoding='utf-8'))
    except (OSError, ValueError): return {}


def save_state(st):
    # Atomic: a crash/power cut mid-write must not corrupt resume state.
    tmp = STATE.with_suffix('.tmp')
    tmp.write_text(json.dumps(st, indent=1), encoding='utf-8')
    os.replace(tmp, STATE)


def run(cmd, dry=False, retries=1, timeout=None):
    """Run streaming to the GUI log; retry transient failures with backoff.
    A missing executable is a clean 127, never a traceback that kills setup."""
    for attempt in range(1, retries + 1):
        log('$ ' + ' '.join(str(c) for c in cmd) + (f'  (attempt {attempt}/{retries})' if retries > 1 else ''))
        if dry: return 0
        try:
            rc = subprocess.run([str(c) for c in cmd], timeout=timeout).returncode
        except FileNotFoundError as e:
            log(f'[!] not found: {e.filename or cmd[0]}'); return 127
        except subprocess.TimeoutExpired:
            log(f'[!] timed out after {timeout}s'); rc = 124
        if rc == 0 or attempt == retries: return rc
        wait = 5 * attempt
        log(f'[!] exited {rc}; retrying in {wait}s…'); time.sleep(wait)
    return rc


def is_admin():
    if not WINDOWS: return False
    try:
        import ctypes; return bool(ctypes.windll.shell32.IsUserAnAdmin())
    except Exception: return False


def downloads_dir():
    return Path.home() / 'Downloads'


def find_download(patterns, extra_dirs=()):
    """Newest file matching any glob in Downloads (+extra dirs), ignoring partial downloads."""
    hits = []
    for d in [downloads_dir(), *extra_dirs]:
        if d.is_dir():
            for pat in patterns:
                hits += [p for p in d.glob(pat)
                         if p.suffix.lower() not in ('.crdownload', '.part', '.download')
                         and p.stat().st_size > 0
                         and not any(Path(str(p) + ext).exists() for ext in ('.crdownload', '.part'))]
    return max(hits, key=lambda p: p.stat().st_mtime) if hits else None


def latest_xcode_hint():
    """Exact current Xcode 26/27 filename + Apple-hosted URL from xcodereleases.com metadata.
    The URL still needs Apple ID sign-in; this only tells the user precisely what to click."""
    try:
        with urllib.request.urlopen(XCODE_RELEASES_JSON, timeout=20) as r:
            data = json.loads(r.read())
        best = None
        for rel in data:
            v = (rel.get('version') or {}).get('number', '')
            if v.split('.')[0] in ('26', '27') and (rel.get('links') or {}).get('download'):
                dl = rel['links']['download']; url = dl.get('url') if isinstance(dl, dict) else dl
                if best is None or v > best[0]: best = (v, url)
        return best
    except Exception as e:
        log(f'(could not fetch xcodereleases.com metadata: {e})')
        return None


def write_config(**kw):
    cfg = {}
    try: cfg = json.loads(CONFIG.read_text(encoding='utf-8'))
    except (OSError, ValueError): pass
    cfg.update({k: str(v) for k, v in kw.items() if v})
    CONFIG.write_text(json.dumps(cfg, indent=1), encoding='utf-8')
    log(f'wrote {CONFIG}: {cfg}')


def wait_for(patterns, seconds, label):
    """Watch Downloads for a finished file; returns Path or None. Polls, never busy-waits."""
    deadline = time.time() + seconds
    last_size = {}
    while time.time() < deadline:
        p = find_download(patterns)
        if p:
            size = p.stat().st_size
            if last_size.get(p) == size and size > 0:
                return p  # size stable across two polls = download finished
            last_size[p] = size
            log(f'  downloading {p.name}: {size // 1048576} MiB so far…')
        time.sleep(5)
    log(f'  timed out waiting for {label}; re-run setup to resume (state saved)')
    return None


def setup_apple(args, st):
    sys.path.insert(0, str(WIN))
    import toolchain as tc

    # --- iPhoneOS SDK from Xcode.xip ---
    if tc.ios_sdk():
        log(f'[ok] iPhoneOS SDK already present: {tc.ios_sdk()}')
    else:
        xip = Path(args.xip) if args.xip else find_download(['Xcode*.xip', 'Xcode*.xip.aea'])
        if not xip:
            hint = latest_xcode_hint()
            if hint: log(f'Latest Xcode for this builder: {hint[0]} — Apple-hosted file: {hint[1]}')
            log('Apple requires a free Apple ID sign-in for Xcode; no public mirror exists.')
            log(f'Opening {APPLE_XCODE_URL} — sign in, download Xcode 26 or 27 (.xip, Apple silicon build is smaller).')
            if not args.no_browser and not args.dry_run: webbrowser.open(APPLE_XCODE_URL)
            xip = wait_for(['Xcode*.xip'], args.watch_seconds, 'Xcode .xip') if not args.dry_run else None
        if xip:
            log(f'Extracting iPhoneOS SDK from {xip} (streams the archive, writes only the SDK)…')
            rc = run([sys.executable, WIN / 'sdk' / 'extract_xip.py', xip], dry=args.dry_run)
            sdk = tc.ios_sdk() if rc == 0 else None
            if sdk: write_config(ios_sdk=sdk); st['ios_sdk'] = str(sdk)
            else: log('[!] SDK extraction did not produce an SDK folder; see output above')
        else:
            st['pending'] = 'xcode-xip'

    # --- Metal Developer Tools for Windows ---
    if tc.metal_tools_root():
        log(f'[ok] Metal Developer Tools already present: {tc.metal_tools_root()}')
    else:
        exe = Path(args.metal_exe) if args.metal_exe else find_download(
            ['Metal*Developer*Tools*.exe', 'Metal_Developer_Tools*.exe', 'MetalDeveloperTools*.exe'])
        if not exe:
            log('Apple requires a free Apple ID sign-in for Metal Developer Tools; no public mirror exists.')
            log(f'Opening {APPLE_METAL_URL} — sign in, download "Metal Developer Tools for Windows" (5.x or 6.x).')
            if not args.no_browser and not args.dry_run: webbrowser.open(APPLE_METAL_URL)
            exe = wait_for(['Metal*Tools*.exe'], args.watch_seconds, 'Metal Developer Tools installer') if not args.dry_run else None
        if exe:
            log(f'Running Metal Developer Tools installer: {exe}')
            run([exe], dry=args.dry_run)  # interactive installer; user clicks through once
            root = tc.metal_tools_root()
            if root: write_config(metal_tools=root); st['metal_tools'] = str(root)
            else: log('[!] installer finished but install folder not found; set "metal_tools" in win/toolchain.json')
        else:
            st['pending'] = 'metal-tools'
    save_state(st)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--xip'); ap.add_argument('--metal-exe')
    ap.add_argument('--no-browser', action='store_true')
    ap.add_argument('--watch-seconds', type=int, default=3600)
    ap.add_argument('--dry-run', action='store_true')
    ap.add_argument('--skip-packages', action='store_true')
    args = ap.parse_args()
    st = load_state()
    total = 4
    if not args.skip_packages:
        log(f'[1/{total}] winget packages' + ('' if is_admin() else ' (not elevated: user-scope installs, elevation only if a package demands it)'))
        if WINDOWS and shutil.which('winget'):
            for i, (name, wid) in enumerate(WINGET, 1):
                if st.get(f'winget:{wid}'): log(f'[ok] ({i}/{len(WINGET)}) {name} (done earlier)'); continue
                log(f'[{i}/{len(WINGET)}] installing {name}…')
                base = ['winget', 'install', '--id', wid, '-e', '--source', 'winget', '--silent',
                        '--disable-interactivity', '--accept-package-agreements', '--accept-source-agreements']
                rc = run(base, dry=args.dry_run, retries=3, timeout=1800)
                if rc not in (0, -1978335189) and not is_admin():
                    # Some installers demand elevation machine-wide; user scope avoids UAC entirely.
                    log(f'[!] {name}: retrying with --scope user (no elevation needed)')
                    rc = run(base + ['--scope', 'user'], dry=args.dry_run, retries=2, timeout=1800)
                if rc in (0, -1978335189): st[f'winget:{wid}'] = True; save_state(st)  # ok / already up to date
                else: log(f'[!] {name}: winget exited {rc} (continuing; doctor will tell the truth)')
        else:
            log('(winget not available here; skipping — install the packages manually, see README)')
        log(f'[2/{total}] pip packages')
        pip_ok = True
        for i, pkg in enumerate(PIP, 1):
            log(f'[{i}/{len(PIP)}] pip {pkg}…')
            rc = run([sys.executable, '-m', 'pip', 'install', '--upgrade', '--quiet',
                      '--disable-pip-version-check', '--retries', '5', '--timeout', '60', pkg],
                     dry=args.dry_run, retries=3, timeout=900)
            if rc != 0:
                pip_ok = False
                log(f'[!] pip {pkg} exited {rc} (continuing; doctor will tell the truth)')
        if pip_ok: st['pip'] = True; save_state(st)
    log(f'[3/{total}] Apple downloads (Xcode SDK + Metal Developer Tools)')
    setup_apple(args, st)
    log(f'[4/{total}] doctor recheck')
    rc = run([sys.executable, WIN / 'doctor.py'])  # always real: dry-run must not fake green
    if rc == 0: log('ALL DEPENDENCIES READY — doctor is green.')
    else: log('Some items still missing (see doctor above). Fix/sign in/download, then re-run: setup resumes.')
    return rc


if __name__ == '__main__':
    sys.exit(main())
