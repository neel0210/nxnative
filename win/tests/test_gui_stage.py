#!/usr/bin/env python3
# Unit tests of win/gui.pyw's staging (stage_folder) and frozen-exe path lookup: python win/tests/test_gui_stage.py
# tkinter is stubbed out -- the staging code needs no window, and a headless box may have no tkinter at all.
import importlib.machinery, importlib.util, os, sys, tempfile, threading, types, unittest
from pathlib import Path
from unittest import mock

WIN = Path(__file__).resolve().parents[1]


def load_gui():
    tk = types.ModuleType('tkinter')
    for name in ('Tk', 'Canvas', 'Label', 'Frame', 'Text'):
        setattr(tk, name, type(name, (), {}))
    for sub in ('ttk', 'filedialog', 'messagebox'):
        mod = types.ModuleType(f'tkinter.{sub}'); setattr(tk, sub, mod); sys.modules[f'tkinter.{sub}'] = mod
    sys.modules['tkinter'] = tk
    spec = importlib.util.spec_from_file_location('nxw_gui', WIN / 'gui.pyw', loader=importlib.machinery.SourceFileLoader('nxw_gui', str(WIN / 'gui.pyw')))
    gui = importlib.util.module_from_spec(spec); spec.loader.exec_module(gui)
    return gui


gui = load_gui()


class Stage(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(); self.root = Path(self.tmp.name)
        self.addCleanup(self.tmp.cleanup)

    def make(self, rel, data=b'x' * 100, mtime_ns=None):
        p = self.root / rel; p.parent.mkdir(parents=True, exist_ok=True); p.write_bytes(data)
        if mtime_ns is not None: os.utime(p, ns=(mtime_ns, mtime_ns))
        return p

    def test_exact_folder_is_used_as_is(self):
        a = self.make('game/base [0100000000000000].nsp'); b = self.make('game/upd [0100000000000800].nsp')
        seen = []
        folder, copied = gui.stage_folder([a, b], progress=lambda d, t, n: seen.append((d, t)))
        self.assertEqual((folder, copied), (a.parent.resolve(), None))
        self.assertEqual(seen, [(200, 200)])

    def test_hard_link_staging_and_identity_skip(self):
        a = self.make('games/base [0100000000000000].nsp'); self.make('games/other [0200000000000000].nsp')
        folder, copied = gui.stage_folder([a])
        staged = folder / a.name
        self.assertEqual(copied, []); self.assertTrue(os.path.samefile(a, staged))
        self.assertEqual(list(folder.glob('*.partial')), [])
        # Staging again recognises the link (identity, not size) and leaves it in place
        inode = staged.stat().st_ino
        folder2, _ = gui.stage_folder([a])
        self.assertEqual(folder2, folder); self.assertEqual(staged.stat().st_ino, inode)

    def test_same_size_different_file_is_restaged(self):
        a = self.make('games/base [0100000000000000].nsp', b'a' * 100, mtime_ns=1_000_000_000)
        self.make('games/other [0200000000000000].nsp')
        folder, _ = gui.stage_folder([a])
        staged = folder / a.name
        staged.unlink(); staged.write_bytes(b'b' * 100)   # same size, different file and mtime: not identity
        os.utime(staged, ns=(2_000_000_000, 2_000_000_000))
        gui.stage_folder([a])
        self.assertEqual(staged.read_bytes(), b'a' * 100)
        self.assertTrue(os.path.samefile(a, staged))

    def test_copy_identity_is_size_and_mtime_ns(self):
        a = self.make('games/base [0100000000000000].nsp', b'a' * 100, mtime_ns=1_234_567_890)
        self.make('games/other [0200000000000000].nsp')
        folder, _ = gui.stage_folder([a])
        staged = folder / a.name
        staged.unlink(); staged.write_bytes(b'a' * 100)   # a copy: same bytes, mtime restored below
        os.utime(staged, ns=(1_234_567_890, 1_234_567_890))
        self.assertTrue(gui._same_file(a, staged))
        os.utime(staged, ns=(1_234_567_891, 1_234_567_891))
        self.assertFalse(gui._same_file(a, staged))

    def test_copy_path_progress_and_partial_rename(self):
        data = b'y' * (gui.COPY_CHUNK + 5)   # more than one chunk: progress must advance inside the copy
        a = self.make('games/base [0100000000000000].nsp', data); self.make('games/other [0200000000000000].nsp')
        seen = []
        with mock.patch.object(gui.os, 'link', side_effect=OSError('cross-device')):
            folder, copied = gui.stage_folder([a], progress=lambda d, t, n: seen.append((d, t, n)))
        staged = folder / a.name
        self.assertEqual(copied, [a.name]); self.assertEqual(staged.read_bytes(), data)
        self.assertEqual(staged.stat().st_mtime_ns, a.stat().st_mtime_ns)
        self.assertEqual(list(folder.glob('*.partial')), [])
        self.assertGreater(len(seen), 1); self.assertEqual(seen[-1][:2], (len(data), len(data)))
        self.assertTrue(all(seen[i][0] <= seen[i + 1][0] for i in range(len(seen) - 1)))

    def test_cancel_mid_copy_leaves_no_partial_and_keeps_old(self):
        a = self.make('games/base [0100000000000000].nsp', b'z' * (gui.COPY_CHUNK * 2))
        self.make('games/other [0200000000000000].nsp')
        folder = a.parent / '0100000000000000_nxw'; folder.mkdir()
        old = folder / a.name; old.write_bytes(b'old')
        cancel = threading.Event()
        def progress(done, total, name):
            if done >= gui.COPY_CHUNK: cancel.set()
        with mock.patch.object(gui.os, 'link', side_effect=OSError('cross-device')):
            with self.assertRaises(gui.StageCancelled):
                gui.stage_folder([a], progress=progress, cancel=cancel)
        self.assertEqual(old.read_bytes(), b'old')   # the previous staged file survives a cancelled re-stage
        self.assertEqual(list(folder.glob('*.partial')), [])

    def test_cancel_before_start_and_callable_cancel(self):
        a = self.make('games/base [0100000000000000].nsp'); self.make('games/other [0200000000000000].nsp')
        with self.assertRaises(gui.StageCancelled):
            gui.stage_folder([a], cancel=lambda: True)
        self.assertFalse((a.parent / '0100000000000000_nxw').exists())

    def test_duplicate_basename_is_an_error(self):
        a = self.make('one/base.nsp'); b = self.make('two/base.nsp'); c = self.make('two/BASE.nsp')
        with self.assertRaises(ValueError): gui.stage_folder([a, b])
        with self.assertRaises(ValueError): gui.stage_folder([a, c])   # Windows folders are case-insensitive

    def test_stale_files_and_partials_are_cleaned(self):
        a = self.make('games/base [0100000000000000].nsp'); self.make('games/other [0200000000000000].nsp')
        folder, _ = gui.stage_folder([a])
        (folder / 'stale.nsp').write_bytes(b's'); (folder / 'base.nsp.partial').write_bytes(b'p')
        gui.stage_folder([a])
        self.assertFalse((folder / 'stale.nsp').exists()); self.assertEqual(list(folder.glob('*.partial')), [])


class FrozenPaths(unittest.TestCase):
    def make_repo(self, rel):
        repo = Path(self.tmp.name) / rel
        (repo / 'win').mkdir(parents=True); (repo / 'scripts').mkdir()
        (repo / 'win' / 'build_ipa_windows.py').write_text(''); (repo / 'scripts' / 'build_ipa_from_nsp.py').write_text('')
        return repo

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(); self.addCleanup(self.tmp.cleanup)

    def test_find_repo_at_and_above_exe(self):
        repo = self.make_repo('repo')
        self.assertEqual(gui.find_repo(repo), repo)                                    # exe in the repository root
        self.assertEqual(gui.find_repo(repo / 'win' / 'dist' / 'nxnative-builder'), repo)   # the default dist layout
        self.assertIsNone(gui.find_repo(Path(self.tmp.name) / 'elsewhere'))

    def test_find_repo_env_override(self):
        repo = self.make_repo('repo')
        with mock.patch.dict(os.environ, {'NXW_REPO': str(repo)}):
            self.assertEqual(gui.find_repo(Path(self.tmp.name) / 'elsewhere'), repo.resolve())

    def test_pipeline_python_unfrozen_is_this_python(self):
        self.assertFalse(gui.FROZEN)
        self.assertEqual(gui.pipeline_python(), [gui.console_python()])


class FakeWidget:
    def __init__(self): self.calls = []
    def pack(self, **kw): self.calls.append(('pack', kw))
    def pack_forget(self): self.calls.append(('pack_forget',))
    def configure(self, **kw): self.calls.append(('configure', kw))
    def set(self, *a, **kw): self.calls.append(('set', a, kw))


class AppStaging(unittest.TestCase):
    """The App side of staging, on an uninitialised App with fake widgets: guards, cancel, queue events"""
    def make_app(self):
        app = object.__new__(gui.App)
        app.proc, app.staging, app.stage_cancel = None, True, threading.Event()
        app.btn, app.status, app.cancel = FakeWidget(), FakeWidget(), FakeWidget()
        app.files, app.keys, app.out, app.s = ['a.nsp'], 'prod.keys', 'keep.ipa', {}
        app.written, app.refreshed = [], []
        app._write = lambda text, tag=None: app.written.append(text)
        app._refresh = lambda: app.refreshed.append(True)
        return app

    def test_picks_and_refresh_are_frozen_while_staging(self):
        app = self.make_app()
        gui.App._refresh(app)   # the real one: a no-op while staging owns the button
        app._pick_out(); app._reset_out(); app._add_files(); app._add_folder()
        app._remove(0); app._pick_keys(); app._set_split(True); app._set_iml(False)
        self.assertEqual((app.files, app.out), (['a.nsp'], 'keep.ipa'))

    def test_cancel_during_staging_sets_the_event(self):
        app = self.make_app(); app._cancel()
        self.assertTrue(app.stage_cancel.is_set()); self.assertIsNone(app.proc)

    def test_stage_progress_drives_button_and_status(self):
        app = self.make_app(); app._stage_progress((50, 200, 'base.nsp'))
        self.assertEqual(app.btn.calls[-1][1][2], 0.25)
        self.assertIn('base.nsp', app.status.calls[-1][1]['text'])

    def test_stage_error_cancelled_and_failed(self):
        app = self.make_app(); app._stage_error(None)
        self.assertFalse(app.staging); self.assertEqual(app.refreshed, [True]); self.assertIn('Cancelled.\n', app.written)
        app = self.make_app(); errors = []
        with mock.patch.object(gui.messagebox, 'showerror', lambda t, m: errors.append(m), create=True):
            app._stage_error('two picked files have the same name')
        self.assertFalse(app.staging); self.assertEqual(errors, ['two picked files have the same name'])

    def test_staged_hands_over_to_launch(self):
        app = self.make_app(); launched = []
        app._launch = lambda folder, copied: launched.append((folder, copied))
        app._staged((Path('/games/x_nxw'), ['base.nsp']))
        self.assertFalse(app.staging); self.assertEqual(launched, [(Path('/games/x_nxw'), ['base.nsp'])])

    def test_close_while_staging_asks_first(self):
        app = self.make_app(); destroyed = []
        app.destroy = lambda: destroyed.append(True)
        with mock.patch.object(gui.messagebox, 'askyesno', lambda t, m: False, create=True), \
             mock.patch.object(gui, 'save_settings', lambda d: None):
            app._close()
            self.assertEqual(destroyed, []); self.assertFalse(app.stage_cancel.is_set())
        with mock.patch.object(gui.messagebox, 'askyesno', lambda t, m: True, create=True), \
             mock.patch.object(gui, 'save_settings', lambda d: None):
            app._close()
            self.assertEqual(destroyed, [True]); self.assertTrue(app.stage_cancel.is_set())


if __name__ == '__main__':
    unittest.main()
