#!/usr/bin/env python3
# Unit tests of the Windows port's pure-Python parts (no SDK, Metal tools or game files needed): python win/tests/test_win.py
import io, json, lzma, os, plistlib, struct, subprocess, sys, tempfile, types, unittest, zlib, zipfile
from pathlib import Path
WIN = Path(__file__).resolve().parents[1]
REPO = WIN.parent
sys.path.insert(0, str(WIN)); sys.path.insert(0, str(WIN / 'sdk'))
import xcrun, build_app, cores, extract_xip


class Xcrun(unittest.TestCase):
    def test_ios_min_becomes_target(self):
        a = xcrun.metal_args('iphoneos', ['-c', '-mios-version-min=18.0', '-fmetal-math-mode=relaxed', 'x.metal', '-o', 'x.air'])
        i = a.index('-target'); self.assertEqual(a[i + 1], 'air64-apple-ios18.0')
        self.assertNotIn('-mios-version-min=18.0', a)

    def test_macos_gets_default_target(self):
        a = xcrun.metal_args('macosx', ['-c', '-fpreserve-invariance', 'x.metal', '-o', 'x.air'])
        self.assertEqual(a[0], '-target'); self.assertTrue(a[1].startswith('air64-apple-macos'))

    def test_version_query_untouched(self):
        self.assertEqual(xcrun.metal_args('iphoneos', ['--version']), ['--version'])


class Shim(unittest.TestCase):
    def run_mapped(self, code):
        env = dict(os.environ, PYTHONPATH=str(WIN / 'pyshim'), NXW_SHIM_TRACE='1')
        return subprocess.run([sys.executable, '-c', code], capture_output=True, text=True, env=env)

    @unittest.skipUnless(os.name == 'nt', 'the shim is active on Windows only')
    def test_which_python3_and_cdll(self):
        r = self.run_mapped('import subprocess, ctypes, sys\n'
                            'p = subprocess.run(["which", "python"], capture_output=True, text=True); print("which", p.returncode, bool(p.stdout.strip()))\n'
                            'p = subprocess.run(["python3", "-c", "print(42)"], capture_output=True, text=True); print("py3", p.stdout.strip())\n'
                            'print("clone", getattr(ctypes.CDLL(None), "clonefile", None))')
        self.assertIn('which 0 True', r.stdout, r.stderr); self.assertIn('py3 42', r.stdout); self.assertIn('clone None', r.stdout)

    @unittest.skipUnless(os.name == 'nt', 'the shim is active on Windows only')
    def test_xlate_and_build_ipa_mapping(self):
        r = self.run_mapped('import sitecustomize, subprocess\n'
                            'try: subprocess.run(["C:/r/dm/gfx/tools/dmsh_xlate_bin/dmsh_xlate", "--source-sha"])\nexcept OSError: pass\n'
                            'try: subprocess.run(["bash", "C:/r/dm/ios/tools/build_ipa.sh", "out.ipa"], capture_output=True)\nexcept OSError: pass\n')
        self.assertIn("dmsh_xlate.dll', '--source-sha']", r.stderr)
        self.assertIn("build_app.py', 'out.ipa']", r.stderr)


class HostSources(unittest.TestCase):
    def test_matches_makefile(self):
        files, incs = build_app.host_sources(Path('gen/x'))
        names = {f.name for f in files}
        self.assertIn('main.c', names); self.assertIn('entry.S', names); self.assertNotIn('front_mac.m', names)
        self.assertTrue(any(f.parent.name == 'nvn' for f in files)); self.assertTrue(any('libvpx' in str(f) for f in files))
        self.assertTrue(all(f.exists() for f in files))
        self.assertEqual(incs[0], (REPO / 'dm/gfx/nvn/include').resolve())


class Plist(unittest.TestCase):
    def test_keys(self):
        p = build_app.info_plist('org.nxnative.x', 'Game', '1.2.1', 'public.app-category.games', False, 'en-US', '26.0', '23A1', True)
        self.assertEqual(p['CFBundleExecutable'], 'DmIOS'); self.assertEqual(p['MinimumOSVersion'], '26.0')
        self.assertEqual(p['UIApplicationSceneManifest']['UISceneConfigurations']['UIWindowSceneSessionRoleApplication'][0]['UISceneDelegateClassName'], 'SceneDelegate')
        plistlib.dumps(p, fmt=plistlib.FMT_BINARY)


def odc(name, mode, data=b'', ino=1):
    n = name.encode() + b'\0'
    h = b'070707' + b'%06o' % 0 + b'%06o' % ino + b'%06o' % mode + b'%06o' % 0 * 2 + b'%06o' % 1 + b'%06o' % 0 + b'%011o' % 0 + b'%06o' % len(n) + b'%011o' % len(data)
    return h + n + data


class Xip(unittest.TestCase):
    def test_extracts_only_the_sdk(self):
        sdk = './Xcode.app/Contents/Developer/Platforms/iPhoneOS.platform/Developer/SDKs/'
        cpio = (odc('./Xcode.app/Contents/Info.plist', 0o100644, b'skip me') + odc(sdk + 'iPhoneOS.sdk', 0o040755) +
                odc(sdk + 'iPhoneOS.sdk/SDKSettings.json', 0o100644, b'{"Version": "26.0"}', ino=7) +
                odc(sdk + 'iPhoneOS.sdk/usr/lib/libz.tbd', 0o120755, b'libz.1.tbd') + odc(sdk + 'iPhoneOS.sdk/usr/lib/libz.1.tbd', 0o100644, b'tbd', ino=8) +
                odc(sdk + 'iPhoneOS.sdk/usr/include/canary.h', 0o100644, b'NULLcanary' + b'\0' * 6, ino=9) +   # Xcode 27: a hard link whose bytes another entry carries
                odc('./Xcode.app/Contents/Developer/Platforms/MacOSX.platform/x/canary.h', 0o100644, b'#define REAL 1\n\0', ino=9) +
                odc(sdk + 'iPhoneOS.sdk/F.framework/Versions/Current', 0o120755, b'A') + odc(sdk + 'iPhoneOS.sdk/F.framework/Headers', 0o120755, b'Versions/Current/Headers') +
                odc(sdk + 'iPhoneOS.sdk/F.framework/Versions/A/Headers/f.h', 0o100644, b'int f;', ino=10) +
                odc(sdk + 'iPhoneOS26.0.sdk', 0o120755, b'iPhoneOS.sdk') + odc('TRAILER!!!', 0))
        half = len(cpio) // 2
        body = b'pbzx' + struct.pack('>Q', 1 << 24)
        for part in (cpio[:half], cpio[half:]):
            c = lzma.compress(part, format=lzma.FORMAT_XZ); body += struct.pack('>QQ', 1 << 24, len(c)) + c
        toc = (f'<?xml version="1.0"?><xar><toc><file id="1"><name>Content</name><data><offset>0</offset><length>{len(body)}</length>'
               '<encoding style="application/octet-stream"/></data></file></toc></xar>').encode()
        tc = zlib.compress(toc)
        xip = b'xar!' + struct.pack('>HHQQI', 28, 1, len(tc), len(toc), 0) + tc + body
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / 'x.xip'; p.write_bytes(xip); out = Path(d) / 'out'
            sys.argv = ['extract_xip.py', str(p), str(out)]
            extract_xip.main()
            self.assertEqual((out / 'iPhoneOS.sdk/SDKSettings.json').read_bytes(), b'{"Version": "26.0"}')
            self.assertEqual((out / 'iPhoneOS.sdk/usr/lib/libz.tbd').read_bytes(), b'tbd')
            self.assertFalse((out / 'Info.plist').exists()); self.assertFalse((out / 'iPhoneOS26.0.sdk').exists())
            self.assertEqual((out / 'iPhoneOS.sdk/usr/include/canary.h').read_bytes(), b'#define REAL 1\n\0')
            self.assertEqual((out / 'iPhoneOS.sdk/F.framework/Headers/f.h').read_bytes(), b'int f;')   # a link through a link


class BcSoft(unittest.TestCase):
    """dm/gfx/tex/bc_soft.c, built for this PC as a DLL without a C runtime, against Pillow's BCn decoder: BC1–BC5 within interpolation rounding, BC7 and unsigned BC6H exact.
    Signed BC6H is checked in its modes without deltas (9, 10, 13) only: in the delta modes Pillow does not wrap an endpoint to the endpoint precision as the format specification does"""
    @classmethod
    def setUpClass(cls):
        import ctypes, shutil
        clang = shutil.which('clang') or (r'C:\Program Files\LLVM\bin\clang.exe' if os.path.exists(r'C:\Program Files\LLVM\bin\clang.exe') else None)
        if os.name != 'nt' or not clang: raise unittest.SkipTest('needs clang on Windows')
        cls.tmp = tempfile.mkdtemp(); crt = Path(cls.tmp) / 'crt.c'; dll = Path(cls.tmp) / 'bc.dll'
        crt.write_text('#include <stddef.h>\nvoid *memcpy(void *d, const void *s, size_t n){ char *a=d; const char *b=s; while(n--) *a++=*b++; return d; }\n'
                       'void *memset(void *d, int c, size_t n){ char *a=d; while(n--) *a++=(char)c; return d; }\nint _fltused;\n')
        tex = REPO / 'dm/gfx/tex'
        r = subprocess.run([clang, '--target=x86_64-pc-windows-msvc', '-O2', '-ffreestanding', '-fno-builtin', '-nostdlib', '-shared', '-fuse-ld=lld', '-Wl,/NOENTRY',
                            '-Wl,/EXPORT:bc_soft_block', '-Wl,/EXPORT:bc_soft_out_block', f'-I{tex}', '-o', str(dll), str(tex / 'bc_soft.c'), str(crt)], capture_output=True, text=True)
        if r.returncode: raise unittest.SkipTest('could not build bc_soft.c: ' + r.stderr[-300:])
        cls.lib = ctypes.CDLL(str(dll))

    def block(self, pf, blk, bpp):
        import ctypes
        out = (ctypes.c_uint8 * (16 * bpp))()
        self.assertEqual(self.lib.bc_soft_block(pf, blk, out, 4 * bpp), 0)
        return bytes(out)

    def test_astc(self):
        """BC → ASTC 4x4 (nvn_bc_astc), decoded by texture2ddecoder: BC1 four-colour blocks keep their palette (within 2), other blocks are a close fit and never the error colour"""
        try: import texture2ddecoder
        except ImportError: raise unittest.SkipTest('pip install texture2ddecoder')
        import ctypes, random
        rnd = random.Random(11)
        def astc(pf, b):
            out = (ctypes.c_uint8 * 16)(); self.assertEqual(self.lib.bc_soft_out_block(pf, b, out, 16), 0)
            bgra = texture2ddecoder.decode_astc(bytes(out), 4, 4, 4, 4)
            return bytes(x for i in range(16) for x in (bgra[i * 4 + 2], bgra[i * 4 + 1], bgra[i * 4], bgra[i * 4 + 3]))
        worst = {}
        for pf, size in ((130, 8), (134, 16), (152, 16)):
            errs = []
            for _ in range(400):
                b = bytes(rnd.getrandbits(8) for _ in range(size))
                if pf == 130 and b[0] | b[1] << 8 <= b[2] | b[3] << 8: b = b[2:4] + b[0:2] + b[4:]
                ref, got = self.block(pf, b, 4), astc(pf, b)
                if pf == 130 and b[0] | b[1] << 8 > b[2] | b[3] << 8: self.assertLessEqual(max(abs(x - y) for x, y in zip(ref, got)), 2, 'BC1 palette')
                errs.append(sum((x - y) ** 2 for x, y in zip(ref, got)) / 64)
            mse = sum(errs) / len(errs); worst[pf] = mse
        print('ASTC mean squared error per channel: BC1 %.2f, BC3 %.1f, BC7 %.1f (random blocks)' % (worst[130], worst[134], worst[152]))
        self.assertLess(worst[130], 1.0)
        for _ in range(300):   # opaque BC3 (alpha 255): the colour part is a BC1 palette, fitted with 3-bit weights
            b = bytes([255, 255, 0, 0, 0, 0, 0, 0]) + bytes(rnd.getrandbits(8) for _ in range(8))
            ref, got = self.block(134, b, 4), astc(134, b)
            self.assertLessEqual(max(abs(x - y) for x, y in zip(ref, got)), 24, 'opaque BC3')

    def test_against_pillow(self):
        import random, struct
        from PIL import Image
        rnd = random.Random(7)
        def blk(n): return bytes(rnd.getrandbits(8) for _ in range(n))
        def pil(n, fmt, mode, b): return Image.frombytes(mode, (4, 4), b, 'bcn', (n, fmt)).tobytes()
        for pf, n, fmt, mode, size, bpp, tol in ((130, 1, 'BC1', 'RGBA', 8, 4, 2), (132, 2, 'BC2', 'RGBA', 16, 4, 2), (134, 3, 'BC3', 'RGBA', 16, 4, 2), (140, 4, 'BC4', 'L', 8, 1, 1)):
            for _ in range(300):
                b = blk(size); a, p = self.block(pf, b, bpp), pil(n, fmt, mode, b)
                self.assertLessEqual(max(abs(x - y) for x, y in zip(a, p)), tol, fmt)
        for _ in range(300):
            b = blk(16); a, p = self.block(142, b, 2), pil(5, 'BC5', 'RGB', b)
            self.assertLessEqual(max(max(abs(a[2 * i] - p[3 * i]), abs(a[2 * i + 1] - p[3 * i + 1])) for i in range(16)), 1, 'BC5')
        for m in range(8):
            for _ in range(300):
                b = bytearray(blk(16)); b[0] = (b[0] & ~((1 << (m + 1)) - 1) & 0xff) | (1 << m)
                self.assertEqual(self.block(152, bytes(b), 4), pil(7, 'BC7', 'RGBA', bytes(b)), f'BC7 mode {m}')
        def half(h):
            s = -1 if h & 0x8000 else 1; e = (h >> 10) & 31; mm = h & 1023
            return s * (mm / 1024 * 2 ** -14 if e == 0 else float('inf') if e == 31 else (1 + mm / 1024) * 2 ** (e - 15))
        modes = [0, 1, 0x02, 0x06, 0x0a, 0x0e, 0x12, 0x16, 0x1a, 0x1e, 0x03, 0x07, 0x0b, 0x0f]
        for pf, fmt, which in ((151, 'BC6H', range(14)), (150, 'BC6HS', (9, 10, 13))):
            for mi in which:
                for _ in range(200):
                    b = bytearray(blk(16)); bits = 2 if mi < 2 else 5; b[0] = (b[0] & ~((1 << bits) - 1) & 0xff) | modes[mi]
                    hs = struct.unpack('<64H', self.block(pf, bytes(b), 8)); p = pil(6, fmt, 'RGB', bytes(b))
                    f8 = [max(0, min(255, round(half(hs[4 * i + c]) * 255))) for i in range(16) for c in range(3)]
                    self.assertLessEqual(max(abs(x - y) for x, y in zip(f8, p)), 1, f'{fmt} mode {mi}')


class PackIpa(unittest.TestCase):
    def test_exec_bit_on_windows(self):
        with tempfile.TemporaryDirectory() as d:
            app = Path(d) / 'DmIOS.app'; app.mkdir(); (app / 'DmIOS').write_bytes(b'\xcf\xfa\xed\xfe'); (app / 'Info.plist').write_bytes(b'x')
            ipa = Path(d) / 'a.ipa'
            subprocess.run([sys.executable, str(REPO / 'dm/ios/tools/pack_ipa.py'), str(ipa), '--exec', 'Payload/DmIOS.app/DmIOS', f'Payload/DmIOS.app={app}'], check=True, capture_output=True)
            with zipfile.ZipFile(ipa) as z: modes = {i.filename: i.external_attr >> 16 for i in z.infolist()}
            self.assertEqual(modes['Payload/DmIOS.app/DmIOS'] & 0o777, 0o755)
            self.assertEqual(modes['Payload/DmIOS.app/Info.plist'] & 0o777, 0o644 if os.name == 'nt' else modes['Payload/DmIOS.app/Info.plist'] & 0o777)


class CoresPolicy(unittest.TestCase):
    def test_all_cores_minus_one(self):
        for count, want in ((1, 1), (2, 1), (8, 7), (16, 15)):
            self.assertEqual(cores.cpu_jobs(count=count, battery=False, env={}), want, count)

    def test_battery_halves(self):
        for count, want in ((1, 1), (2, 1), (8, 3), (16, 7)):
            self.assertEqual(cores.cpu_jobs(count=count, battery=True, env={}), want, count)

    def test_override_wins_over_count_and_battery(self):
        self.assertEqual(cores.cpu_jobs(count=16, battery=True, env={'NXW_CORES': '5'}), 5)
        self.assertEqual(cores.cpu_jobs(count=16, battery=False, env={'NXW_CORES': '1'}), 1)
        for bad in ('', 'x', '0', '-3'):
            self.assertEqual(cores.cpu_jobs(count=8, battery=False, env={'NXW_CORES': bad}), 7, bad)

    def test_io_and_ram_caps(self):
        self.assertEqual(cores.io_jobs(jobs=1), 2); self.assertEqual(cores.io_jobs(jobs=7), 14)
        self.assertEqual(cores.io_jobs(jobs=15), 16); self.assertEqual(cores.io_jobs(count=8, battery=False, env={}), 14)
        self.assertEqual(cores.ram_capped_jobs(4, jobs=15), 4); self.assertEqual(cores.ram_capped_jobs(0, jobs=7), 7)
        self.assertEqual(cores.ram_capped_jobs(64, jobs=7), 7); self.assertEqual(cores.ram_capped_jobs(1, jobs=7), 1)

    def test_priority_noop_off_windows_and_opt_out(self):
        self.assertFalse(cores.set_build_priority(env={}, platform='posix'))
        self.assertFalse(cores.set_build_priority(env={'NXW_PRIORITY': 'normal'}, platform='nt'))

    def test_hybrid_parse(self):
        def entry(rel, eff, mask):
            body = bytes([0, eff]) + b'\0' * 20 + struct.pack('<H', 1) + struct.pack('<QHHH', mask, 0, 0, 0) + b'\0' * 2
            return struct.pack('<II', rel, 8 + len(body)) + body
        buf = entry(0, 0, 0b1111) + entry(0, 1, 0b11) + entry(1, 9, 0b1)
        self.assertEqual(cores.parse_efficiency_classes(buf), {0: 4, 1: 2})
        self.assertIsNone(cores.parse_efficiency_classes(b''))
        self.assertIsNone(cores.parse_efficiency_classes(b'\0' * 16))

    def test_clamp_fork_pools(self):
        env, said = {'DMSH_PROCS': '4', 'DM_REWRITE_J': '8'}, []
        self.assertEqual(len(cores.clamp_fork_pools(env, said.append)), 2)
        self.assertEqual(env, {'DMSH_PROCS': '0', 'DM_REWRITE_J': '1'})
        self.assertTrue(all('warning' in m for m in said))
        env = {'DMSH_PROCS': '0', 'DM_REWRITE_J': '1'}
        self.assertEqual(cores.clamp_fork_pools(env, said.append), []); self.assertEqual(env['DM_REWRITE_J'], '1')
        env = {'DMSH_PROCS': 'x'}
        cores.clamp_fork_pools(env, said.append); self.assertEqual(env['DMSH_PROCS'], '0')


class Depfile(unittest.TestCase):
    def test_windows_drive_and_escaped_spaces(self):
        text = 'C:/build/x.o: C:/src/x.c C:/Program\\ Files/sdk/a.h \\\n  C:/src/b.h\n'
        self.assertEqual(build_app.parse_depfile(text), ['C:/src/x.c', 'C:/Program Files/sdk/a.h', 'C:/src/b.h'])
        self.assertEqual(build_app.parse_depfile('C:/My\\ Files/x.o: C:/src/x.c'), ['C:/src/x.c'])
        self.assertEqual(build_app.parse_depfile('x.o: /a/b\\:c.h /a/d.h'), ['/a/b:c.h', '/a/d.h'])
        self.assertEqual(build_app.parse_depfile('x.o: a.c\r\n'), ['a.c'])

    def test_mtime_ns_freshness(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d); obj, hdr = d / 'x.o', d / 'x.h'
            obj.write_bytes(b'o'); hdr.write_bytes(b'h')
            base = 1_700_000_000_000_000_000
            os.utime(obj, ns=(base, base)); os.utime(hdr, ns=(base, base + 1))   # same second, one ns later
            (d / 'x.d').write_text(f'{obj}: {hdr}\n')
            build_app._DEP_MTIME_NS.clear()
            self.assertTrue(build_app.dep_newer(obj))
            os.utime(hdr, ns=(base, base)); build_app._DEP_MTIME_NS.clear()
            self.assertFalse(build_app.dep_newer(obj))

    def test_write_if_changed_keeps_mtime(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / 'gen.h'
            self.assertTrue(build_app.write_if_changed(p, 'one\n'))
            mt = p.stat().st_mtime_ns
            self.assertFalse(build_app.write_if_changed(p, 'one\n')); self.assertEqual(p.stat().st_mtime_ns, mt)
            self.assertTrue(build_app.write_if_changed(p, 'two\n')); self.assertEqual(p.read_text(), 'two\n')


def macho_bytes(size=0x5000, dataoff=0x4000):
    b = bytearray((i * 7 + 13) % 251 for i in range(size))
    def seg(name, vmaddr, vmsize, fileoff, filesize, mp, ip):
        return struct.pack('<II16sQQQQIIII', 0x19, 72, name.ljust(16, b'\0'), vmaddr, vmsize, fileoff, filesize, mp, ip, 0, 0)
    cmds = seg(b'__TEXT', 0, 0x4000, 0, dataoff, 5, 5) + seg(b'__LINKEDIT', 0x4000, 0x4000, 0x3000, size - 0x3000, 1, 1)
    cmds += struct.pack('<IIII', 0x1d, 16, dataoff, size - dataoff)
    hdr = struct.pack('<IiiIIIII', 0xfeedfacf, 0x0100000c, 0, 2, 3, len(cmds), 0, 0)
    b[:len(hdr) + len(cmds)] = hdr + cmds
    return bytes(b)


class MachoSign(unittest.TestCase):
    def test_idempotent_and_hashes(self):
        import hashlib, macho_sign
        ents = {'com.apple.developer.kernel.increased-memory-limit': True, 'example.count': 3,
                'example.name': 'x', 'example.list': ['a', 'b'], 'example.nested': {'k': False}}
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / 'DmIOS'; p.write_bytes(macho_bytes())
            n = macho_sign.sign(str(p), 'org.example.app', ents)
            once = p.read_bytes()
            self.assertEqual(macho_sign.sign(str(p), 'org.example.app', ents), n)
            self.assertEqual(p.read_bytes(), once)   # signing a signed executable changes nothing
            # locate LC_CODE_SIGNATURE, then walk the superblob
            ncmds = struct.unpack_from('<I', once, 16)[0]; o, dataoff, datasize = 32, None, None
            for _ in range(ncmds):
                cmd, cs = struct.unpack_from('<II', once, o)
                if cmd == 0x1d: dataoff, datasize = struct.unpack_from('<II', once, o + 8)
                o += cs
            magic, total, count = struct.unpack_from('>III', once, dataoff)
            self.assertEqual((magic, count), (0xfade0cc0, 4)); self.assertEqual(total, n)
            blobs = {}
            for i in range(count):
                slot, off = struct.unpack_from('>II', once, dataoff + 12 + 8 * i)
                blen = struct.unpack_from('>I', once, dataoff + off + 4)[0]
                blobs[slot] = once[dataoff + off:dataoff + off + blen]
            cd = blobs[0]
            hash_off, ident_off, nslots, npages, code_limit = struct.unpack_from('>IIIII', cd, 16)
            self.assertEqual(code_limit, dataoff)
            self.assertEqual(cd[ident_off:cd.index(b'\0', ident_off)], b'org.example.app')
            for i in range(npages):
                page = once[i << 12:min((i + 1) << 12, code_limit)]
                self.assertEqual(cd[hash_off + 32 * i:hash_off + 32 * (i + 1)], hashlib.sha256(page).digest(), i)
            for slot in (2, 5, 7):   # requirements, entitlements, DER entitlements
                self.assertEqual(cd[hash_off - 32 * slot:hash_off - 32 * (slot - 1)], hashlib.sha256(blobs[slot]).digest(), slot)
            self.assertEqual(plistlib.loads(blobs[5][8:]), ents)


FAKE_CLANG = r'''
import json, os, re, struct, sys
from pathlib import Path
log = os.environ.get('FAKE_CLANG_LOG')
if log:
    with open(log, 'a', encoding='utf-8') as f: f.write(json.dumps(sys.argv[1:]) + '\n')
a = sys.argv[1:]
if '--version' in a: print('Fake clang version 1.0'); raise SystemExit(0)
if '-print-resource-dir' in a: print(os.environ.get('FAKE_CLANG_RES', 'fake-resource')); raise SystemExit(0)
out = Path(a[a.index('-o') + 1])
if '-c' in a:
    src = Path(a[a.index('-c') + 1]); data = src.read_bytes(); deps = [str(src)]
    for inc in re.findall(rb'#include "([^"]+)"', data):
        deps.append(str(src.parent / inc.decode()))
    body = b'OBJ:' + data
    for raw in re.findall(rb'\.incbin "([^"]*)"', data):
        p = Path(raw.decode()); body += b'|INC:' + (p if p.is_absolute() else src.parent / p).read_bytes()
    if '-MF' in a:
        esc = lambda s: s.replace('\\', '/').replace(' ', '\\ ')
        Path(a[a.index('-MF') + 1]).write_text(esc(str(out)) + ': ' + ' '.join(esc(d) for d in deps) + '\n', encoding='utf-8')
    out.write_bytes(body)
else:
    if os.environ.get('FAKE_LINK_MACHO') == '1':
        b = bytearray((i * 7 + 13) % 251 for i in range(0x5000))
        def seg(name, vmaddr, vmsize, fileoff, filesize, mp, ip):
            return struct.pack('<II16sQQQQIIII', 0x19, 72, name.ljust(16, b'\0'), vmaddr, vmsize, fileoff, filesize, mp, ip, 0, 0)
        cmds = seg(b'__TEXT', 0, 0x4000, 0, 0x4000, 5, 5) + seg(b'__LINKEDIT', 0x4000, 0x4000, 0x3000, 0x2000, 1, 1)
        cmds += struct.pack('<IIII', 0x1d, 16, 0x4000, 0x1000)
        hdr = struct.pack('<IiiIIIII', 0xfeedfacf, 0x0100000c, 0, 2, 3, len(cmds), 0, 0)
        b[:len(hdr) + len(cmds)] = hdr + cmds
        out.write_bytes(bytes(b))
    else:
        objs = [x for x in a if x.endswith('.o')]
        out.write_bytes(b'EXE:' + b'|'.join(Path(o).read_bytes() for o in objs))
'''


def make_fake_clang(d):
    d = Path(d); (d / 'fake_clang.py').write_text(FAKE_CLANG, encoding='utf-8')
    if os.name == 'nt':
        bat = d / 'fake_clang.bat'
        bat.write_text(f'@echo off\r\n"{sys.executable}" "%~dp0fake_clang.py" %*\r\n', encoding='utf-8')
        return bat
    exe = d / 'fake_clang'
    exe.write_text(f'#!{sys.executable}\n' + FAKE_CLANG, encoding='utf-8'); exe.chmod(0o755)
    return exe


class CompileAndLinkCache(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(); self.addCleanup(self.tmp.cleanup)
        self.d = Path(self.tmp.name)
        self.clang = make_fake_clang(self.d)
        self.sdk = self.d / 'iPhoneOS.sdk'; self.sdk.mkdir()
        self.log = self.d / 'clang.log'
        self.saved = {k: os.environ.get(k) for k in ('FAKE_CLANG_LOG', 'FAKE_CLANG_RES', 'FAKE_LINK_MACHO')}
        os.environ['FAKE_CLANG_LOG'] = str(self.log)
        os.environ.pop('FAKE_CLANG_RES', None); os.environ.pop('FAKE_LINK_MACHO', None)
        build_app._CLANG_INFO.clear(); build_app._DEP_MTIME_NS.clear(); build_app._INCBIN_CACHE.clear()
        self.addCleanup(self.restore)

    def restore(self):
        for k, v in self.saved.items():
            if v is None: os.environ.pop(k, None)
            else: os.environ[k] = v
        build_app._CLANG_INFO.clear(); build_app._DEP_MTIME_NS.clear(); build_app._INCBIN_CACHE.clear()

    def calls(self, kind):
        if not self.log.exists(): return []
        rows = [json.loads(l) for l in self.log.read_text(encoding='utf-8').splitlines()]
        if kind == 'compile': return [r for r in rows if '-c' in r]
        if kind == 'link': return [r for r in rows if '-c' not in r and '--version' not in r and '-print-resource-dir' not in r]
        return rows

    def test_compile_cache_touched_and_incbin(self):
        src = self.d / 'a.c'; src.write_text('#include "a.h"\nint a;\n', encoding='utf-8')
        hdr = self.d / 'a.h'; hdr.write_text('#define A 1\n', encoding='utf-8')
        mod = self.d / 'mod.bin'; mod.write_bytes(b'MODULE-BYTES')
        embed = self.d / 'embed.S'; embed.write_text('.incbin "mod.bin"\n', encoding='utf-8')
        files = [src.resolve(), embed.resolve()]; obj_dir = self.d / 'obj'
        objs = build_app.compile_all(self.clang, self.sdk, files, [], obj_dir, [])
        self.assertEqual(len(self.calls('compile')), 2)
        build_app.compile_all(self.clang, self.sdk, files, [], obj_dir, [])
        self.assertEqual(len(self.calls('compile')), 2, 'unchanged rebuild recompiles')
        future = max(o.stat().st_mtime_ns for o in objs) + 2_000_000_000
        os.utime(src, ns=(future, future)); os.utime(mod, ns=(future, future))   # touched, same bytes
        build_app._DEP_MTIME_NS.clear()
        build_app.compile_all(self.clang, self.sdk, files, [], obj_dir, [])
        self.assertEqual(len(self.calls('compile')), 2, 'touched-same-content must not recompile')
        mod.write_bytes(b'MODULE-BYTEZ')   # same size, new bytes, newer than the object
        os.utime(mod, ns=(future + 1_000_000_000,) * 2)
        build_app.compile_all(self.clang, self.sdk, files, [], obj_dir, [])
        self.assertEqual(len(self.calls('compile')), 3, 'changed incbin must recompile the embed object')
        self.assertIn(b'MODULE-BYTEZ', objs[1].read_bytes())
        hdr.write_text('#define A 2\n', encoding='utf-8')
        os.utime(hdr, ns=(future + 2_000_000_000,) * 2); build_app._DEP_MTIME_NS.clear()
        build_app.compile_all(self.clang, self.sdk, files, [], obj_dir, [])
        self.assertEqual(len(self.calls('compile')), 4, 'changed header must recompile its includer')

    def test_compat_rt_compile_if_stale(self):
        obj_dir = self.d / 'obj'
        rt = build_app.compat_rt(self.clang, self.sdk, obj_dir)
        self.assertTrue(rt.exists()); self.assertEqual(len(self.calls('compile')), 1)
        self.assertEqual(build_app.compat_rt(self.clang, self.sdk, obj_dir), rt)
        self.assertEqual(len(self.calls('compile')), 1, 'fresh compat_rt recompiled')
        rt.with_suffix('.stamp').write_text('stale', encoding='utf-8')
        build_app.compat_rt(self.clang, self.sdk, obj_dir)
        self.assertEqual(len(self.calls('compile')), 2, 'stale stamp must recompile')
        res = self.d / 'res'; (res / 'lib/darwin').mkdir(parents=True)
        (res / 'lib/darwin/libclang_rt.ios.a').write_bytes(b'x')
        os.environ['FAKE_CLANG_RES'] = str(res); build_app._CLANG_INFO.clear()
        self.assertIsNone(build_app.compat_rt(self.clang, self.sdk, obj_dir))

    def test_link_cache_hit_prune_and_no_resign(self):
        import macho_sign
        os.environ['FAKE_LINK_MACHO'] = '1'
        obj = self.d / 'a.o'; obj.write_bytes(b'object')
        base = self.d / 'base'; base.mkdir()
        old = base / ('DmIOS-' + '0' * 64); old.write_bytes(b'old')
        keep = base / 'DmIOS-keep.txt'; keep.write_text('keep', encoding='utf-8')
        out = self.d / 'Payload/DmIOS.app/DmIOS'; out.parent.mkdir(parents=True)
        ents = {'com.apple.developer.kernel.increased-memory-limit': True}
        kw = dict(rt=None, cache_dir=base, bundle_id='org.example.app', ents=ents,
                  sdk_stamp=('26.0', '23A1', str(self.sdk)), clang_version='Fake clang version 1.0')
        first = build_app.link(self.clang, self.sdk, [obj], ['UIKit'], [], out, **kw)
        self.assertFalse(first['hit']); self.assertGreater(first['sig'], 0)
        self.assertEqual(len(self.calls('link')), 1)
        self.assertFalse(old.exists(), 'older cached executable not pruned'); self.assertTrue(keep.exists())
        signed = out.read_bytes(); self.assertIn(b'org.example.app', signed)
        out.unlink()
        real_sign = macho_sign.sign
        macho_sign.sign = lambda *a: (_ for _ in ()).throw(AssertionError('signed a cached inode'))
        try:
            second = build_app.link(self.clang, self.sdk, [obj], ['UIKit'], [], out, **kw)
        finally:
            macho_sign.sign = real_sign
        self.assertTrue(second['hit']); self.assertEqual(len(self.calls('link')), 1, 'cache hit relinked')
        self.assertEqual(out.read_bytes(), signed)
        self.assertEqual(second['cached'].read_bytes(), signed)
        kw2 = dict(kw, bundle_id='org.example.other')
        third = build_app.link(self.clang, self.sdk, [obj], ['UIKit'], [], out, **kw2)
        self.assertFalse(third['hit']); self.assertNotEqual(third['key'], first['key'])
        self.assertFalse(first['cached'].exists(), 'superseded cache entry not pruned')

    def test_link_key_sensitivity(self):
        base = dict(objs=[('a.o', 10, 123)], flags=['-fuse-ld=lld'], frameworks=['UIKit'], target='arm64-apple-ios26.0',
                    sdk_stamp=('26.0', '23A1', '/sdk'), clang_version='Fake 1', ents={'k': True},
                    bundle_id='org.example.app', rt_hash='abc')
        key = build_app.link_key(**base)
        self.assertEqual(key, build_app.link_key(**dict(base, ents=dict(base['ents']))))
        variants = [dict(objs=[('b.o', 10, 123)]), dict(objs=[('a.o', 11, 123)]), dict(objs=[('a.o', 10, 124)]),
                    dict(flags=['-fuse-ld=lld', '-Wl,-x']), dict(frameworks=['Metal']), dict(target='arm64-apple-ios18.0'),
                    dict(sdk_stamp=('26.1', '23A1', '/sdk')), dict(clang_version='Fake 2'), dict(ents={'k': False}),
                    dict(ents=None), dict(bundle_id='org.example.other'), dict(rt_hash='def'), dict(rt_hash='')]
        for v in variants:
            self.assertNotEqual(build_app.link_key(**{**base, **v}), key, v)


def nso_bytes(bid, text=b'\xaa' * 0x40):
    head = bytearray(0x100); head[:4] = b'NSO0'
    segs = [(0x100, 0, len(text)), (0x100 + len(text), 0x1000, 0x10), (0x110 + len(text), 0x2000, 0x10)]
    for i, (fo, mo, sz) in enumerate(segs):
        struct.pack_into('<III', head, 0x10 + 0x10 * i, fo, mo, sz)
        struct.pack_into('<I', head, 0x60 + 4 * i, sz)
    head[0x40:0x60] = bid
    return bytes(head) + text + b'\xbb' * 0x10 + b'\xcc' * 0x10


class ModsLazy(unittest.TestCase):
    def test_header_build_id_and_lazy_image(self):
        import mods
        bid = bytes(range(32))
        with tempfile.TemporaryDirectory() as d:
            d = Path(d); (d / 'main').write_bytes(nso_bytes(bid))
            (d / 'sdk').write_bytes(nso_bytes(bytes([9]) * 32)[:0x100])   # header only: the body is absent
            images = mods.module_images(d, ['main', 'sdk', 'absent'])
            self.assertEqual(set(images), {bid[:16].hex(), (bytes([9]) * 16).hex()})
            main = images[bid[:16].hex()]
            self.assertEqual(main[0], 'main'); self.assertEqual(main[2], 0x40); self.assertIsNone(main._img)
            self.assertEqual(len(main.img), 0x2010); self.assertEqual(main.img[:0x40], b'\xaa' * 0x40)
            name, img, text_end = main
            self.assertEqual((name, text_end), ('main', 0x40))
            sdk = images[(bytes([9]) * 16).hex()]
            self.assertEqual(sdk[0], 'sdk'); self.assertIsNone(sdk._img)
            with self.assertRaises(ValueError): sdk.img
            # a patch for main is cut without loading the damaged, unmatched sdk
            exefs = d / 'mods/x/exefs'; exefs.mkdir(parents=True)
            patch = exefs / (bid[:16].hex() + '.ips')
            patch.write_bytes(b'PATCH' + struct.pack('>I', 0x100 + 0x10)[1:] + struct.pack('>H', 2) + b'\x01\x02' + b'EOF')
            cuts = mods.cuts_for([patch], d, ['main', 'sdk'], log=lambda m: None)
            self.assertEqual(cuts, {bid[:16].hex(): [[0x10, 'aaaa', '0102', 'mod x/' + patch.name]]})

    def test_nro_header(self):
        import mods
        head = bytearray(0x100); head[0x10:0x14] = b'NRO0'
        struct.pack_into('<II', head, 0x20, 0, 0x1000)
        head[0x40:0x60] = bytes([7]) * 32
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / 'main'; p.write_bytes(bytes(head))
            images = mods.module_images(d, ['main'])
            m = images[(bytes([7]) * 16).hex()]
            self.assertEqual((m[0], m[2]), ('main', 0x1000)); self.assertIsNone(m._img)


class OodleSearch(unittest.TestCase):
    def load(self):
        stub = types.ModuleType('arm64_emu')
        saved = {k: sys.modules.get(k) for k in ('arm64_emu', 'oodle_emu')}
        sys.modules['arm64_emu'] = stub; sys.modules.pop('oodle_emu', None)
        try:
            import oodle_emu
            return oodle_emu
        finally:
            for k, v in saved.items():
                if v is None: sys.modules.pop(k, None)
                else: sys.modules[k] = v

    def test_bisect_and_multi_needle(self):
        oe = self.load()
        starts = [0, 0x100, 0x200]
        self.assertEqual([oe.func_start(starts, x) for x in (0, 0x80, 0x100, 0x999)], [0, 0, 0x100, 0x200])
        self.assertEqual(oe.func_start([], 0x100), 0); self.assertEqual(oe.func_start([0x100], 0x50), 0)
        self.assertEqual([oe.func_next(starts, x, 0x300) for x in (0, 0x100, 0x200)], [0x100, 0x200, 0x300])
        img = bytearray(0x4000)
        img[0x2010:0x2010 + 19] = b'OodleLZ_Decompress\0'
        img[0x2100:0x2100 + 28] = b'path/oodlelzcompressors.cpp\0'
        def adrp(rd, imm): return 0x90000000 | ((imm & 3) << 29) | (((imm >> 2) & 0x7FFFF) << 5) | rd
        def add(rd, rn, imm): return 0x91000000 | (imm << 10) | (rn << 5) | rd
        struct.pack_into('<II', img, 0x100, adrp(0, 2), add(0, 0, 0x10))
        struct.pack_into('<II', img, 0x200, adrp(1, 2), add(1, 1, 0x100))
        m = types.SimpleNamespace(img=bytes(img), ro_off=0x2000, data_off=0x3000, text_end=0x2000)
        got = oe.str_fns_multi(m, starts, [('OodleLZ_Decompress', True), ('oodlelzcompressors.cpp', False), ('missing', True)])
        self.assertEqual(got, [[0x100], [0x200], []])
        self.assertEqual(oe.str_fns(m, starts, 'OodleLZ_Decompress', True), [0x100])
        self.assertEqual(oe.str_fns(m, starts, 'LZ_Decompress', True), [])   # whole-string match only


class GlslcDone(unittest.TestCase):
    def test_header_only(self):
        import ast
        src = (REPO / 'scripts/build_ipa_from_nsp.py').read_text(encoding='utf-8')
        node = next(n for n in ast.parse(src).body if isinstance(n, ast.FunctionDef) and n.name == 'glslc_done')
        fn_src = ast.get_source_segment(src, node)
        self.assertIn('read(0x48)', fn_src); self.assertNotIn('read_bytes', fn_src)
        ns = {'os': os, 'struct': struct}
        exec(fn_src, ns)
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            def cap(name, claimed, size, magic=b'\x91\x68\x86\x19'):
                b = bytearray(size); b[:4] = magic
                if size >= 0x48: struct.pack_into('<I', b, 0x44, claimed)
                (d / name).write_bytes(bytes(b))
            cap('a.glslc', 0x100, 0x100); cap('b.glslc', 0x200, 0x100)
            cap('c.glslc', 0x100, 0x100, magic=b'XXXX'); cap('d.glslc', 0x40, 0x40)
            (d / 'e.txt').write_bytes(b'x')
            self.assertEqual(ns['glslc_done'](d), {'a.glslc'})



class Contracts(unittest.TestCase):
    """The Windows layer patches upstream by name; these pin the contracts a cherry-pick can break,
    so drift fails here instead of on a Windows PC mid-build"""

    def test_driver_patches_accept_upstream_signatures(self):
        import ast
        def funcs(path):
            tree = ast.parse(Path(path).read_text(encoding='utf-8'))
            out = {}
            for node in ast.walk(tree):
                if isinstance(node, ast.FunctionDef):
                    args = node.args
                    out[node.name] = ([a.arg for a in args.args], [a.arg for a in args.kwonlyargs], args.kwarg is not None)
            return out
        up = funcs(REPO / 'scripts/build_ipa_from_nsp.py')
        drv = funcs(WIN / 'build_ipa_windows.py')
        for name in ('rewrite', 'find_nx_extract', 'check_prereqs', 'capture_glslc', 'capture_shaders', 'derive_profile'):
            self.assertIn(name, up, name); self.assertIn(name, drv, name)
            up_args, up_kw, _ = up[name]
            drv_args, drv_kw, drv_star = drv[name]
            missing = [a for a in up_args + up_kw if a not in drv_args + drv_kw]
            self.assertTrue(not missing or drv_star, f'{name}: driver patch drops upstream parameters {missing}')

    def test_build_app_env_contract(self):
        sh = (REPO / 'dm/ios/tools/build_ipa.sh').read_text(encoding='utf-8')
        app = (WIN / 'build_app.py').read_text(encoding='utf-8')
        # Every build_ipa.sh input the Windows builder must honour or refuse by name
        for key in ('PROGRAMS_TSV', 'DM_IOS_ROMFS_OVERLAY', 'DM_COPY_ROMFS', 'DM_SHADER_FILES', 'GFXAPI'):
            self.assertIn(key, sh); self.assertIn(key, app, f'build_app.py ignores {key}')

    def test_no_posix_only_pools_without_fallback(self):
        drv = (WIN / 'build_ipa_windows.py').read_text(encoding='utf-8')
        self.assertIn("DMSH_PROCS', '0'", drv)
        self.assertIn("DM_REWRITE_J', '1'", drv)
        self.assertIn('proc_group_win', drv)
        self.assertIn('clamp_fork_pools', drv)   # preset values above the caps are clamped with a warning, not left to crash
        self.assertIn('ram_capped_jobs', drv)    # J follows the cores policy, RAM-capped
        self.assertIn('set_build_priority', drv)

    def test_doctor_unicorn_and_bounded_probes(self):
        doc = (WIN / 'doctor.py').read_text(encoding='utf-8')
        self.assertIn("'unicorn'", doc)
        self.assertIn('cores.io_jobs()', doc)
        self.assertIn('cores.describe()', doc)

    def test_mods_ips_bounds_and_title_filter(self):
        import mods
        with self.assertRaises(ValueError): mods.parse_ips(b'PATCH' + b'\x00\x00\x10\x00\x40abc')
        with self.assertRaises(ValueError): mods.parse_ips(b'PATCH' + b'\x00\x00\x10\x00\x00\x00')
        self.assertEqual(mods.parse_ips(b'PATCH\x00\x00\x10\x00\x02abEOF'), [(16, b'ab')])
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            for tid in ('0100000000001000', '0100000000002000'):
                ex = d / 'atmosphere/contents' / tid / 'exefs'; ex.mkdir(parents=True)
                (ex / 'x.pchtxt').write_text('@nsobid-00\n')
                (d / 'atmosphere/contents' / tid / 'romfs').mkdir()
            patches, romfs = mods.find(d, '0100000000001000')
            self.assertEqual(len(patches), 1); self.assertEqual(len(romfs), 1)
            self.assertIn('0100000000001000', str(patches[0]))

    def test_proc_group_win(self):
        import proc_group_win as pg
        with pg.Group([sys.executable, '-c', 'print("a")'], stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as g:
            self.assertEqual(list(g.lines()), ['a\n']); self.assertEqual(g.finish(), 0)


class GpuPolicy(unittest.TestCase):
    def test_policy_defaults_and_typos(self):
        import gpu
        self.assertEqual(gpu.policy({}), 'auto')
        self.assertEqual(gpu.policy({'NXW_GPU': 'OFF'}), 'off')
        self.assertEqual(gpu.policy({'NXW_GPU': 'on'}), 'on')
        self.assertEqual(gpu.policy({'NXW_GPU': 'onn'}), 'auto')   # a typo never opts in

    def test_child_env_pins_gpu_off_unless_opted_in(self):
        import gpu
        for env in ({}, {'NXW_GPU': 'off'}):
            out = gpu.child_env(env)
            self.assertEqual(out['CUDA_VISIBLE_DEVICES'], '-1')
            self.assertEqual(out['__NV_PRIME_RENDER_OFFLOAD'], '0')
        out = gpu.child_env({'NXW_GPU': 'on', 'CUDA_VISIBLE_DEVICES': '0'})
        self.assertEqual(out['CUDA_VISIBLE_DEVICES'], '0')   # opt-in: untouched
        src = {}
        gpu.child_env(src)
        self.assertEqual(src, {})   # caller's env is not mutated

    def test_nvidia_profile_gtx1650_and_conservative_unknown(self):
        import gpu
        p = gpu.nvidia_profile(['Intel(R) UHD Graphics', 'NVIDIA GeForce GTX 1650'])
        self.assertEqual((p['vram_gb'], p['compute'], p['nvenc']), (4, '7.5', 6))
        p = gpu.nvidia_profile(['NVIDIA Quadro P400'])
        self.assertEqual(p['vram_gb'], 2)   # unlisted card: conservative, never optimistic
        self.assertIsNone(gpu.nvidia_profile(['Intel(R) UHD Graphics']))

    def test_gpu_jobs_zero_unless_opted_in_and_vram_capped(self):
        import gpu
        p1650 = gpu.nvidia_profile(['NVIDIA GeForce GTX 1650'])
        self.assertEqual(gpu.gpu_jobs(p1650, {}), 0)
        self.assertEqual(gpu.gpu_jobs(p1650, {'NXW_GPU': 'off'}), 0)
        self.assertEqual(gpu.gpu_jobs(p1650, {'NXW_GPU': 'on'}), 2)   # 4 GiB: 2 contexts, desktop keeps the rest
        self.assertEqual(gpu.gpu_jobs(None, {'NXW_GPU': 'on'}), 0)


if __name__ == '__main__':
    unittest.main(verbosity=2)
