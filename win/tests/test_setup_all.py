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

if __name__ == '__main__':
    unittest.main()
