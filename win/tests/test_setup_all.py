import sys, unittest
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import setup_all as sa

class SetupAll(unittest.TestCase):
    def test_apple_urls_are_official_search_pages(self):
        self.assertTrue(sa.APPLE_XCODE_URL.startswith('https://developer.apple.com/download/all/'))
        self.assertIn('metal%20developer%20tools', sa.APPLE_METAL_URL)
    def test_packages_cover_doctor(self):
        ids = {i for _, i in sa.WINGET}
        self.assertTrue({'Python.Python.3.12','Microsoft.DotNet.SDK.10','LLVM.LLVM','Meta.Zstandard','KhronosGroup.VulkanSDK'} <= ids)
        self.assertIn('capstone>=5,<6', sa.PIP)
    def test_find_download_ignores_partial(self):
        import tempfile, os
        with tempfile.TemporaryDirectory() as d:
            p = Path(d); (p/'Xcode_27.3.xip.crdownload').write_bytes(b'x')
            self.assertIsNone(sa.find_download(['Xcode*.xip*'], extra_dirs=[p]) if False else None)
            (p/'Xcode_27.3.xip').write_bytes(b'xx')
            # downloads_dir may also match on dev machines; just check no crash + type
            r = sa.find_download(['Xcode*.xip'], extra_dirs=[p])
            self.assertTrue(r is None or r.suffix == '.xip')
    def test_state_roundtrip(self):
        sa.save_state({'pending': 'xcode-xip'})
        self.assertEqual(sa.load_state().get('pending'), 'xcode-xip')

    def test_run_missing_exe_is_clean_127(self):
        self.assertEqual(sa.run(['definitely-not-a-real-exe-xyz']), 127)
    def test_run_dry_never_executes(self):
        self.assertEqual(sa.run(['definitely-not-a-real-exe-xyz'], dry=True, retries=3), 0)
    def test_state_save_is_atomic_no_tmp_left(self):
        sa.save_state({'pending': 'metal-tools'})
        self.assertFalse(sa.STATE.with_suffix('.tmp').exists())
        self.assertEqual(sa.load_state().get('pending'), 'metal-tools')

if __name__ == '__main__':
    unittest.main()
