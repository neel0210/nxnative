#!/usr/bin/env python3
# Windows replacement for dm/ios/tools/build_ipa.sh: the same unsigned all-in-one IPA (rewritten modules compiled into the executable, iOS shader libraries at DmIOS.app/msl,
# add-on content at DmIOS.app/aoc, the RomFS at DmIOS.app/romfs), built without Xcode:
#   xcodegen + xcodebuild   → LLVM clang (-target arm64-apple-ios26.0 -isysroot <iPhoneOS SDK>) per source file, linked by ld64.lld
#   Launcher.swift (SwiftUI) → win/ios/Launcher.m (UIKit, same dm_show_launcher contract), so no Swift toolchain is needed
#   actool (asset catalog)  → loose PNG icons named in CFBundleIcons (Pillow scales the game's icon.jpg)
#   sips / plutil           → Pillow / plistlib
#   make -n -B dmhost       → the source list of dm/host/Makefile, reproduced in host_sources() (checked against the Makefile text so an upstream change is noticed)
# Inputs: the same environment as build_ipa.sh (GAME, W, PATCHED, ROMFS, MSL_IOS, AOC, GFXAPI, DM_DISPLAY_NAME, DM_APP_VERSION, DM_BUNDLE_ID, DM_SHOW_FPS, DM_LANG, DM_ENV_FILE, DM_ICON, STD_FONT).
# Usage: win/build_app.py [output.ipa]   (--prepare-xcode is a Mac-only mode)
# It never signs: the sideloading tool (Sideloadly, AltStore, ...) signs the IPA, as with the upstream build.
import concurrent.futures as cf, hashlib, json, os, plistlib, re, shutil, subprocess, sys, time
from pathlib import Path
WIN = Path(__file__).resolve().parent
sys.path.insert(0, str(WIN))
import cores, toolchain as tc

REPO = tc.REPO
DM = REPO / 'dm'
IOS = DM / 'ios'
HOST = DM / 'host'
sys.path.insert(0, str(DM / 'tools'))
import romfs as rfs   # the RomFS as a folder or as one DMROMFS1 image (nx_extract --romfs-image), read alike


def t(msg): print(f'[{time.strftime("%H:%M:%S")}] {msg}', flush=True)
def die(msg): t(f'FAIL: {msg}'); sys.exit(1)


def py(*args, env=None, capture=True):
    r = subprocess.run([sys.executable, *map(str, args)], capture_output=capture, text=True, env=env)
    if r.returncode: die(f'{Path(str(args[0])).name} {" ".join(map(str, args[1:]))}: {(r.stderr or r.stdout or "").strip()[-2000:]}')
    return (r.stdout or '').strip() if capture else ''


# ---- dm/host/Makefile, reproduced ----
def host_sources(game_h_dir):
    """(sources, include dirs) from dm/host/Makefile's SRC and GFX lines, parsed (not exact-matched, so upstream additions flow in), plus the libvpx sources; include order of the host's link line, then libvpx's"""
    mk = (HOST / 'Makefile').read_text(encoding='utf-8')
    def line(name):
        m = re.search(rf'^{name}=(.*)$', mk, re.M)
        if not m: die(f'dm/host/Makefile has no {name}= line: update host_sources() in win/build_app.py')
        return m.group(1)
    def expand(text):
        # tokens in order; $(sort $(wildcard pat...)) expands sorted, plain names keep position
        out, i = [], 0
        for m in re.finditer(r'\$\(sort\s+\$\(wildcard\s+([^)]+)\)\)|(\S+)', text):
            if m.group(1):
                got = []
                for one in m.group(1).split():
                    got += list((HOST / one).parent.glob(Path(one).name))
                out += sorted(got, key=lambda p: os.path.relpath(p, HOST).replace('\\', '/'))
            elif m.group(2) not in ('$(sort', ')'):
                out.append(HOST / m.group(2))
        return out
    src = expand(line('SRC'))
    gfx = sorted(expand(line('GFX')), key=lambda p: os.path.relpath(p, HOST).replace('\\', '/'))   # make's $(sort) orders the words as text
    vpx = DM / 'third_party/libvpx'
    vpx_src = sorted(vpx.rglob('*.c'), key=lambda p: p.as_posix())
    incs = [DM / 'gfx/nvn/include', DM / 'third_party/vulkan-headers/include', game_h_dir, vpx,
            DM / 'third_party/dav1d/include', DM / 'third_party/opus/include', DM / 'third_party/stb_vorbis', vpx / 'config']
    files = []
    for s in src + gfx + vpx_src:
        s = s.resolve()
        if s.stem.endswith('_mac'): continue   # Mac-only sources (front_mac.m): front_ios.m implements front.h
        if s.parent == (IOS / 'Sources').resolve(): continue   # iOS sources the host borrows are compiled once, as iOS sources
        if s not in files: files.append(s)
    dirs = []
    for s in files:
        if s.parent not in dirs: dirs.append(s.parent)
    return files, [Path(i).resolve() for i in incs] + [d for d in dirs if d not in incs]


FRAMEWORKS_BASE = ['QuartzCore', 'Metal', 'GameController', 'CoreHaptics', 'AudioToolbox', 'VideoToolbox', 'CoreMedia', 'CoreVideo', 'ImageIO', 'UniformTypeIdentifiers',   # dm/host/Makefile minus Cocoa
                   'UIKit', 'Foundation', 'CoreGraphics', 'CoreFoundation']   # what the UIKit side and the launcher use (Xcode would add UIKit through Swift / module autolinking)
IMPORT = re.compile(r'^\s*#\s*(?:import|include)\s*<(\w+)/', re.M)


def frameworks(sdk, files):
    fw_dir = sdk / 'System/Library/Frameworks'
    out = list(FRAMEWORKS_BASE)
    for f in files:
        if f.suffix not in ('.m', '.c', '.h'): continue
        for name in IMPORT.findall(f.read_text(encoding='utf-8', errors='replace')):
            if name not in out and (fw_dir / f'{name}.framework').is_dir(): out.append(name)
    return [n for n in out if (fw_dir / f'{n}.framework').is_dir()]


# ---- compile + link ----
def write_if_changed(path, data):
    """Write data (str or bytes) only when it differs from what is there, keeping the
    mtime of an unchanged generated file: a regenerated header or embed.S with the same
    bytes must not recompile everything that includes it. Returns True when written."""
    if isinstance(data, str): data = data.encode('utf-8')
    path = Path(path)
    try:
        if path.read_bytes() == data: return False
    except OSError:
        pass
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(path.name + '.tmp')
    tmp.write_bytes(data); os.replace(tmp, path)
    return True


def _sha256_file(path):
    h = hashlib.sha256()
    with open(path, 'rb') as f:
        for chunk in iter(lambda: f.read(1 << 20), b''): h.update(chunk)
    return h.hexdigest()


_CLANG_INFO = {}
def clang_info(clang):
    """(version line, resource dir or None) for a clang, probed once per process: the
    compile stamp, the compat_rt decision and the link cache key all need it, and each
    probe is a process start on Windows."""
    key = str(clang)
    if key not in _CLANG_INFO:
        r = subprocess.run([key, '--version'], capture_output=True, text=True)
        version = (r.stdout.splitlines() or [''])[0]
        r = subprocess.run([key, '-print-resource-dir'], capture_output=True, text=True)
        res = Path(r.stdout.strip()) if r.returncode == 0 and r.stdout.strip() else None
        _CLANG_INFO[key] = (version, res)
    return _CLANG_INFO[key]


def parse_depfile(text):
    """The dependencies of a compiler .d file. Robust to the Windows shapes: a drive
    colon in the target (C:/.../x.o: deps) is not the separator, escaped spaces in paths
    (C:/Program\\ Files/...) stay inside their token, and backslash-newline continuations
    join. The separator is the first unescaped colon followed by whitespace."""
    text = text.replace('\\\r\n', ' ').replace('\\\n', ' ')
    m = re.search(r'(?<!\\):(?=[ \t]|$)', text)
    body = text[m.end():] if m else text
    deps, tok, i = [], '', 0
    while i < len(body):
        c = body[i]
        if c == '\\' and i + 1 < len(body) and body[i + 1] in ' \\:#$':
            tok += body[i + 1]; i += 2; continue
        if c in ' \t\r\n':
            if tok: deps.append(tok); tok = ''
            i += 1; continue
        tok += c; i += 1
    if tok: deps.append(tok)
    return deps


_DEP_MTIME_NS = {}
def _dep_mtime_ns(dep):
    if dep not in _DEP_MTIME_NS:
        try: _DEP_MTIME_NS[dep] = os.stat(dep).st_mtime_ns
        except OSError: _DEP_MTIME_NS[dep] = float('inf')   # gone: rebuild, so the missing header is reported by the compiler
    return _DEP_MTIME_NS[dep]


def dep_newer(o, obj_mtime_ns=None, exclude=()):
    """True when a header the object was built from (its .d file) is newer than the
    object, at nanosecond resolution (a header rewritten inside the same second as the
    object is still a change). Header mtimes are cached for the run: the same SDK/host
    headers appear in nearly every .d file, and stat-ing each one per object made an
    up-to-date rebuild check thousands of files. exclude names inputs checked by hash
    instead (the source itself, which the depfile also lists, and .incbin files): a
    touch with identical bytes must not fail here before the hash check runs."""
    d = o.with_suffix('.d')
    if not d.exists(): return True
    mt = obj_mtime_ns if obj_mtime_ns is not None else o.stat().st_mtime_ns
    skip = {os.path.normcase(os.path.abspath(str(p))) for p in exclude}
    return any(_dep_mtime_ns(dep) > mt for dep in parse_depfile(d.read_text(errors='replace'))
               if os.path.normcase(os.path.abspath(dep)) not in skip)


_INCBIN = re.compile(r'\.incbin\s+"([^"]*)"')
_INCBIN_CACHE = {}
def incbin_deps(source):
    """Files a .S source embeds with .incbin. The depfile does not name them (the
    assembler, not the preprocessor, reads them), so without this a rewritten module
    would leave a stale embed object linked into the app."""
    source = Path(source)
    if source.suffix not in ('.S', '.s'): return []
    try: st = source.stat(); key = (str(source), st.st_size, st.st_mtime_ns)
    except OSError: return []
    if key not in _INCBIN_CACHE:
        out = []
        for raw in _INCBIN.findall(source.read_text(encoding='utf-8', errors='replace')):
            p = Path(raw.replace('\\', '/'))
            out.append(p if p.is_absolute() else (source.parent / p))
        _INCBIN_CACHE[key] = list(dict.fromkeys(out))
    return _INCBIN_CACHE[key]


def _sidecar(o): return o.with_suffix('.src.json')


def _read_sidecar(o):
    try: return json.loads(_sidecar(o).read_text(encoding='utf-8'))
    except (OSError, ValueError): return {}


def _write_sidecar(o, source, incbins, hash_incbins, preserve=None):
    """Record [size, mtime_ns, sha256] of the source and its .incbin inputs beside the
    object, so a later touch with identical bytes is recognised instead of recompiled.
    preserve maps an incbin path to a hash already known (a refresh after a touch);
    hash_incbins False with nothing preserved records the hash as unknown, deferring a
    read of what can be a very large embedded module until it actually changes."""
    def entry(p, sha):
        try: st = Path(p).stat()
        except OSError: return None
        return [st.st_size, st.st_mtime_ns, sha]
    preserve = preserve or {}
    data = {'src': entry(source, _sha256_file(source))}
    data['incbin'] = {}
    for p in incbins:
        sha = preserve.get(str(p))
        if sha is None and hash_incbins:
            try: sha = _sha256_file(p)
            except OSError: sha = None
        e = entry(p, sha)
        if e: data['incbin'][str(p)] = e
    try: write_if_changed(_sidecar(o), json.dumps(data, sort_keys=True))
    except OSError: pass   # a sidecar is an optimisation; losing it only costs a recompile


def _input_fresh(path, obj_mtime_ns, record):
    """One compile input against its sidecar record: fresh when no newer than the object
    (a size change at an older mtime still counts as changed), or when newer but the
    bytes hash to the recorded value (touched, not edited)."""
    try: st = Path(path).stat()
    except OSError: return False
    if record and record[0] != st.st_size: return False
    if st.st_mtime_ns <= obj_mtime_ns: return True
    return bool(record and len(record) > 2 and record[2] and _sha256_file(path) == record[2])


def _obj_fresh(source, o):
    if not o.exists(): return False
    omt = o.stat().st_mtime_ns
    incbins = incbin_deps(source)
    if dep_newer(o, omt, exclude=[source, *incbins]): return False
    side = _read_sidecar(o)
    recorded = side.get('incbin') or {}
    if not _input_fresh(source, omt, side.get('src')): return False
    if any(not _input_fresh(p, omt, recorded.get(str(p))) for p in incbins): return False
    # Fresh. Establish or refresh the sidecar (a touch that hashed equal gets its new
    # mtime recorded, so the next build does not hash again). A legacy object with no
    # sidecar hashes its source now but defers incbin hashes: reading every embedded
    # module on the first upgraded no-op build would be a surprise cost. A sidecar that
    # already records the current mtimes is left alone, hash included.
    def recorded_mtime(path, record):
        try: return bool(record) and record[1] == Path(path).stat().st_mtime_ns
        except OSError: return False
    if side and recorded_mtime(source, side.get('src')) and all(recorded_mtime(p, recorded.get(str(p))) for p in incbins):
        return True
    preserve = {p: r[2] for p, r in recorded.items() if r and len(r) > 2 and r[2]}
    _write_sidecar(o, source, incbins, hash_incbins=False, preserve=preserve)
    return True


def compile_all(clang, sdk, files, incs, obj_dir, extra_defs):
    target = f'arm64-apple-ios{tc.setting("ios_deployment", tc.IOS_DEPLOYMENT)}'
    # The object key covers the compiler and SDK identity, not only flags: a clang upgrade or an
    # SDK swapped in place at the same path must not link stale objects
    stamp = clang_info(clang)[0] + '\0' + '\0'.join(tc.sdk_settings(sdk))
    common = ['-target', target, '-isysroot', str(sdk), '-Os', '-mcpu=apple-a18', '-w', '-fno-common', '-DNS_BLOCK_ASSERTIONS=1', *extra_defs] + [f'-I{i}' for i in incs]
    obj_dir.mkdir(parents=True, exist_ok=True)
    jobs, objs = [], []
    for f in files:
        if f == (HOST / 'main.c').resolve(): flags = common + ['-std=gnu11', '-Dmain=dm_main']   # the host's main, started by main.m (project.yml compilerFlags)
        elif f.suffix == '.c': flags = common + ['-std=gnu11']
        elif f.suffix == '.m': flags = common + ['-std=gnu11', '-fobjc-arc']
        elif f.suffix == '.S': flags = common
        else: continue
        key = hashlib.sha256((str(f) + '\0' + '\0'.join(flags) + '\0' + stamp).encode()).hexdigest()[:12]
        o = obj_dir / f'{f.stem}-{key}.o'
        objs.append(o)
        if _obj_fresh(f, o): continue
        jobs.append((f, o, flags))
    workers = cores.cpu_jobs()
    t(f'compile: {len(jobs)} of {len(objs)} files (clang {target}, {workers} job(s))')
    def one(j):
        f, o, flags = j
        d = o.with_suffix('.d')
        r = subprocess.run([str(clang), *flags, '-MMD', '-MF', str(d), '-c', str(f), '-o', str(o) + '.tmp'], capture_output=True, text=True)
        if r.returncode == 0:
            os.replace(str(o) + '.tmp', o)
            _write_sidecar(o, f, incbin_deps(f), hash_incbins=True)
        return f, r
    bad = []
    if jobs:
        with cf.ThreadPoolExecutor(max_workers=workers) as ex:
            # as_completed, not map: progress counts finished files, so one slow first file does not hide the rest
            for i, fut in enumerate(cf.as_completed([ex.submit(one, j) for j in jobs]), 1):
                f, r = fut.result()
                if r.returncode: bad.append((f, r.stderr))
                if i % 50 == 0 or i == len(jobs): t(f'compile: {i}/{len(jobs)}')
    if bad:
        for f, err in bad[:5]: print(f'---- {f}\n' + '\n'.join(l for l in err.splitlines() if 'error' in l)[:3000], file=sys.stderr)
        die(f'{len(bad)} file(s) did not compile')
    return objs


def compat_rt(clang, sdk, obj_dir):
    """The compat runtime object to link, or None when the toolchain ships its own.
    LLVM for Windows ships no Darwin compiler-rt (libclang_rt.ios.a), which provides
    __isPlatformVersionAtLeast for @available; win/ios/compat_rt.c stands in for it.
    Compiled only when stale: a stamp beside the object covers the source bytes, the
    target, the SDK and the clang version, so an unchanged rebuild starts no compiler.
    One clang probe (clang_info) serves this, the compile stamp and the link key."""
    version, res = clang_info(clang)
    if res and list(res.glob('lib/darwin/libclang_rt.ios.a')): return None
    obj_dir = Path(obj_dir); obj_dir.mkdir(parents=True, exist_ok=True)
    rt, src = obj_dir / 'compat_rt.o', WIN / 'ios/compat_rt.c'
    target = f'arm64-apple-ios{tc.IOS_DEPLOYMENT}'
    stamp = hashlib.sha256(json.dumps([version, target, tc.sdk_settings(sdk), str(sdk), _sha256_file(src)]).encode()).hexdigest()
    stamp_file = rt.with_suffix('.stamp')
    if rt.exists() and stamp_file.exists() and stamp_file.read_text(encoding='utf-8') == stamp: return rt
    r = subprocess.run([str(clang), '-target', target, '-isysroot', str(sdk), '-Os', '-c', str(src), '-o', str(rt) + '.tmp'], capture_output=True, text=True)
    if r.returncode: print(r.stderr, file=sys.stderr); die('compat_rt.c')
    os.replace(str(rt) + '.tmp', rt)
    write_if_changed(stamp_file, stamp)
    return rt


def _obj_entry(o):
    if isinstance(o, (list, tuple)): return [str(o[0]), int(o[1]), int(o[2])]
    st = Path(o).stat()
    return [Path(o).name, st.st_size, st.st_mtime_ns]


def link_key(objs, flags, frameworks, target, sdk_stamp, clang_version, ents, bundle_id, rt_hash):
    """Identity of a linked-and-signed executable: every object by name, size and
    mtime_ns, the link flags, the frameworks, the target, the SDK stamp, the clang
    version, the entitlements asked for, the bundle ID they are signed under, and the
    compat runtime's hash. Anything that could change the bytes changes the key."""
    payload = {'objs': [_obj_entry(o) for o in objs], 'flags': list(flags), 'frameworks': list(frameworks),
               'target': target, 'sdk': list(sdk_stamp) if isinstance(sdk_stamp, (list, tuple)) else sdk_stamp,
               'clang': clang_version, 'entitlements': ents, 'bundle_id': bundle_id, 'compat_rt': rt_hash}
    return hashlib.sha256(json.dumps(payload, sort_keys=True, default=str).encode()).hexdigest()


_LINK_CACHE_NAME = re.compile(r'DmIOS-[0-9a-f]{64}$')
def _prune_link_cache(cache_dir, keep):
    """Drop older cached executables: each embeds the rewritten modules, so keeping a
    history would hold gigabytes per stale key. Only this build's own keyed names go."""
    for p in Path(cache_dir).glob('DmIOS-*'):
        if p.name != keep.name and _LINK_CACHE_NAME.fullmatch(p.name):
            try: p.unlink()
            except OSError: pass


def link(clang, sdk, objs, fws, embed_flags, out, rt=None, cache_dir=None, bundle_id='', ents=None, sdk_stamp=None, clang_version=None):
    """Link (and, when ents is a dict, ad-hoc sign with those entitlements) into out.
    With cache_dir, the finished executable is cached there under its link_key name
    (DmIOS-<key> in the build's base folder): a hit hard-links it into place (copying
    where links fail) and neither links nor signs again -- signing happens before the
    store, never on a cached inode, so a hit cannot mutate the cache entry it shares
    an inode with. Returns {'hit', 'key', 'sig', 'cached'}."""
    target = f'arm64-apple-ios{tc.setting("ios_deployment", tc.IOS_DEPLOYMENT)}'
    head = ['-fuse-ld=lld', '-fobjc-arc'] + (['-Wl,-adhoc_codesign'] if ents is not None else [])
    tail = ['-Wl,-rpath,@executable_path/Frameworks', '-lobjc', '-lz', *[x for f in fws for x in ('-framework', f)], *embed_flags]
    cached, key = None, None
    if cache_dir is not None:
        cache_dir = Path(cache_dir); cache_dir.mkdir(parents=True, exist_ok=True)
        key = link_key(objs, head + tail, fws, target,
                       sdk_stamp if sdk_stamp is not None else (*tc.sdk_settings(sdk), str(sdk)),
                       clang_version if clang_version is not None else clang_info(clang)[0],
                       ents, bundle_id, _sha256_file(rt) if rt else '')
        cached = cache_dir / f'DmIOS-{key}'
        if cached.is_file() and cached.stat().st_size > 0:
            out = Path(out); out.parent.mkdir(parents=True, exist_ok=True)
            if out.exists(): out.unlink()
            try: os.link(cached, out)
            except OSError: shutil.copy2(cached, out)
            _prune_link_cache(cache_dir, cached)
            t(f'link: reusing the cached executable ({len(objs)} objects, {len(fws)} frameworks, key {key[:12]})')
            return {'hit': True, 'key': key, 'sig': None, 'cached': cached}
    args = [str(clang), '-target', target, '-isysroot', str(sdk), *head, '-o', str(out), *map(str, objs), *tail]
    if rt: args.append(str(rt))
    t(f'link: {len(objs)} objects, {len(fws)} frameworks (ld64.lld)')
    r = subprocess.run(args, capture_output=True, text=True)
    if r.returncode: print(r.stderr[-6000:], file=sys.stderr); die('link failed')
    sig = None
    if ents is not None:
        import macho_sign
        sig = macho_sign.sign(str(out), bundle_id, ents)
    if cached is not None:
        try: os.link(out, cached)
        except FileExistsError: pass
        except OSError:
            tmp = cached.with_name(cached.name + '.tmp')
            shutil.copy2(out, tmp); os.replace(tmp, cached)
        _prune_link_cache(cache_dir, cached)
    return {'hit': False, 'key': key, 'sig': sig, 'cached': cached}


# ---- bundle ----
def info_plist(bundle_id, name, version, category, show_fps, lang, sdk_ver, sdk_build, icons):
    p = {
        'CFBundleDevelopmentRegion': 'en', 'CFBundleExecutable': 'DmIOS', 'CFBundleIdentifier': bundle_id, 'CFBundleInfoDictionaryVersion': '6.0',
        'CFBundleName': 'DmIOS', 'CFBundleDisplayName': name, 'CFBundlePackageType': 'APPL', 'CFBundleShortVersionString': version, 'CFBundleVersion': version,
        'CFBundleSupportedPlatforms': ['iPhoneOS'], 'DTPlatformName': 'iphoneos', 'DTPlatformVersion': sdk_ver, 'DTSDKName': f'iphoneos{sdk_ver}', 'DTSDKBuild': sdk_build,
        'MinimumOSVersion': tc.setting('ios_deployment', tc.IOS_DEPLOYMENT), 'LSRequiresIPhoneOS': True, 'UIDeviceFamily': [1, 2], 'UIRequiredDeviceCapabilities': ['arm64'],
        # dm/ios/project.yml info.properties
        'UILaunchStoryboardName': '', 'UIFileSharingEnabled': True, 'LSSupportsOpeningDocumentsInPlace': True,
        'UISupportedInterfaceOrientations': ['UIInterfaceOrientationLandscapeRight', 'UIInterfaceOrientationLandscapeLeft'],
        'UISupportedInterfaceOrientations~ipad': ['UIInterfaceOrientationLandscapeRight', 'UIInterfaceOrientationLandscapeLeft'],
        'UIRequiresFullScreen': True, 'UIStatusBarHidden': True, 'UIViewControllerBasedStatusBarAppearance': False, 'LSApplicationCategoryType': category,
        'DMShowFPS': show_fps, 'DMLanguage': lang, 'LSSupportsGameMode': True, 'GCSupportsControllerUserInteraction': True,
        'GCSupportedGameControllers': [{'ProfileName': 'ExtendedGamepad'}], 'CADisableMinimumFrameDurationOnPhone': True,
        'UIApplicationSceneManifest': {'UIApplicationSupportsMultipleScenes': False, 'UISceneConfigurations': {'UIWindowSceneSessionRoleApplication': [
            {'UISceneConfigurationName': 'Default', 'UISceneDelegateClassName': 'SceneDelegate'}]}},
    }
    # The data ZIP import (win/ios/DataHelp.m) runs as a continued-processing task on iOS 26 and later: it goes on in the background with a Live Activity. Its identifiers are
    # <bundle ID>.import.<n> (a signer that changes the bundle ID makes the request fail, and the import runs in the foreground instead)
    p['BGTaskSchedulerPermittedIdentifiers'] = [f'{bundle_id}.import.*']
    p['UIBackgroundModes'] = ['processing']
    if icons:
        p['CFBundleIcons'] = {'CFBundlePrimaryIcon': {'CFBundleIconFiles': ['AppIcon60x60'], 'CFBundleIconName': 'AppIcon'}}
        p['CFBundleIcons~ipad'] = {'CFBundlePrimaryIcon': {'CFBundleIconFiles': ['AppIcon60x60', 'AppIcon76x76', 'AppIcon83.5x83.5'], 'CFBundleIconName': 'AppIcon'}}
    return p


ICONS = [('AppIcon60x60@2x.png', 120), ('AppIcon60x60@3x.png', 180), ('AppIcon76x76@2x~ipad.png', 152), ('AppIcon83.5x83.5@2x~ipad.png', 167), ('AppIcon.png', 1024)]


def make_icons(src, app):
    try: from PIL import Image
    except ImportError: t('no app icon: Pillow is not installed (pip install pillow); the home-screen icon stays blank'); return False
    im = Image.open(src).convert('RGB')
    for name, px in ICONS: im.resize((px, px), Image.LANCZOS).save(app / name, 'PNG')
    t(f'app icon: {src}')
    return True


_LISTED = {}
def list_files(src):
    """[(path, path relative to src with '/', size, mtime_ns)] of a folder, by os.scandir (on Windows the sizes come with the listing, no stat per file: TotK's RomFS is 300,000 files).
    Listed once per build"""
    src = Path(src)
    if src in _LISTED: return _LISTED[src]
    out, stack = [], [(str(src), '')]
    while stack:
        d, rel = stack.pop()
        with os.scandir(d) as it:
            for e in it:
                r = rel + e.name
                if e.is_dir(follow_symlinks=False): stack.append((e.path, r + '/'))
                else:
                    st = e.stat(follow_symlinks=False)
                    out.append((e.path, r, st.st_size, st.st_mtime_ns))
    out.sort(key=lambda x: x[1]); _LISTED[src] = out
    return out


def split_data(data, parts, stamp, name, skip_suffix=()):
    """Fill the data folder of a split build: {path inside it: source folder}. Files are hard-linked (no disk space) on several threads, and copied where links fail
    (another drive). A folder that a build with the same stamp and the same files filled is kept as it is; otherwise it is made again in <folder>.partial and swapped in,
    so it never mixes files from two builds. Returns (files, bytes)"""
    import concurrent.futures as cf
    todo = [(f, f'{rel}/{r}', n, mt) for rel, src in parts.items() for f, r, n, mt in list_files(src) if not r.endswith(tuple(skip_suffix))]
    count, size = len(todo), sum(n for _, _, n, _ in todo)
    # The signature covers every file's path, size and mtime, not just the totals: a mod or shader
    # library rebuilt at the same byte count must not reuse the previous data folder
    digest = hashlib.sha256()
    for _, r, n, mt in todo: digest.update(f'{r}\t{n}\t{mt}\n'.encode())
    sig = stamp + f'files\t{count}\nbytes\t{size}\ndigest\t{digest.hexdigest()}\n'
    if (data / 'nxw_data.tsv').is_file() and (data / 'nxw_data.tsv').read_text(encoding='utf-8') == sig:
        t(f'split build: reusing the data folder {data} ({count:,} files, {size / 2**30:.2f} GB, the same build)')
        return count, size
    t(f'split build: game files and shader libraries go to {data} ({count:,} files, hard links on {cores.io_jobs()} threads)')
    tmp = data.with_name(data.name + '.partial')
    if tmp.exists(): shutil.rmtree(tmp)
    for d in sorted({str(Path(r).parent) for _, r, _, _ in todo}): (tmp / d).mkdir(parents=True, exist_ok=True)
    def one(item):
        f, r = item[0], item[1]; dst = tmp / r
        try: os.link(f, dst)
        except OSError: shutil.copy2(f, dst)
    with cf.ThreadPoolExecutor(cores.io_jobs()) as ex: list(ex.map(one, todo, chunksize=256))
    (tmp / 'nxw_data.tsv').write_text(sig, encoding='utf-8')
    (tmp / 'README.txt').write_text(
        f'{name}: game data for the split IPA\n\n'
        'Install the IPA, open it once, then copy this whole folder (or its contents) into the app\'s Documents:\n'
        '  - Windows: Apple Devices app (or iTunes) > your iPhone/iPad > Files > the app > drag this folder in\n'
        '  - iPhone/iPad: Files app > On My iPhone/iPad > the app (from a USB drive, a network share or iCloud Drive)\n'
        'Then fully close and reopen the app. Re-signing the IPA later does not touch these files.\n'
        'Copy the data folder again only after a new build of the same game (nxw_data.tsv names the build).\n', encoding='utf-8')
    if data.exists(): shutil.rmtree(data)
    os.replace(tmp, data)
    t(f'data folder: {count:,} files, {size / 2**30:.2f} GB')
    return count, size


def main():
    cores.set_build_priority()   # below-normal on Windows (NXW_PRIORITY=normal opts out); the compilers below inherit it
    if len(sys.argv) > 1 and sys.argv[1] == '--prepare-xcode': die('--prepare-xcode makes an Xcode project: it needs a Mac (this Windows build packs the IPA directly)')
    env = os.environ
    game = env.get('GAME') or die('GAME is not set')
    # build_ipa.sh inputs this builder does not implement yet: refuse loudly instead of packing
    # an IPA that silently lacks the other programs / the RomFS overlay
    if env.get('PROGRAMS_TSV'): die('a game of several programs (PROGRAMS_TSV) is not supported by the Windows builder yet: it would pack only the first program')
    if env.get('DM_IOS_ROMFS_OVERLAY'): die('a RomFS overlay (DM_IOS_ROMFS_OVERLAY) is not supported by the Windows builder yet')
    if env.get('DM_IOS_VARIANT'): die('an iOS variant build (DM_IOS_VARIANT) is not supported by the Windows builder yet')
    w = Path(env.get('W') or die('W is not set: W=<NSP folder>/<title ID>-work'))
    sys.path.insert(0, str(DM / 'games')); import game as gm
    prof = gm.load(game)
    gd = prof.dir
    gp = lambda k: prof.get(k)
    if not (gd / 'game.tsv').exists(): die(f'no game profile {gd}/game.tsv')
    pkg = gp('package')
    patched = Path(env.get('PATCHED') or w / f'build/patched_{pkg}')
    romfs = rfs.Path(env.get('ROMFS') or rfs.source(w / f'data/{pkg}'))   # <extraction>/RomFS.img, else the RomFS folder (build_ipa.sh)
    image = rfs.is_image(romfs)
    msl_ios = Path(env.get('MSL_IOS') or w / 'build/ios/dmsh_b')
    aoc = Path(env['AOC']) if env.get('AOC') else (None if 'AOC' in env else w / 'data/aoc')
    out_ipa = Path(sys.argv[1]) if len(sys.argv) > 1 else w.parent / gp('ipa')
    mods, marker = gp('modules').split(), gp('romfs_marker')
    nacp = w / 'data/v0/control.nacp'
    if not nacp.exists(): nacp = romfs.parent / 'control.nacp'
    vnacp = romfs.parent / 'control.nacp'
    if not vnacp.exists(): vnacp = w / 'data/v0/control.nacp'
    name = env.get('DM_DISPLAY_NAME') or py(DM / 'tools/nacp.py', nacp)
    r = subprocess.run([sys.executable, str(DM / 'tools/nacp.py'), '--version', str(vnacp)], capture_output=True, text=True)
    version = env.get('DM_APP_VERSION') or (r.stdout.strip() if r.returncode == 0 and r.stdout.strip() else '1.0')
    bundle_id = env.get('DM_BUNDLE_ID') or f'org.nxnative.{game.lower()}'
    prefix = env.get('NXW_BUNDLE_PREFIX')   # the Windows driver's default prefix (org.nxnativewindows), unless --bundle-id named an ID
    if prefix and bundle_id.startswith('org.nxnative.'): bundle_id = prefix.rstrip('.') + bundle_id[len('org.nxnative'):]
    show_fps = env.get('DM_SHOW_FPS', '0') in ('1', 'YES')
    lang = env.get('DM_LANG') or 'en-US'

    for m in mods:
        if not ((patched / f'{m}.patched.bin').exists() and (patched / f'{m}.fixups.tsv').exists()): die(f'no rewritten module {patched}/{m} (run dm/tools/patch_nso.py first)')
    if not (romfs / marker).exists(): die(f'no RomFS at {romfs} (missing {marker})')
    if image and env.get('NXW_MODS_ROMFS'): die('mods\' RomFS folders are laid over a RomFS folder, and this extraction is one RomFS image (RomFS.img)')
    if image and env.get('NXW_SPLIT_DATA', '') not in ('', '0'): die('a split build copies the RomFS as a folder, and this extraction is one RomFS image (RomFS.img): build without --split-data')
    if env.get('NXW_MODS_ROMFS'):   # mods' RomFS folders (win/mods.py): hard links of the game's files with the mods' laid over them
        import mods
        romfs = mods.overlay_romfs(romfs, env['NXW_MODS_ROMFS'].split(os.pathsep), w / 'build/romfs_mods', log=t)
    hdr = (DM / 'gfx/nvn/dmsh_chain.h').read_text(encoding='utf-8')
    v = (re.search(r'^#define DMSH_CHAIN "(.*)"', hdr, re.M) or die('no DMSH_CHAIN in dmsh_chain.h')).group(1)
    gfx = env.get('GFXAPI') or ('nvn' if list((msl_ios / f'b-{v}').glob('*_b.metallib')) else 'vulkan' if (msl_ios / 'vk/vk_shaders.metallib').exists()
                                else 'gl' if (msl_ios / 'gl/gl_shaders.metallib').exists() else 'nvn')
    capture = env.get('NXW_CAPTURE_IPA') == '1'   # a capture IPA: no shader libraries (the game runs only to compile its run-time shaders, which its env.txt has the host save)
    if gfx == 'none' and not capture:
        msldir = 'none'   # a shaderless game (build_ipa.sh GFXAPI=none): no shader library is packed
    elif capture:
        msldir = {'vulkan': 'vk', 'gl': 'gl'}.get(gfx, f'b-{v}'); msl_ios = w / 'build/ios/empty_msl'; (msl_ios / msldir).mkdir(parents=True, exist_ok=True)
        t('capture IPA: no shader libraries; the game saves the shaders it compiles at run time into Documents')
    elif gfx == 'vulkan':
        if not (msl_ios / 'vk/vk_shaders.metallib').exists(): die(f'no iOS Vulkan shader library {msl_ios}/vk')
        msldir = 'vk'
    elif gfx == 'gl':
        if not (msl_ios / 'gl/gl_shaders.metallib').exists(): die(f'no iOS GL shader library {msl_ios}/gl')
        msldir = 'gl'
    else:
        msldir = f'b-{v}'
        if not list((msl_ios / msldir).glob('*_b.metallib')): die(f'no iOS shader libraries {msl_ios}/{msldir}')
        inputs = py(DM / 'gfx/tools/dmsh_chain.py', '--inputs', env=dict(env, DM_GAME=game))
        stamp = (msl_ios / msldir / 'inputs.tsv')
        lines = stamp.read_text(encoding='utf-8').splitlines() if stamp.exists() else []
        if f'game\t{game}' not in lines or f'inputs\t{inputs}' not in lines: die(f'the iOS shader libraries {msl_ios}/{msldir} are not a full build from this profile\'s current tables (inputs {inputs})')
        c1 = gd / 'c1_full.tsv'
        c1_head = ''
        if c1.exists():
            with open(c1, encoding='utf-8') as fh: c1_head = fh.readline().rstrip('\n')
        if not c1_head.startswith(f'# chain b-{v} inputs {inputs} '):
            die(f'{c1} is missing or not made from these libraries (chain {v}, inputs {inputs})')

    sdk = tc.ios_sdk() or die('no iPhoneOS SDK: set NXW_IOS_SDK (win/sdk/extract_xip.py extracts it from Xcode.xip)')
    clang = tc.llvm_tool('clang') or die('no clang: install LLVM for Windows (https://github.com/llvm/llvm-project/releases)')
    if not tc.llvm_tool('ld64.lld'): die('no ld64.lld in the LLVM folder')
    sdk_ver, sdk_build = tc.sdk_settings(sdk)
    t(f'app: {name} {version} ({bundle_id}), language {lang}{", frame-rate counter on" if show_fps else ""}; SDK {sdk.name} {sdk_ver} {sdk_build}')

    base = w / 'build/ios/win'
    gen, app = base / 'Gen', base / 'Payload/DmIOS.app'
    # Gen/ is kept, not wiped: its header and embed.S are rewritten through
    # write_if_changed, so an unchanged profile or module set keeps their mtimes and
    # the objects built from them stay fresh. The app folder is still remade whole.
    if app.exists(): shutil.rmtree(app)
    (gen / 'profile').mkdir(parents=True, exist_ok=True); app.mkdir(parents=True)
    t('generate Gen/ (profile header, embedded modules, tables)')
    hdr_tmp = gen / 'profile/.game_profile.h.tmp'
    py(DM / 'games/game.py', 'header', game, hdr_tmp)
    write_if_changed(gen / 'profile/game_profile.h', hdr_tmp.read_bytes()); hdr_tmp.unlink()
    es, es_tmp = gen / 'embed.S', gen / '.embed.S.tmp'
    flags = py(IOS / 'tools/gen_embed.py', patched, es_tmp, *mods)
    # assembler strings take \ as an escape, so incbin paths go in with forward slashes
    write_if_changed(es, re.sub(r'\.incbin "([^"]*)"', lambda m: '.incbin "' + m.group(1).replace('\\', '/') + '"', es_tmp.read_text(encoding='utf-8')))
    es_tmp.unlink()

    dmres = app / 'dm'; dmres.mkdir()
    for pat in ('*.fixups.tsv', '*.gates.tsv', '*.cuts.tsv', '*.obs.tsv'):
        for f in patched.glob(pat): shutil.copy2(f, dmres)
    if (patched / 'nro.tsv').exists(): shutil.copy2(patched / 'nro.tsv', dmres)
    for f in ('shader_map.tsv', 'pso_manifest.tsv') + (() if gfx in ('vulkan', 'gl') else ('c1_full.tsv',)):
        if capture and not (gd / f).exists(): continue   # a capture IPA has no shader build: the tables it would stamp may not exist yet
        shutil.copy2(gd / f, dmres)
    if gfx == 'nvn':
        if (gd / 'cb_extent.tsv').exists(): shutil.copy2(gd / 'cb_extent.tsv', dmres)
        else: t(f'no {gd}/cb_extent.tsv: the host copies whole uniform bindings')
        # the shader pairs, beside the shader map where the pipeline prebuild reads them (nvn_mtl.m pso_prebuild): without them the app makes no pulling bases, and a hybrid draw has no stand-in (build_ipa.sh)
        for f in ('shader_pairs.tsv', 'pso_pairs.tsv'):
            if (gd / f).exists(): shutil.copy2(gd / f, dmres)
    # The pipeline archive made offline (dm/gfx/tools/pso_offline.py, as build_ipa.sh): the base of every shader pair compiled by metal-tt (Metal Developer Tools for Windows has it)
    # for each GPU architecture in DM_PSO_GPUS (comma-separated; unset, empty or none = no archive, the device builds the bases on its first start; game.py pso-gpus resolves it)
    pso = None
    gpus = py(DM / 'games/game.py', 'pso-gpus')
    if gfx == 'nvn' and not capture and gpus and gpus != 'none' and (gd / 'shader_pairs.tsv').exists():
        pso = w / 'build/ios/pso/bundle'
        t(f'pipeline archive for {gpus} (metal-tt; minutes when its inputs changed)')
        r = subprocess.run([sys.executable, str(DM / 'gfx/tools/pso_offline.py'), '--game', game, '--msl', str(msl_ios / msldir), '--out', str(pso), '--work', str(w / 'build/ios/pso/work'),
                            '--gpu', gpus] + (['--os-min', env['DM_PSO_IOS_MIN']] if env.get('DM_PSO_IOS_MIN') else []))
        if r.returncode: die('pipeline archive (dm/gfx/tools/pso_offline.py; DM_PSO_GPUS=none builds the app without it)')
    elif gfx == 'nvn': t('no pipeline archive (' + (f'DM_PSO_GPUS={gpus}' if 'DM_PSO_GPUS' in env else 'DM_PSO_GPUS unset; DM_PSO_GPUS=g18p builds one')
                         + ('' if (gd / 'shader_pairs.tsv').exists() else ', no shader_pairs.tsv') + ')')
    t('launcher: ' + py(DM / 'games/settings.py', game, patched, vnacp, dmres / 'launcher.json', env=dict(env, GFXAPI=gfx)))
    if env.get('DM_ENV_FILE'): shutil.copy2(env['DM_ENV_FILE'], dmres / 'env.txt')
    (dmres / 'font').mkdir()
    font = tc.std_font() or die('no standard font: set STD_FONT to a TTF with broad Unicode coverage')
    shutil.copy2(font, dmres / 'font/standard.ttf'); t(f'standard font: {font}')
    py(DM / 'tools/make_ext_font.py', dmres / 'font/nintendo_ext.ttf', tc.letter_font() or die('no bold TTF for the button icons: set LETTER_FONT'))

    files, incs = host_sources(gen / 'profile')
    files += [p.resolve() for p in sorted((IOS / 'Sources').glob('*.m'))] + [(WIN / 'ios/Launcher.m').resolve(), (WIN / 'ios/DataHelp.m').resolve(), (WIN / 'ios/nxw_unzip.c').resolve(), es.resolve()]
    fws = frameworks(sdk, files)
    rt = compat_rt(clang, sdk, base / 'obj')
    objs = compile_all(clang, sdk, files, incs, base / 'obj', [])
    ents = {'com.apple.developer.kernel.increased-memory-limit': True} if env.get('NXW_ENTITLEMENTS', '1') != '0' else None
    linked = link(clang, sdk, objs, fws, flags.split(), app / 'DmIOS', rt=rt, cache_dir=base, bundle_id=bundle_id, ents=ents,
                  sdk_stamp=(sdk_ver, sdk_build, str(sdk)))
    # The entitlements the app asks for, in an ad-hoc signature of its own (win/macho_sign.py, applied inside link() before the
    # executable is cached): the player's signing tool keeps those its Apple ID allows. Increased Memory Limit is enabled on an
    # App ID through SideInstaller, but SideStore installs only what the executable asks for: unsigned, it asked for nothing.
    # On by default (NXW_ENTITLEMENTS=0 / --no-entitlements leaves the executable unsigned)
    if ents is not None:
        t(f'entitlements asked for: {", ".join(ents)} (' + (f'cached signature, key {linked["key"][:12]}' if linked['hit'] else f'{linked["sig"]}-byte ad-hoc signature') + ')')
    icon = Path(env.get('DM_ICON') or romfs.parent / 'icon.jpg')
    icons = icon.exists() and make_icons(icon, app)
    if not icon.exists(): t(f'no app icon ({icon} not found): the home-screen icon stays blank')
    with open(app / 'Info.plist', 'wb') as f:
        pl = info_plist(bundle_id, name, version, gp('app_category'), show_fps, lang, sdk_ver, sdk_build, icons)
        if env.get('DM_METAL_CAPTURE') == '1': pl['MetalCaptureEnabled'] = True; t('Metal frame capture: enabled (DM_METAL_CAPTURE=1)')   # the host's DM_GPU_CAPTURE switch
        sp = env.get('NXW_SPLIT_DATA', '')
        if sp and sp != '0':   # a split build: the app's "game data needed" screen (win/ios/DataHelp.m) names the data folder and its size
            dname = Path(sp).name if sp not in ('1', 'YES') else out_ipa.stem + '-data'
            dsize = sum(n for d in (romfs, msl_ios / msldir, aoc if aoc and aoc.is_dir() else None) if d for _, _, n, _ in list_files(d))   # listed once, reused by split_data
            pl['NXWDataFolder'] = dname; pl['NXWDataSize'] = f'{dsize / 2**30:.1f} GB' if dsize >= 2**30 else f'{dsize / 2**20:.0f} MB'
        plistlib.dump(pl, f, fmt=plistlib.FMT_BINARY)
    (app / 'PkgInfo').write_bytes(b'APPL????')

    has_aoc = bool(aoc and aoc.is_dir() and any(aoc.iterdir()))
    if has_aoc: t('add-on content: ' + ' '.join(sorted(p.name for p in aoc.iterdir())))
    split = env.get('NXW_SPLIT_DATA', '')
    # Map order as build_ipa.sh: the files that change least first (RomFS, add-on, archive, shader
    # libraries), the app last, so pack_ipa's kept-prefix reuse can hold across rebuilds
    maps = []
    # The pulling vertex libraries (<key>_bp): IOS_PULL=0 omits them, unless an offline archive is packed, which always carries them (build_ipa.sh)
    skip_bp = not pso and env.get('IOS_PULL', '1') != '1'
    if split and split != '0':
        # Split build: the IPA holds only the app (small, quick to sign and install); the game files and shader libraries go to a data folder the player copies
        # into the app's Documents (dm/ios/Sources/main.m looks for <Documents>/romfs and <Documents>/<folder>/romfs, and takes msl/ and aoc/ beside it)
        data = Path(split) if split not in ('1', 'YES') else out_ipa.with_name(out_ipa.stem + '-data')
        parts = {'romfs': romfs, **({f'msl/{msldir}': msl_ios / msldir} if msldir != 'none' else {}), **({'aoc': aoc} if has_aoc else {})}
        split_data(data, parts,
                   f'game\t{game}\nbundle_id\t{bundle_id}\nversion\t{version}\nchain\t{v}\ngfx\t{gfx}\n', name, skip_suffix=('_bp.metallib',) if skip_bp else ())
    elif env.get('DM_COPY_ROMFS') == 'NO':
        # Game files stay out (build_ipa.sh): the app takes Documents/romfs.img, named by romfs.id
        t('no game files in the IPA (DM_COPY_ROMFS=NO): the app takes Documents/romfs.img')
        if image:
            ident = py(DM / 'tools/romfs_image.py', '--identity', romfs, game, version, pkg)
            idf = base / 'romfs.id'; idf.write_text(ident + '\n', encoding='utf-8')
            maps.append(f'Payload/DmIOS.app/romfs.id={idf}')
            t(f'game files identity: {ident}')
    else:
        maps.append(f'Payload/DmIOS.app/romfs.img={romfs}' if image else f'Payload/DmIOS.app/romfs={romfs}')   # main.m romfs_locate opens <App>/romfs.img (build_ipa.sh)
    if not (split and split != '0'):
        if has_aoc: maps.append(f'Payload/DmIOS.app/aoc={aoc}')
        if pso: maps.append(f'Payload/DmIOS.app/pso={pso}')
        if msldir != 'none': maps.append(f'Payload/DmIOS.app/msl/{msldir}={msl_ios / msldir}')
    maps.append(f'Payload/DmIOS.app={app}')
    if not (split and split != '0'):
        # Beside the RomFS, where the host finds them (build_ipa.sh): offline HTML, the nn::jit
        # image, the other programs' RomFS
        for extra in ('html', 'jit', 'romfs_programs'):
            d = romfs.parent / extra
            if d.is_dir():
                maps.append(f'Payload/DmIOS.app/{extra}={d}')
                t(f'{extra}: {d}')
    t('pack IPA (already-compressed game files stored, everything else deflated)')
    r = subprocess.run([sys.executable, str(IOS / 'tools/pack_ipa.py'), str(out_ipa), '--store', ':'.join(gp('zip_store').split(':')),
                        *(['--shader-files'] if env.get('DM_SHADER_FILES') == '1' else []),
                        '--exec', 'Payload/DmIOS.app/DmIOS', '--skip', 'Payload/DmIOS.app/msl', '--skip', 'Payload/DmIOS.app/aoc', '--skip', 'Payload/DmIOS.app/romfs', '--skip', 'Payload/DmIOS.app/romfs.img',
                        '--skip', 'Payload/DmIOS.app/pso', '--skip', 'Payload/DmIOS.app/html', '--skip', 'Payload/DmIOS.app/jit', '--skip', 'Payload/DmIOS.app/romfs_programs',
                        *(['--skip-suffix', '_bp.metallib'] if skip_bp else []), *maps])
    if r.returncode: die('pack_ipa')
    sz = out_ipa.stat().st_size; t(f'done: {out_ipa} ({sz / 2**30:.1f} GB)' if sz >= 2**30 else f'done: {out_ipa} ({sz / 2**20:.1f} MB)')


if __name__ == '__main__':
    main()
