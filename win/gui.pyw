#!/usr/bin/env python3
# nxnative Windows GUI: matches the original macOS NxNative.app single-page layout (Environment Check & Repair, Build a Game, Settings).
# Drives win/build_ipa_windows.py <folder> -k <keys> --progress json and shows its JSON progress events.
# When picked game files share a folder with other games, they are hard-linked (copied across drives) into a staging folder off the UI thread.
# Start: double-click Build-IPA-GUI.bat in the repository root, this file (pythonw), or the built nxnative-builder.exe.
import json, math, os, queue, re, shutil, subprocess, sys, threading, time, tkinter as tk
from pathlib import Path
from tkinter import ttk, filedialog, messagebox

GUI_VERSION = '1.0.0'
FROZEN = bool(getattr(sys, 'frozen', False))   # running as the PyInstaller exe (win/nxnative-builder.spec)


def _is_repo(p):
    return (p / 'win' / 'build_ipa_windows.py').is_file() and (p / 'scripts' / 'build_ipa_from_nsp.py').is_file()


def find_repo(start=None):
    """The repository checkout a frozen exe drives: NXW_REPO, else the first folder at/above the exe (then the
    working directory) holding win/build_ipa_windows.py + scripts/build_ipa_from_nsp.py. None if not found."""
    env = os.environ.get('NXW_REPO')
    if env and _is_repo(Path(env)): return Path(env).resolve()
    starts = [Path(start)] if start else [Path(sys.executable).resolve().parent, Path.cwd()]
    for s in starts:
        for d in [s, *list(s.parents)[:6]]:
            if _is_repo(d): return d
    return None


if FROZEN:
    REPO = find_repo()
    _EXE_DIR = Path(sys.executable).resolve().parent
    WIN = REPO / 'win' if REPO else _EXE_DIR / 'win'
    SETTINGS = (WIN if REPO else _EXE_DIR) / 'gui_settings.json'
else:
    WIN = Path(__file__).resolve().parent
    REPO = WIN.parent
    SETTINGS = WIN / 'gui_settings.json'   # last picked files, keys, and options (git ignores it)
if WIN.is_dir(): sys.path.insert(0, str(WIN))
GAME_EXT = ('.nsp', '.xci', '.nsz', '.xcz')

# ---- theme: macOS-native dark slate (matches NxNative.app / gui/make_icon.swift) ----
BG = '#1e1e22'            # window background
CARD = '#26262b'          # GroupBox surface
FIELD = '#1a1a1e'         # text field / recessed surface
FIELD_HI = '#2f2f36'      # hover / secondary button
BORDER = '#38383f'        # subtle 1px hairline border
BORDER_HI = '#4e4e58'
TEXT = '#f5f5f7'          # primary label
MUTED = '#98989d'         # secondary label
FAINT = '#6e6e73'         # tertiary / placeholder
ACCENT = '#0a84ff'        # macOS system blue
ACCENT_HI = '#339aff'
ACCENT_LO = '#0066cc'
ACCENT_BG = '#183252'
OK = '#30d158'            # macOS green
WARN = '#ff9f0a'          # macOS orange
BAD = '#ff453a'           # macOS red
CYAN = '#0db7f0'          # icon left Joy-Con
CORAL = '#fa4740'         # icon right Joy-Con
FONT = 'Segoe UI Variable Text'
FONT_D = 'Segoe UI Variable Display'
MONO = 'Cascadia Mono'
STAGE_NAMES = {'rewrite': 'Rewriting game code', 'IPA pack': 'Packing the IPA', 'app build': 'Building the app'}


def console_python():
    """python.exe beside this pythonw.exe so build output pipes with CREATE_NO_WINDOW."""
    exe = Path(sys.executable)
    if exe.name.lower() == 'pythonw.exe' and (exe.parent / 'python.exe').exists(): return str(exe.parent / 'python.exe')
    return str(exe)


def pipeline_python():
    """The command that runs the pipeline (a list), or None."""
    if not FROZEN: return [console_python()]
    if os.environ.get('NXW_PYTHON'): return [os.environ['NXW_PYTHON']]
    for name in ('python', 'python3'):
        w = shutil.which(name)
        if w and 'windowsapps' not in w.lower(): return [w]
    py = shutil.which('py')
    return [py, '-3'] if py else None


def load_settings():
    try: return json.loads(SETTINGS.read_text(encoding='utf-8'))
    except (OSError, ValueError): return {}


def save_settings(d):
    try: SETTINGS.write_text(json.dumps(d, indent=1, ensure_ascii=False), encoding='utf-8')
    except OSError: pass


def title_id(files):
    return next((m.group(1).upper() for f in files if (m := re.search(r'\[([0-9A-Fa-f]{16})\]', Path(f).name))), None)


def format_seconds(seconds):
    s = max(0, int(round(seconds)))
    if s < 60: return f'{s}s'
    m, rem = divmod(s, 60)
    if m < 60: return f'{m}m {rem}s'
    h, m = divmod(m, 60)
    return f'{h}h {m}m'


class StageCancelled(Exception):
    """Staging was cancelled through stage_folder's cancel check; no partial file is left behind"""


COPY_CHUNK = 8 * 1024 * 1024   # staging copies read/write in 8 MiB chunks


def _cancelled(cancel):
    return bool(cancel is not None and (cancel.is_set() if hasattr(cancel, 'is_set') else cancel()))


def _same_file(a, b):
    """Identity for a staged file: samefile, else same size and same mtime_ns."""
    try:
        if os.path.samefile(a, b): return True
    except OSError: pass
    try: sa, sb = a.stat(), b.stat()
    except OSError: return False
    return sa.st_size == sb.st_size and sa.st_mtime_ns == sb.st_mtime_ns


def _copy_staged(f, partial, done, total, progress, cancel):
    """Copy f onto partial in COPY_CHUNK chunks, reporting progress(done, total, name) and honouring cancel."""
    n = 0
    with open(f, 'rb') as src, open(partial, 'wb') as dst:
        while True:
            if _cancelled(cancel): raise StageCancelled(f.name)
            chunk = src.read(COPY_CHUNK)
            if not chunk: break
            dst.write(chunk); n += len(chunk)
            if progress: progress(done + n, total, f.name)
    shutil.copystat(f, partial)
    return n


def stage_folder(files, progress=None, cancel=None):
    """The folder to hand the pipeline: the files' own folder when it holds exactly these game files, else a folder of their own beside them with hard links (copies across drives)."""
    files = [Path(f).resolve() for f in files]
    seen = {}
    for f in files:
        if f.name.lower() in seen: raise ValueError(f'two picked files have the same name, {f.name}:\n{seen[f.name.lower()]}\n{f}\nRemove one of them.')
        seen[f.name.lower()] = f
    if _cancelled(cancel): raise StageCancelled(files[0].name if files else '')
    sizes = [f.stat().st_size for f in files]
    total = sum(sizes)
    parent = files[0].parent
    if all(f.parent == parent for f in files) and {p.resolve() for p in parent.iterdir() if p.suffix.lower() in GAME_EXT} == set(files):
        if progress: progress(total, total, '')
        return parent, None
    tid = title_id(files)
    dst = parent / f'{(tid or files[0].stem)[:40]}_nxw'
    dst.mkdir(exist_ok=True)
    for p in dst.iterdir():
        if p.name.endswith('.partial'): p.unlink()
        elif p.suffix.lower() in GAME_EXT and p.name not in {f.name for f in files}: p.unlink()
    copied, done = [], 0
    for f, size in zip(files, sizes):
        if _cancelled(cancel): raise StageCancelled(f.name)
        t = dst / f.name
        if t.is_dir(): raise OSError(f'{t} is a folder; remove it and build again')
        if t.exists() and _same_file(f, t):
            done += size
            if progress: progress(done, total, f.name)
            continue
        partial = dst / (f.name + '.partial')
        try:
            try: os.link(f, partial)
            except OSError:
                _copy_staged(f, partial, done, total, progress, cancel); copied.append(f.name)
            if _cancelled(cancel): raise StageCancelled(f.name)
            os.replace(partial, t)
        except BaseException:
            try: partial.unlink()
            except OSError: pass
            raise
        done += size
        if progress: progress(done, total, f.name)
    return dst, copied


def dark_title_bar(win):
    """Windows 11: dark native caption matching #1e1e22 with neutral hairline border."""
    try:
        import ctypes
        win.update_idletasks()
        hwnd = ctypes.windll.user32.GetParent(win.winfo_id())
        for attr, val in ((20, 1), (35, 0x00221E1E), (34, 0x003F3838), (36, 0x00F7F5F5)):   # dark, caption, border, text (BGR)
            v = ctypes.c_int(val); ctypes.windll.dwmapi.DwmSetWindowAttribute(hwnd, attr, ctypes.byref(v), ctypes.sizeof(v))
    except Exception: pass


def human(n): return f'{n / 2**30:.2f} GB' if n >= 2**30 else f'{n / 2**20:.0f} MB'


def rounded(c, x1, y1, x2, y2, r, **kw):
    r = max(0, min(r, (x2 - x1) / 2, (y2 - y1) / 2))
    pts = [x1 + r, y1, x2 - r, y1, x2, y1, x2, y1 + r, x2, y2 - r, x2, y2, x2 - r, y2, x1 + r, y2, x1, y2, x1, y2 - r, x1, y1 + r, x1, y1]
    return c.create_polygon(pts, smooth=True, **kw)


def _draw_logo_canvas(canvas, size=40):
    """Fallback vector icon matching gui/make_icon.swift when PIL/logo.png is unavailable."""
    rounded(canvas, 1, 1, size - 1, size - 1, size * 0.22, fill='#1c202d', outline='#3f4454', width=1)
    y1, y2 = size * 0.28, size * 0.66
    # Left Joy-Con (cyan)
    rounded(canvas, size * 0.16, y1, size * 0.30, y2, 3, fill=CYAN, outline='')
    canvas.create_oval(size * 0.20, size * 0.36, size * 0.26, size * 0.42, fill='#121620', outline='')
    # Center screen + play triangle
    rounded(canvas, size * 0.33, y1 + 1, size * 0.67, y2 - 1, 3, fill='#222736', outline='#505668', width=1)
    cx, cy = size * 0.51, (y1 + y2) / 2
    canvas.create_polygon(cx - size * 0.06, cy - size * 0.08, cx + size * 0.07, cy, cx - size * 0.06, cy + size * 0.08, fill='#f5f8ff', outline='')
    # Right Joy-Con (coral red)
    rounded(canvas, size * 0.70, y1, size * 0.84, y2, 3, fill=CORAL, outline='')
    canvas.create_oval(size * 0.74, size * 0.52, size * 0.80, size * 0.58, fill='#121620', outline='')


def load_logo_image(size=40):
    """Load docs/images/logo.png scaled cleanly with Pillow if available."""
    if not REPO: return None
    p = REPO / 'docs' / 'images' / 'logo.png'
    if not p.is_file(): return None
    try:
        from PIL import Image, ImageTk
        img = Image.open(p).convert('RGBA').resize((size, size), Image.LANCZOS)
        return ImageTk.PhotoImage(img)
    except Exception:
        return None


# ---- widgets ----
class Surface(tk.Canvas):
    """macOS GroupBox-style rounded card; self.body holds the content and drives card height."""
    def __init__(self, master, pad=16, radius=10, fill=CARD, outline=BORDER, bg=BG):
        super().__init__(master, bg=bg, highlightthickness=0, bd=0, height=10)
        self.pad, self.radius, self.fill, self.outline = pad, radius, fill, outline
        self.body = tk.Frame(self, bg=fill)
        self.win = self.create_window(pad, pad, window=self.body, anchor='nw')
        self.bind('<Configure>', self._layout); self.body.bind('<Configure>', self._fit)

    def _layout(self, e=None):
        w, h = self.winfo_width(), self.winfo_height()
        if w < 4 or h < 4: return
        self.delete('card'); self.itemconfigure(self.win, width=max(1, w - 2 * self.pad))
        rounded(self, 1, 1, w - 1, h - 1, self.radius, fill=self.fill, outline=self.outline, tags='card'); self.tag_lower('card')

    def _fit(self, e=None):
        self.body.update_idletasks()
        h = self.body.winfo_reqheight() + 2 * self.pad
        if int(float(self['height'])) != h: self.configure(height=h)

    @staticmethod
    def fit_all(w):
        for c in w.winfo_children():
            Surface.fit_all(c)
            if isinstance(c, Surface): c._fit()


class Link(tk.Label):
    def __init__(self, master, text, command, color=ACCENT, bg=CARD, size=9, bold=False):
        super().__init__(master, text=text, fg=color, bg=bg, font=(FONT, size, 'bold' if bold else 'normal'), cursor='hand2')
        self.base = color
        self.bind('<Button-1>', lambda e: command())
        self.bind('<Enter>', lambda e: self.configure(fg=TEXT if color in (MUTED, FAINT) else ACCENT_HI))
        self.bind('<Leave>', lambda e: self.configure(fg=self.base))


class PillButton(tk.Canvas):
    """macOS toolbar / action button: subtle rounded rectangle with optional leading dot/icon color."""
    def __init__(self, master, text, command, bg=CARD, fill=FIELD_HI, outline=BORDER, fg=TEXT, height=28, pad_x=12, dot=None, font_size=9, bold=False):
        self._text, self._command, self._fill, self._outline, self._fg = text, command, fill, outline, fg
        self._pad_x, self._dot, self._fs, self._bold = pad_x, dot, font_size, bold
        self._hover, self._enabled = False, True
        w = self._measure(text, dot, pad_x)
        super().__init__(master, width=w, height=height, bg=bg, highlightthickness=0, cursor='hand2')
        self.bind('<Enter>', lambda e: self._set_hover(True))
        self.bind('<Leave>', lambda e: self._set_hover(False))
        self.bind('<ButtonRelease-1>', lambda e: self._enabled and self._command())
        self._draw()

    @staticmethod
    def _measure(text, dot, pad_x):
        return int(len(text) * 6.8) + pad_x * 2 + (14 if dot else 0) + 6

    def update_state(self, text=None, dot=None, fg=None, fill=None, outline=None, enabled=None):
        if text is not None: self._text = text
        if dot is not None: self._dot = None if dot == '' else dot
        if fg is not None: self._fg = fg
        if fill is not None: self._fill = fill
        if outline is not None: self._outline = outline
        if enabled is not None:
            self._enabled = enabled
            self.configure(cursor='hand2' if enabled else 'arrow')
        w = self._measure(self._text, self._dot, self._pad_x)
        if int(self['width']) != w: self.configure(width=w)
        self._draw()

    def _set_hover(self, v):
        self._hover = v; self._draw()

    def _draw(self):
        self.delete('all')
        w, h = int(self['width']), int(self['height'])
        if not self._enabled:
            rounded(self, 1, 1, w - 1, h - 1, 6, fill=FIELD, outline=BORDER)
            self.create_text(w // 2, h // 2, text=self._text, fill=FAINT, font=(FONT, self._fs, 'bold' if self._bold else 'normal'))
            return
        fill = self._fill
        if self._hover:
            fill = ACCENT_HI if fill == ACCENT else ('#ff5e54' if fill == BAD else '#3b3b44')
        rounded(self, 1, 1, w - 1, h - 1, 6, fill=fill, outline=self._outline if self._fill != ACCENT else '')
        x = w // 2
        if self._dot:
            total_w = int(len(self._text) * 6.2) + 14
            dx = (w - total_w) // 2 + 4
            self.create_oval(dx - 4, h // 2 - 4, dx + 4, h // 2 + 4, fill=self._dot, outline='')
            self.create_text(dx + 10, h // 2, text=self._text, anchor='w', fill=self._fg, font=(FONT, self._fs, 'bold' if self._bold else 'normal'))
        else:
            self.create_text(x, h // 2, text=self._text, fill=self._fg, font=(FONT, self._fs, 'bold' if self._bold else 'normal'))


class SegmentedControl(tk.Canvas):
    """macOS SwiftUI .pickerStyle(.segmented) equivalent."""
    def __init__(self, master, options, command, bg=CARD, width=216, height=28):
        super().__init__(master, width=width, height=height, bg=bg, highlightthickness=0, cursor='hand2')
        self.options, self.command, self.index = options, command, 0
        self.bind('<Button-1>', self._click)
        self.bind('<Configure>', lambda e: self._draw())
        self._draw()

    def set(self, idx):
        self.index = max(0, min(len(self.options) - 1, idx))
        self._draw()

    def _click(self, e):
        w = max(1, self.winfo_width() or int(self['width']))
        idx = int(e.x / (w / len(self.options)))
        idx = max(0, min(len(self.options) - 1, idx))
        self.command(idx)

    def _draw(self):
        self.delete('all')
        w = self.winfo_width() if self.winfo_width() > 4 else int(self['width'])
        h = int(self['height'])
        rounded(self, 1, 1, w - 1, h - 1, 7, fill=FIELD, outline=BORDER)
        seg_w = (w - 4) / len(self.options)
        for i, label in enumerate(self.options):
            x1 = 2 + i * seg_w
            x2 = x1 + seg_w
            if i == self.index:
                rounded(self, x1, 2, x2, h - 2, 5, fill='#3c3c45', outline='#4c4c56')
            self.create_text((x1 + x2) / 2, h / 2, text=label, fill=TEXT if i == self.index else MUTED,
                             font=(FONT, 9, 'bold' if i == self.index else 'normal'))


class Badge(tk.Canvas):
    def __init__(self, master, text, bg=FIELD, size=28, fill=ACCENT_BG, fg=ACCENT_HI):
        super().__init__(master, width=size + 10, height=size - 4, bg=bg, highlightthickness=0)
        w, h = size + 10, size - 4
        rounded(self, 1, 1, w - 1, h - 1, 5, fill=fill, outline='')
        self.create_text(w // 2, h // 2, text=text, fill=fg, font=(MONO, 7, 'bold'))


class LinearProgress(tk.Canvas):
    """Slim macOS-style linear progress bar."""
    def __init__(self, master, bg=CARD, height=6):
        super().__init__(master, height=height, bg=bg, highlightthickness=0)
        self.frac = 0.0
        self.bind('<Configure>', lambda e: self.draw())

    def set(self, frac):
        f = max(0.0, min(1.0, float(frac)))
        if abs(f - self.frac) < 0.002 and f not in (0.0, 1.0): return
        self.frac = f
        self.draw()

    def draw(self):
        self.delete('all')
        w = self.winfo_width()
        h = int(self['height'])
        if w < 6: return
        rounded(self, 0, 0, w, h, h // 2, fill='#34343c', outline='')
        if self.frac > 0:
            fw = max(h, int(w * self.frac))
            rounded(self, 0, 0, fw, h, h // 2, fill=ACCENT, outline='')


class BuildButton(PillButton):
    """Primary action button (matches SwiftUI .buttonStyle(.borderedProminent)). Keeps the .set(state, label, frac, sub) API tested by test_gui_stage.py."""
    def __init__(self, master, command, progress_cb=None):
        self.state, self.label, self.frac, self.sub = 'ready', 'Build IPA', 0.0, ''
        self._progress_cb = progress_cb
        super().__init__(master, 'Build IPA', lambda: self.state in ('ready', 'done') and command(),
                         bg=CARD, fill=ACCENT, outline='', fg='#ffffff', height=32, pad_x=18, font_size=9, bold=True)

    def set(self, state, label=None, frac=None, sub=None):
        new_label = self.label if label is None else label
        new_frac = self.frac if frac is None else max(0.0, min(1.0, frac))
        new_sub = self.sub if sub is None else sub
        self.state, self.label, self.frac, self.sub = state, new_label, new_frac, new_sub
        if state == 'running':
            short = 'Preparing…' if 'Preparing' in new_label else 'Building…'
            self.update_state(text=short, fill=FIELD_HI, outline=BORDER, fg=MUTED, enabled=False)
        elif state == 'disabled':
            self.update_state(text='Build IPA', fill=FIELD, outline=BORDER, fg=FAINT, enabled=False)
        else:
            self.update_state(text=new_label if state == 'done' else 'Build IPA', fill=ACCENT, outline='', fg='#ffffff', enabled=True)
        if self._progress_cb:
            self._progress_cb(state, new_label, new_frac, new_sub)


class EntryRow(tk.Frame):
    """Aligned form row matching SwiftUI ContentView: label (fixed width) + recessed entry + trailing button(s)."""
    def __init__(self, master, label, var, placeholder='', buttons=(), bg=CARD, label_width=11, font_size=9):
        super().__init__(master, bg=bg)
        self.var, self.placeholder = var, placeholder
        tk.Label(self, text=label, bg=bg, fg=MUTED, font=(FONT, font_size), width=label_width, anchor='w').pack(side='left')
        wrap = tk.Frame(self, bg=BORDER, padx=1, pady=1)
        wrap.pack(side='left', fill='x', expand=True, padx=(0, 8))
        self.entry = tk.Entry(wrap, textvariable=var, bg=FIELD, fg=TEXT, insertbackground=ACCENT,
                              selectbackground=ACCENT_LO, selectforeground=TEXT, relief='flat', bd=0,
                              font=(FONT, font_size))
        self.entry.pack(fill='x', ipady=4, ipadx=6)
        self._ph_label = None
        if placeholder:
            self._ph_label = tk.Label(wrap, text=placeholder, bg=FIELD, fg=FAINT, font=(FONT, font_size), anchor='w', cursor='xterm')
            self._ph_label.bind('<Button-1>', lambda e: self.entry.focus_set())
            var.trace_add('write', lambda *_: self._sync_ph())
            self._sync_ph()
        for btn_text, btn_cmd in buttons:
            PillButton(self, btn_text, btn_cmd, bg=bg, fill=FIELD_HI, outline=BORDER, height=26, pad_x=10, font_size=8).pack(side='left', padx=(4, 0))

    def _sync_ph(self):
        if not self._ph_label: return
        if self.var.get():
            self._ph_label.place_forget()
        else:
            self._ph_label.place(x=6, y=3, relwidth=0.95)


class App(tk.Tk):
    def __init__(self):
        super().__init__()
        self.title('nxnative')
        self.configure(bg=BG)
        self.geometry('900x760'); self.minsize(740, 560)
        self._set_window_icon()
        self.s = load_settings()
        self.files = [f for f in self.s.get('files', []) if Path(f).exists()]
        self.keys = self.s.get('keys', '') if Path(self.s.get('keys', '') or '.').is_file() else ''
        self.out = self.s.get('out', '')
        self.work_dir = self.s.get('work_dir', '')
        self.aoc_dir = self.s.get('aoc_dir', '')
        self.icon_path = self.s.get('icon_path', '')
        self.app_name = self.s.get('app_name', '')
        self.bundle_id = self.s.get('bundle_id', '')
        self.package_ver = self.s.get('package_ver', '')
        self.language = self.s.get('language', '')
        self.split = bool(self.s.get('split', False))
        self.iml = bool(self.s.get('iml', True))
        self.motion = bool(self.s.get('motion', True))
        self.show_fps = bool(self.s.get('show_fps', True))

        self.proc, self.q, self.out_ipa, self.started, self.n, self.k = None, queue.Queue(), None, 0, 1, 0
        self.staging, self.stage_cancel, self.cancelled = False, threading.Event(), False
        self.details = False            # Build Output DisclosureGroup
        self.show_more = False          # More Options toggle
        self.show_env_panel = False     # Environment Check & Repair card
        self.checking_env = True
        self.env_checks = []
        self.log_count = 0
        self.warn = []
        self.last_status_ok = None      # None | True | False
        self.last_summary = ''
        self._logo_img = None

        self._ttk(); self._build(); self._intro(); self._refresh()
        threading.Thread(target=self._doctor, daemon=True).start()
        self.after(100, self._pump); self.after(60, lambda: dark_title_bar(self))
        self.protocol('WM_DELETE_WINDOW', self._close)

    def _set_window_icon(self):
        try:
            ico = WIN / 'nxnative.ico'
            if ico.is_file(): self.iconbitmap(default=str(ico))
        except Exception: pass

    def _ttk(self):
        st = ttk.Style(self); st.theme_use('clam')
        st.configure('Dark.Vertical.TScrollbar', background='#3c3c46', troughcolor=BG, bordercolor=BG,
                     arrowcolor=MUTED, lightcolor='#3c3c46', darkcolor='#3c3c46', gripcount=0)
        st.configure('Dark.TCheckbutton', background=CARD, foreground=TEXT, font=(FONT, 8))
        st.map('Dark.TCheckbutton', background=[('active', CARD)], foreground=[('active', TEXT)])

    # ---- layout (matches gui/Sources/NxNativeGUI/ContentView.swift) ----
    def _build(self):
        # Top toolbar
        bar = tk.Frame(self, bg=CARD, height=56); bar.pack(fill='x')
        bar.pack_propagate(False)
        tk.Frame(self, bg=BORDER, height=1).pack(fill='x')

        left = tk.Frame(bar, bg=CARD); left.pack(side='left', padx=18)
        self._logo_img = load_logo_image(34)
        if self._logo_img is not None:
            tk.Label(left, image=self._logo_img, bg=CARD).pack(side='left')
        else:
            lc = tk.Canvas(left, width=34, height=34, bg=CARD, highlightthickness=0)
            lc.pack(side='left')
            _draw_logo_canvas(lc, 34)
        title_box = tk.Frame(left, bg=CARD); title_box.pack(side='left', padx=(10, 0))
        tk.Label(title_box, text='nxnative', bg=CARD, fg=TEXT, font=(FONT_D, 14, 'bold')).pack(anchor='w')

        right = tk.Frame(bar, bg=CARD); right.pack(side='right', padx=18)
        self.env_btn = PillButton(right, 'Checking…', self._toggle_env_panel, bg=CARD, fill=FIELD_HI, outline=BORDER, dot=FAINT, height=28, pad_x=11, font_size=9)
        self.env_btn.pack(side='left', padx=(0, 8))
        self.refresh_btn = PillButton(right, '↻  Refresh', self._recheck_env, bg=CARD, fill=FIELD_HI, outline=BORDER, height=28, pad_x=10, font_size=9)
        self.refresh_btn.pack(side='left', padx=(0, 8))
        PillButton(right, '⚙  Settings', self._open_settings, bg=CARD, fill=FIELD_HI, outline=BORDER, height=28, pad_x=10, font_size=9).pack(side='left')

        # Scrollable main container
        scroll_wrap = tk.Frame(self, bg=BG); scroll_wrap.pack(fill='both', expand=True)
        self.scroll_canvas = tk.Canvas(scroll_wrap, bg=BG, highlightthickness=0, bd=0)
        vbar = ttk.Scrollbar(scroll_wrap, orient='vertical', command=self.scroll_canvas.yview, style='Dark.Vertical.TScrollbar')
        self.scroll_canvas.configure(yscrollcommand=vbar.set)
        vbar.pack(side='right', fill='y')
        self.scroll_canvas.pack(side='left', fill='both', expand=True)

        self.wrap = tk.Frame(self.scroll_canvas, bg=BG)
        self._wrap_win = self.scroll_canvas.create_window(0, 0, window=self.wrap, anchor='nw')
        self.scroll_canvas.bind('<Configure>', lambda e: self.scroll_canvas.itemconfigure(self._wrap_win, width=e.width))
        self.wrap.bind('<Configure>', lambda e: self.scroll_canvas.configure(scrollregion=self.scroll_canvas.bbox('all')))
        self.bind_all('<MouseWheel>', self._on_mousewheel)

        inner = tk.Frame(self.wrap, bg=BG); inner.pack(fill='both', expand=True, padx=20, pady=20)
        self.inner = inner

        # 1. Environment Check & Repair Card (shown when toggled or when issues > 0)
        self.env_card = Surface(inner, pad=16, radius=10, fill=CARD, outline=BORDER, bg=BG)
        eb = self.env_card.body
        eh = tk.Frame(eb, bg=CARD); eh.pack(fill='x')
        self.env_icon = tk.Label(eh, text='🛡', bg=CARD, fg=WARN, font=(FONT_D, 15)); self.env_icon.pack(side='left', anchor='n', pady=(1, 0))
        et = tk.Frame(eh, bg=CARD); et.pack(side='left', padx=(10, 0), fill='x', expand=True)
        tk.Label(et, text='Environment Check & Repair', bg=CARD, fg=TEXT, font=(FONT_D, 11, 'bold'), anchor='w').pack(fill='x')
        self.env_sub = tk.Label(et, text='Checking toolchain, SDK, and Python packages…', bg=CARD, fg=MUTED, font=(FONT, 8), anchor='w'); self.env_sub.pack(fill='x')
        PillButton(eh, 'Recheck', self._recheck_env, bg=CARD, fill=FIELD_HI, outline=BORDER, height=26, pad_x=10, font_size=8).pack(side='right', padx=(8, 0))
        self.env_close_btn = PillButton(eh, '✕', self._hide_env_panel, bg=CARD, fill=CARD, outline=CARD, fg=MUTED, height=26, pad_x=8, font_size=9)
        tk.Frame(eb, bg=BORDER, height=1).pack(fill='x', pady=(12, 8))
        self.env_list = tk.Frame(eb, bg=CARD); self.env_list.pack(fill='x')

        # 2. Build a Game Card
        self.build_card = Surface(inner, pad=16, radius=10, fill=CARD, outline=BORDER, bg=BG)
        self.build_card.pack(fill='x', pady=(0, 16))
        bb = self.build_card.body

        bh = tk.Frame(bb, bg=CARD); bh.pack(fill='x', pady=(0, 14))
        tk.Label(bh, text='Build a Game', bg=CARD, fg=TEXT, font=(FONT_D, 12, 'bold')).pack(side='left')
        self.seg = SegmentedControl(bh, ['Single IPA', 'App + Data'], lambda i: self._set_split(bool(i)), bg=CARD, width=204, height=28)
        self.seg.pack(side='right')

        # Game Input row
        in_row = tk.Frame(bb, bg=CARD); in_row.pack(fill='x', pady=(0, 8))
        tk.Label(in_row, text='Game Input', bg=CARD, fg=MUTED, font=(FONT, 9), width=11, anchor='w').pack(side='left')
        in_wrap = tk.Frame(in_row, bg=BORDER, padx=1, pady=1); in_wrap.pack(side='left', fill='x', expand=True, padx=(0, 8))
        self.input_lbl = tk.Label(in_wrap, text='Select NSP / XCI / NSZ / XCZ files or a game folder…', bg=FIELD, fg=FAINT, font=(FONT, 9), anchor='w', cursor='hand2', padx=8, pady=5)
        self.input_lbl.pack(fill='x')
        self.input_lbl.bind('<Button-1>', lambda e: self._add_files())
        PillButton(in_row, 'Files…', self._add_files, bg=CARD, fill=FIELD_HI, outline=BORDER, height=26, pad_x=10, font_size=8).pack(side='left', padx=(0, 6))
        PillButton(in_row, 'Folder…', self._add_folder, bg=CARD, fill=FIELD_HI, outline=BORDER, height=26, pad_x=10, font_size=8).pack(side='left')

        # Picked file chips (shown when files are selected)
        self.rows = tk.Frame(bb, bg=CARD)

        # prod.keys row
        key_row = tk.Frame(bb, bg=CARD); key_row.pack(fill='x', pady=(2, 12))
        tk.Label(key_row, text='prod.keys', bg=CARD, fg=MUTED, font=(FONT, 9), width=11, anchor='w').pack(side='left')
        key_wrap = tk.Frame(key_row, bg=BORDER, padx=1, pady=1); key_wrap.pack(side='left', fill='x', expand=True, padx=(0, 8))
        key_inner = tk.Frame(key_wrap, bg=FIELD); key_inner.pack(fill='x')
        self.key_lbl = tk.Label(key_inner, text='Required for Switch 1 NSP / XCI', bg=FIELD, fg=FAINT, font=(FONT, 9), anchor='w', cursor='hand2', padx=8, pady=5)
        self.key_lbl.pack(side='left', fill='x', expand=True)
        self.key_lbl.bind('<Button-1>', lambda e: self._pick_keys())
        self.key_ok = tk.Label(key_inner, text='', bg=FIELD, fg=OK, font=(FONT, 9, 'bold'), padx=8)
        self.key_ok.pack(side='right')
        PillButton(key_row, 'Choose…', self._pick_keys, bg=CARD, fill=FIELD_HI, outline=BORDER, height=26, pad_x=10, font_size=8).pack(side='left')

        # Action bar: More Options toggle + Cancel + Build IPA
        act = tk.Frame(bb, bg=CARD); act.pack(fill='x')
        self.more_link = Link(act, '▾  More Options', self._toggle_more, color=MUTED, bg=CARD, size=9)
        self.more_link.pack(side='left')

        act_r = tk.Frame(act, bg=CARD); act_r.pack(side='right')
        self.cancel = PillButton(act_r, 'Cancel Build', self._cancel, bg=CARD, fill=BAD, outline='', fg='#ffffff', height=32, pad_x=14, font_size=9, bold=True)
        self.btn = BuildButton(act_r, self._start, progress_cb=self._on_btn_progress)
        self.btn.pack(side='right')

        # Collapsible More Options (matches ContentView.swift moreBuildOptionsView)
        self.more_frame = tk.Frame(bb, bg=CARD)
        tk.Frame(self.more_frame, bg=BORDER, height=1).pack(fill='x', pady=(14, 12))
        self.var_out = tk.StringVar(value=self.out)
        self.var_work = tk.StringVar(value=self.work_dir)
        self.var_aoc = tk.StringVar(value=self.aoc_dir)
        self.var_icon = tk.StringVar(value=self.icon_path)
        self.var_app_name = tk.StringVar(value=self.app_name)
        self.var_bundle_id = tk.StringVar(value=self.bundle_id)
        self.var_pkg_ver = tk.StringVar(value=self.package_ver)
        self.var_lang = tk.StringVar(value=self.language)
        self.var_iml = tk.BooleanVar(value=self.iml)
        self.var_motion = tk.BooleanVar(value=self.motion)
        self.var_fps = tk.BooleanVar(value=self.show_fps)

        EntryRow(self.more_frame, 'Output', self.var_out, 'Default: beside the game files',
                 [('Choose…', self._pick_out), ('Reset', self._reset_out)], font_size=8).pack(fill='x', pady=(0, 8))
        EntryRow(self.more_frame, 'Work Dir', self.var_work, 'Optional build cache folder (--work-dir)',
                 [('Choose…', lambda: self._pick_dir_var(self.var_work, 'Choose Work Dir'))], font_size=8).pack(fill='x', pady=(0, 8))
        EntryRow(self.more_frame, 'DLC Folder', self.var_aoc, 'Optional DLC RomFS folder (--aoc-dir)',
                 [('Choose…', lambda: self._pick_dir_var(self.var_aoc, 'Choose DLC Folder'))], font_size=8).pack(fill='x', pady=(0, 8))
        EntryRow(self.more_frame, 'Custom Icon', self.var_icon, 'Optional PNG/JPEG (--icon)',
                 [('Choose…', lambda: self._pick_file_var(self.var_icon, 'Choose Icon', [('Images', '*.png *.jpg *.jpeg'), ('All files', '*.*')]))], font_size=8).pack(fill='x', pady=(0, 10))

        meta = tk.Frame(self.more_frame, bg=CARD); meta.pack(fill='x', pady=(0, 10))
        for i, (var, ph) in enumerate((
            (self.var_app_name, 'App Name'),
            (self.var_bundle_id, 'Bundle ID'),
            (self.var_pkg_ver, 'Version (-p v…)'),
            (self.var_lang, 'Language'),
        )):
            col = tk.Frame(meta, bg=CARD)
            col.grid(row=0, column=i, sticky='ew', padx=(0 if i == 0 else 8, 0))
            meta.columnconfigure(i, weight=1, uniform='meta')
            tk.Label(col, text=ph, bg=CARD, fg=FAINT, font=(FONT, 8), anchor='w').pack(fill='x', pady=(0, 2))
            wrap = tk.Frame(col, bg=BORDER, padx=1, pady=1); wrap.pack(fill='x')
            tk.Entry(wrap, textvariable=var, bg=FIELD, fg=TEXT, insertbackground=ACCENT, relief='flat', bd=0, font=(FONT, 8)).pack(fill='x', ipady=3, ipadx=5)

        toggles = tk.Frame(self.more_frame, bg=CARD); toggles.pack(fill='x')
        ttk.Checkbutton(toggles, text='Increased Memory Limit', variable=self.var_iml, command=lambda: self._set_iml(self.var_iml.get()), style='Dark.TCheckbutton').pack(side='left', padx=(0, 16))
        ttk.Checkbutton(toggles, text='Motion', variable=self.var_motion, command=self._save_opts, style='Dark.TCheckbutton').pack(side='left', padx=(0, 16))
        ttk.Checkbutton(toggles, text='Show FPS', variable=self.var_fps, command=self._save_opts, style='Dark.TCheckbutton').pack(side='left')

        # Inline Progress / Result / Output (matches ContentView.swift buildProgressInlineView)
        self.prog_frame = tk.Frame(bb, bg=CARD)
        tk.Frame(self.prog_frame, bg=BORDER, height=1).pack(fill='x', pady=(14, 12))

        ph = tk.Frame(self.prog_frame, bg=CARD); ph.pack(fill='x')
        self.stage_lbl = tk.Label(ph, text='', bg=CARD, fg=TEXT, font=(FONT, 10, 'bold'), anchor='w')
        self.stage_lbl.pack(side='left', fill='x', expand=True)
        self.eta_lbl = tk.Label(ph, text='', bg=CARD, fg=MUTED, font=(MONO, 8), anchor='e')
        self.eta_lbl.pack(side='right')
        self.reveal_btn = PillButton(ph, 'Reveal Output', self._open_out, bg=CARD, fill=FIELD_HI, outline=BORDER, height=24, pad_x=10, font_size=8)

        self.prog_bar = LinearProgress(self.prog_frame, bg=CARD, height=6)
        self.prog_bar.pack(fill='x', pady=(8, 6))

        self.status = tk.Label(self.prog_frame, text='', bg=CARD, fg=MUTED, font=(FONT, 8), anchor='w')
        self.status.pack(fill='x')

        # Result banner (inside build card, matching ContentView completion state)
        self.result = Surface(self.prog_frame, pad=12, radius=8, fill='#19291f', outline='#2c5d3f', bg=CARD)
        rb = self.result.body; rb.configure(bg='#19291f')
        tk.Label(rb, text='✓', bg='#19291f', fg=OK, font=(FONT_D, 14, 'bold')).pack(side='left', padx=(0, 10))
        rt = tk.Frame(rb, bg='#19291f'); rt.pack(side='left', fill='x', expand=True)
        tk.Label(rt, text='Your IPA is ready', bg='#19291f', fg=TEXT, font=(FONT, 9, 'bold'), anchor='w').pack(fill='x')
        self.res_path = tk.Label(rt, text='', bg='#19291f', fg=MUTED, font=(MONO, 8), anchor='w', justify='left'); self.res_path.pack(fill='x')
        self.res_hint = tk.Label(rt, text='', bg='#19291f', fg=FAINT, font=(FONT, 8), anchor='w', justify='left'); self.res_hint.pack(fill='x')
        PillButton(rb, 'Show in Folder', self._open_out, bg='#19291f', fill='#233b2c', outline='#366e4c', height=26, pad_x=10, font_size=8).pack(side='right')

        # DisclosureGroup: Build Output
        det_hdr = tk.Frame(self.prog_frame, bg=CARD); det_hdr.pack(fill='x', pady=(10, 0))
        self.det_link = Link(det_hdr, '▸  Build Output (0 lines)', self._toggle_details, color=MUTED, bg=CARD, size=8)
        self.det_link.pack(side='left')
        self.det = tk.Frame(self.prog_frame, bg=BG)
        self.log = tk.Text(self.det, height=11, wrap='word', font=(MONO, 8), state='disabled', relief='flat',
                           bg=FIELD, fg='#e5e5ea', insertbackground=ACCENT, selectbackground=ACCENT_LO,
                           padx=10, pady=8, highlightthickness=1, highlightbackground=BORDER, bd=0)
        sb = ttk.Scrollbar(self.det, command=self.log.yview, style='Dark.Vertical.TScrollbar')
        self.log.configure(yscrollcommand=sb.set)
        sb.pack(side='right', fill='y'); self.log.pack(fill='both', expand=True)
        for tag, col in (('red', BAD), ('ok', OK), ('dim', FAINT), ('accent', ACCENT_HI), ('warn', WARN)):
            self.log.tag_configure(tag, foreground=col)

        # 3. Info footer card (lightweight equivalent of Your Games empty/note state on Windows)
        self.note_card = Surface(inner, pad=14, radius=10, fill=CARD, outline=BORDER, bg=BG)
        self.note_card.pack(fill='x')
        nb = self.note_card.body
        tk.Label(nb, text='Windows IPA Builder', bg=CARD, fg=TEXT, font=(FONT, 9, 'bold'), anchor='w').pack(fill='x')
        tk.Label(nb, text='Builds unsigned iOS IPAs on Windows via win/build_ipa_windows.py. Mac .app library and live game launching require macOS.',
                 bg=CARD, fg=MUTED, font=(FONT, 8), anchor='w', justify='left').pack(fill='x', pady=(2, 0))

    def _on_mousewheel(self, e):
        if self.winfo_containing(e.x_root, e.y_root) in (self.log,):
            return
        self.scroll_canvas.yview_scroll(int(-1 * (e.delta / 120)), 'units')

    def _intro(self):
        self._write('nxnative for Windows\n', 'accent')
        for k, v in (
            ('App name', "the game's own name (override in More Options)"),
            ('Bundle ID', 'org.nxnativewindows.<title ID>'),
            ('Language', "the game's default (en-US when it has it)"),
            ('Output', 'saved next to your game files'),
            ('Package', 'Single IPA, or App + Data folder'),
            ('Signing', 'ad-hoc; SideStore / Sideloadly re-signs on install'),
        ):
            self._write(f'  {k:<11}', 'dim'); self._write(f'{v}\n')
        self._write('\nChoose game files and prod.keys above, then click Build IPA.\n', 'dim')

    def _on_btn_progress(self, state, label, frac, sub):
        if not hasattr(self, 'prog_frame'): return
        if state == 'running':
            self._show_progress(True)
            self.stage_lbl.configure(text=label, fg=TEXT)
            self.prog_bar.set(frac)
            self.reveal_btn.pack_forget()
        elif state == 'done':
            self.prog_bar.set(1.0)
            self.eta_lbl.configure(text='')
        elif self.last_status_ok is None and not self.details:
            self._show_progress(False)

    def _show_progress(self, show):
        if show and not self.prog_frame.winfo_ismapped():
            self.prog_frame.pack(fill='x')
        elif not show and self.prog_frame.winfo_ismapped():
            self.prog_frame.pack_forget()
        self.after_idle(lambda: Surface.fit_all(self))

    def _toggle_env_panel(self):
        self.show_env_panel = not self.show_env_panel
        self._sync_env_panel()

    def _hide_env_panel(self):
        self.show_env_panel = False
        self._sync_env_panel()

    def _sync_env_panel(self):
        bad_req = [c for c in self.env_checks if c.get('required', True) and not c.get('ok')]
        should_show = self.show_env_panel or len(bad_req) > 0
        if should_show and not self.env_card.winfo_ismapped():
            self.env_card.pack(fill='x', pady=(0, 16), before=self.build_card)
        elif not should_show and self.env_card.winfo_ismapped():
            self.env_card.pack_forget()
        if len(bad_req) == 0 and self.env_checks:
            self.env_close_btn.pack(side='right', padx=(4, 0))
        else:
            self.env_close_btn.pack_forget()
        self.after_idle(lambda: Surface.fit_all(self))

    def _render_env_checks(self):
        for w in self.env_list.winfo_children(): w.destroy()
        for c in self.env_checks:
            ok = c.get('ok', False)
            req = c.get('required', True)
            icon, col = ('✓', OK) if ok else (('✕', BAD) if req else ('⚠', WARN))
            row = tk.Frame(self.env_list, bg=CARD); row.pack(fill='x', pady=3)
            tk.Label(row, text=icon, bg=CARD, fg=col, font=(FONT, 9, 'bold'), width=2, anchor='w').pack(side='left', anchor='n')
            col_f = tk.Frame(row, bg=CARD); col_f.pack(side='left', fill='x', expand=True)
            name = c.get('name', '')
            if not req and not ok: name += ' (optional)'
            tk.Label(col_f, text=name, bg=CARD, fg=TEXT, font=(FONT, 9, 'bold'), anchor='w').pack(fill='x')
            detail = c.get('detail') or ''
            how = c.get('how') or ''
            sub = detail if ok else (f'{detail} — {how}' if detail and how else (how or detail))
            if sub:
                tk.Label(col_f, text=sub, bg=CARD, fg=MUTED, font=(MONO, 7), anchor='w', justify='left', wraplength=740).pack(fill='x')

    def _busy(self): return bool(self.proc) or self.staging

    def _refresh(self):
        if self.staging: return   # staging owns the button until _staged/_stage_error runs
        for wdg in self.rows.winfo_children(): wdg.destroy()
        if not self.files:
            self.rows.pack_forget()
            self.input_lbl.configure(text='Select NSP / XCI / NSZ / XCZ files or a game folder…', fg=FAINT)
        else:
            parent = Path(self.files[0]).parent
            summary = f'{len(self.files)} file(s) in {parent}' if len(self.files) > 1 else self.files[0]
            self.input_lbl.configure(text=summary, fg=TEXT)
            self.rows.pack(fill='x', pady=(0, 8), before=self.key_lbl.master.master.master)
            for i, f in enumerate(self.files):
                p = Path(f)
                r = tk.Frame(self.rows, bg=FIELD, highlightthickness=1, highlightbackground=BORDER)
                r.pack(fill='x', pady=(0, 4))
                tid = title_id([f])
                kind = (p.suffix[1:].upper() if not tid else 'BASE' if tid.endswith('000') else 'UPD' if tid.endswith('800') else 'DLC')
                Badge(r, kind, bg=FIELD).pack(side='left', padx=(6, 8), pady=4)
                name = p.name if len(p.name) < 74 else p.name[:70] + '…'
                tk.Label(r, text=name, bg=FIELD, fg=TEXT, font=(FONT, 8), anchor='w').pack(side='left', fill='x', expand=True)
                x = tk.Label(r, text='✕', bg=FIELD, fg=FAINT, font=(FONT, 8), cursor='hand2', padx=8)
                x.pack(side='right')
                x.bind('<Button-1>', lambda e, i=i: self._remove(i))
                x.bind('<Enter>', lambda e, x=x: x.configure(fg=BAD))
                x.bind('<Leave>', lambda e, x=x: x.configure(fg=FAINT))
                tk.Label(r, text=human(p.stat().st_size) if p.exists() else 'missing', bg=FIELD, fg=MUTED, font=(MONO, 7)).pack(side='right', padx=(6, 2))

        if self.keys:
            self.key_lbl.configure(text=self.keys, fg=TEXT)
            self.key_ok.configure(text='✓')
        else:
            self.key_lbl.configure(text='Required for Switch 1 NSP / XCI', fg=FAINT)
            self.key_ok.configure(text='')

        self.seg.set(1 if self.split else 0)
        self.var_iml.set(self.iml)
        self.var_out.set(self.out)
        if not self._busy():
            if self.files and self.keys:
                self.btn.set('ready', 'Build IPA')
            else:
                self.btn.set('disabled', 'Build IPA')
        self.after_idle(lambda: Surface.fit_all(self))

    # ---- pickers & options ----
    def _initial(self): return self.s.get('dir') or str(Path.home())

    def _add_files(self):
        if self._busy(): return
        fs = filedialog.askopenfilenames(title='Choose game files', initialdir=self._initial(),
                                        filetypes=[('Switch games', '*.nsp *.xci *.nsz *.xcz'), ('All files', '*.*')])
        if fs:
            self.s['dir'] = str(Path(fs[0]).parent)
            for f in fs:
                if str(Path(f)) not in self.files: self.files.append(str(Path(f)))
            self._after_pick()

    def _add_folder(self):
        if self._busy(): return
        d = filedialog.askdirectory(title='Choose the game folder', initialdir=self._initial())
        if not d: return
        self.s['dir'] = d
        found = sorted(str(p) for p in Path(d).iterdir() if p.suffix.lower() in GAME_EXT)
        if not found: messagebox.showwarning('No game files', f'No NSP / XCI / NSZ / XCZ files in\n{d}'); return
        if len({title_id([f])[:12] for f in found if title_id([f])}) > 1:
            messagebox.showinfo('More than one game', 'This folder holds several games. Remove the other games\' files from the list (✕).')
        self.files = found
        if not self.keys and (Path(d) / 'prod.keys').is_file(): self.keys = str(Path(d) / 'prod.keys')
        self._after_pick()

    def _after_pick(self):
        if not self.keys:
            for f in self.files:
                k = Path(f).parent / 'prod.keys'
                if k.is_file(): self.keys = str(k); break
        self.result.pack_forget(); self._refresh()

    def _remove(self, i):
        if self._busy(): return
        del self.files[i]; self._refresh()

    def _pick_keys(self):
        if self._busy(): return
        f = filedialog.askopenfilename(title='Choose prod.keys',
                                       initialdir=str(Path(self.keys).parent) if self.keys else self._initial(),
                                       filetypes=[('Keys', '*.keys'), ('All files', '*.*')])
        if f: self.keys = str(Path(f)); self._refresh()

    def _pick_out(self):
        if self._busy(): return
        f = filedialog.asksaveasfilename(title='Save the IPA as', defaultextension='.ipa',
                                         filetypes=[('IPA', '*.ipa')], initialdir=self._initial())
        if f:
            self.out = str(Path(f))
            if hasattr(self, 'var_out'): self.var_out.set(self.out)
            self._save_opts(); self._refresh()

    def _reset_out(self):
        if self._busy(): return
        self.out = ''
        if hasattr(self, 'var_out'): self.var_out.set('')
        self._save_opts(); self._refresh()

    def _pick_dir_var(self, var, title):
        if self._busy(): return
        d = filedialog.askdirectory(title=title, initialdir=var.get() or self._initial())
        if d: var.set(str(Path(d))); self._save_opts()

    def _pick_file_var(self, var, title, filetypes):
        if self._busy(): return
        f = filedialog.askopenfilename(title=title, initialdir=str(Path(var.get()).parent) if var.get() else self._initial(), filetypes=filetypes)
        if f: var.set(str(Path(f))); self._save_opts()

    def _set_split(self, v):
        if self._busy(): return
        self.split = bool(v); self.s['split'] = self.split; save_settings(self.s); self._refresh()

    def _set_iml(self, v):
        if self._busy(): return
        self.iml = bool(v); self.s['iml'] = self.iml; save_settings(self.s); self._refresh()

    def _save_opts(self):
        self.out = self.var_out.get().strip()
        self.work_dir = self.var_work.get().strip()
        self.aoc_dir = self.var_aoc.get().strip()
        self.icon_path = self.var_icon.get().strip()
        self.app_name = self.var_app_name.get().strip()
        self.bundle_id = self.var_bundle_id.get().strip()
        self.package_ver = self.var_pkg_ver.get().strip()
        self.language = self.var_lang.get().strip()
        self.motion = bool(self.var_motion.get())
        self.show_fps = bool(self.var_fps.get())
        self.s.update(
            files=self.files, keys=self.keys, out=self.out, work_dir=self.work_dir,
            aoc_dir=self.aoc_dir, icon_path=self.icon_path, app_name=self.app_name,
            bundle_id=self.bundle_id, package_ver=self.package_ver, language=self.language,
            split=self.split, iml=self.iml, motion=self.motion, show_fps=self.show_fps,
        )
        save_settings(self.s)

    def _toggle_more(self):
        self.show_more = not self.show_more
        if self.show_more:
            kw = {'before': self.prog_frame} if self.prog_frame.winfo_ismapped() else {}
            self.more_frame.pack(fill='x', **kw)
            self.more_link.configure(text='▴  Hide Options')
        else:
            self.more_frame.pack_forget()
            self.more_link.configure(text='▾  More Options')
        self.after_idle(lambda: Surface.fit_all(self))

    def _toggle_details(self):
        self.details = not self.details
        if self.details:
            self._show_progress(True)
            self.det.pack(fill='both', expand=True, pady=(6, 0))
            self.det_link.configure(text=f'▾  Build Output ({self.log_count} lines)')
        else:
            self.det.pack_forget()
            self.det_link.configure(text=f'▸  Build Output ({self.log_count} lines)')
        self.after_idle(lambda: Surface.fit_all(self))

    # ---- Settings dialog (mirrors gui/Sources/NxNativeGUI/AppSettingsView.swift) ----
    def _open_settings(self):
        win = tk.Toplevel(self)
        win.title('Settings')
        win.configure(bg=BG)
        win.geometry('580x430'); win.minsize(520, 380)
        win.transient(self); win.grab_set()
        self.after(40, lambda: dark_title_bar(win))

        hdr = tk.Frame(win, bg=CARD, height=50); hdr.pack(fill='x'); hdr.pack_propagate(False)
        tk.Label(hdr, text='Settings', bg=CARD, fg=TEXT, font=(FONT_D, 13, 'bold')).pack(side='left', padx=20)
        PillButton(hdr, 'Done', win.destroy, bg=CARD, fill=ACCENT, outline='', fg='#ffffff', height=26, pad_x=14, font_size=9, bold=True).pack(side='right', padx=20)
        tk.Frame(win, bg=BORDER, height=1).pack(fill='x')

        body = tk.Frame(win, bg=BG); body.pack(fill='both', expand=True, padx=20, pady=16)

        c1 = Surface(body, pad=14, radius=10, fill=CARD, outline=BORDER, bg=BG); c1.pack(fill='x', pady=(0, 12))
        tk.Label(c1.body, text='Paths', bg=CARD, fg=TEXT, font=(FONT, 9, 'bold'), anchor='w').pack(fill='x', pady=(0, 8))
        repo_var = tk.StringVar(value=str(REPO or ''))
        py_var = tk.StringVar(value=' '.join(pipeline_python() or []))
        def_keys_var = tk.StringVar(value=self.keys)
        EntryRow(c1.body, 'Repository', repo_var, 'Path to nxnative checkout', font_size=8, label_width=13).pack(fill='x', pady=(0, 6))
        EntryRow(c1.body, 'Python', py_var, 'Python 3.12+ interpreter', font_size=8, label_width=13).pack(fill='x', pady=(0, 6))
        EntryRow(c1.body, 'Default keys', def_keys_var, 'Optional default prod.keys',
                 [('Choose…', lambda: self._pick_file_var(def_keys_var, 'Choose prod.keys', [('Keys', '*.keys'), ('All files', '*.*')]))],
                 font_size=8, label_width=13).pack(fill='x')

        c2 = Surface(body, pad=14, radius=10, fill=CARD, outline=BORDER, bg=BG); c2.pack(fill='x', pady=(0, 12))
        tk.Label(c2.body, text='Build Folders', bg=CARD, fg=TEXT, font=(FONT, 9, 'bold'), anchor='w').pack(fill='x', pady=(0, 8))
        EntryRow(c2.body, 'Output IPA', self.var_out, 'Default: beside the game files',
                 [('Choose…', self._pick_out)], font_size=8, label_width=13).pack(fill='x', pady=(0, 6))
        EntryRow(c2.body, 'Work Dir', self.var_work, 'Default: <title ID>_build beside game',
                 [('Choose…', lambda: self._pick_dir_var(self.var_work, 'Choose Work Dir'))], font_size=8, label_width=13).pack(fill='x')

        c3 = Surface(body, pad=14, radius=10, fill=CARD, outline=BORDER, bg=BG); c3.pack(fill='x')
        tk.Label(c3.body, text='About', bg=CARD, fg=TEXT, font=(FONT, 9, 'bold'), anchor='w').pack(fill='x', pady=(0, 4))
        tk.Label(c3.body, text=f'nxnative Windows GUI  v{GUI_VERSION}', bg=CARD, fg=MUTED, font=(FONT, 8), anchor='w').pack(fill='x')
        tk.Label(c3.body, text='Set NXW_REPO or NXW_PYTHON environment variables to override frozen-exe paths.', bg=CARD, fg=FAINT, font=(FONT, 8), anchor='w').pack(fill='x', pady=(2, 0))

        def on_close():
            k = def_keys_var.get().strip()
            if k and Path(k).is_file():
                self.keys = k
            self._save_opts(); self._refresh(); win.destroy()

        win.protocol('WM_DELETE_WINDOW', on_close)
        self.after_idle(lambda: Surface.fit_all(win))

    # ---- toolchain ----
    def _recheck_env(self):
        if self.checking_env: return
        self.checking_env = True
        self.env_btn.update_state(text='Checking…', dot=FAINT, fg=MUTED)
        self.env_sub.configure(text='Checking toolchain, SDK, and Python packages…')
        threading.Thread(target=self._doctor, daemon=True).start()

    def _doctor(self):
        try:
            if FROZEN:
                py = pipeline_python()
                if not REPO: raise OSError('repository not found beside the exe (set NXW_REPO)')
                if not py: raise OSError('no Python 3.12+ found on PATH (set NXW_PYTHON)')
                r = subprocess.run(py + [str(WIN / 'doctor.py'), '--json'], capture_output=True, text=True, encoding='utf-8', errors='replace',
                                   timeout=180, creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
                self.q.put(('doctor', json.loads(r.stdout)))
            else:
                import doctor
                self.q.put(('doctor', doctor.checks()))
        except Exception as e:
            self.q.put(('doctor', [{'name': f'doctor.py: {e}', 'ok': False, 'detail': '', 'how': '', 'required': True}]))

    def _doctor_done(self, checks):
        self.checking_env = False
        self.env_checks = checks
        bad_req = [c for c in checks if c.get('required', True) and not c.get('ok')]
        if not bad_req:
            self.env_btn.update_state(text='Environment Ready', dot=OK, fg=TEXT)
            self.env_icon.configure(text='🛡', fg=OK)
            self.env_sub.configure(text='All required tools and Python packages are installed.')
        else:
            n = len(bad_req)
            self.env_btn.update_state(text=f'{n} Env Issue{"s" if n != 1 else ""}', dot=WARN, fg=TEXT)
            self.env_icon.configure(text='⚠', fg=WARN)
            self.env_sub.configure(text=f'{n} requirement{"s" if n != 1 else ""} need attention before building games.')
            self._write('Missing tools (python win\\doctor.py explains each):\n', 'red')
            for r in bad_req:
                self._write(f'  • {r["name"]}' + (f' — {r["how"]}' if r.get('how') else '') + '\n', 'red')
        self._render_env_checks()
        self._sync_env_panel()

    # ---- build ----
    def _start(self):
        if self._busy() or not (self.files and self.keys): return
        if not Path(self.keys).is_file(): messagebox.showwarning('prod.keys', 'The prod.keys file is gone. Choose it again.'); return
        if FROZEN and not REPO:
            messagebox.showerror('Repository not found', 'This exe drives a repository checkout and none was found beside or above it.\n'
                                 'Put the nxnative-builder folder in the repository root (or keep it at win\\dist\\nxnative-builder), or set NXW_REPO to the repository folder.')
            return
        if not pipeline_python():
            messagebox.showerror('Python not found', 'No Python was found on PATH. Install Python 3.12 or later from python.org (tick "Add python.exe to PATH"), or set NXW_PYTHON to its python.exe.')
            return
        self._save_opts()
        self.staging = True; self.stage_cancel.clear(); self.cancelled = False
        self.last_status_ok = None
        self.result.pack_forget(); self.reveal_btn.pack_forget(); self._clear_log()
        self._show_progress(True)
        self._write('Preparing game files…\n', 'dim')
        self.btn.set('running', 'Preparing game files…', 0.0)
        self.status.configure(text='', fg=MUTED)
        self.eta_lbl.configure(text='')
        self.cancel.pack(side='right', padx=(0, 8))
        threading.Thread(target=self._stage_worker, args=(list(self.files),), daemon=True).start()

    def _stage_worker(self, files):
        last = [None]
        def progress(done, total, name):
            frac = done / total if total else 1.0
            if last[0] is not None and done < total and name == last[0][1] and frac - last[0][0] < 0.005: return
            last[0] = (frac, name); self.q.put(('stage_progress', (done, total, name)))
        try: folder, copied = stage_folder(files, progress=progress, cancel=self.stage_cancel)
        except StageCancelled: self.q.put(('stage_error', None))
        except (OSError, ValueError) as e: self.q.put(('stage_error', str(e)))
        else: self.q.put(('staged', (folder, copied)))

    def _stage_progress(self, v):
        if not self.staging: return
        done, total, name = v
        self.btn.set('running', 'Preparing game files…', done / total if total else 1.0)
        self.status.configure(text=f'{human(done)} of {human(total)}' + (f'   ·   {name}' if name else ''), fg=MUTED)

    def _staged(self, v):
        self.staging = False; self.cancel.pack_forget()
        folder, copied = v
        self._launch(folder, copied)

    def _stage_error(self, msg):
        self.staging = False; self.cancel.pack_forget()
        if msg is None:
            self._write('Cancelled.\n', 'red'); self.status.configure(text='Cancelled.', fg=BAD)
        else:
            messagebox.showerror('Game files', msg); self.status.configure(text='', fg=MUTED)
        self._refresh()

    def _launch(self, folder, copied):
        cmd = pipeline_python() + ['-u', str(WIN / 'build_ipa_windows.py'), str(folder), '-k', self.keys, '--progress', 'json']
        if self.out: cmd += ['-o', self.out]
        if getattr(self, 'work_dir', ''): cmd += ['--work-dir', self.work_dir]
        if getattr(self, 'aoc_dir', ''): cmd += ['--aoc-dir', self.aoc_dir]
        if getattr(self, 'icon_path', ''): cmd += ['--icon', self.icon_path]
        if getattr(self, 'app_name', ''): cmd += ['--app-name', self.app_name]
        if getattr(self, 'bundle_id', ''): cmd += ['--bundle-id', self.bundle_id]
        if getattr(self, 'package_ver', ''): cmd += ['-p', self.package_ver]
        if getattr(self, 'language', ''): cmd += ['-l', self.language]
        if self.split: cmd += ['--split-data']
        cmd += ['--entitlements' if self.iml else '--no-entitlements']
        if not getattr(self, 'motion', True): cmd += ['--no-motion']
        if not getattr(self, 'show_fps', True): cmd += ['--no-show-fps']
        self.s.update(files=self.files, keys=self.keys); save_settings(self.s)
        self._write(f'Game folder  {folder}' + ('  (hard links to your files)' if folder != Path(self.files[0]).parent else '') + '\n', 'dim')
        if copied: self._write(f'Copied (another drive, no hard link possible): {", ".join(copied)}\n', 'dim')
        self.out_ipa, self.started, self.warn = None, time.time(), []
        env = dict(os.environ, PYTHONUTF8='1', PYTHONIOENCODING='utf-8')
        mods = next((d for d in (Path(folder) / 'mods', Path(self.files[0]).parent / 'mods') if d.is_dir()), None)
        if mods: env['NXW_MODS_DIR'] = str(mods); self._write(f'Mods  {mods}\n', 'dim')
        try:
            self.proc = subprocess.Popen(cmd, cwd=str(REPO), stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env=env,
                                         creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0), text=True, encoding='utf-8', errors='replace', bufsize=1)
        except OSError as e: messagebox.showerror('Cannot start the build', str(e)); self.proc = None; self._refresh(); return
        self.result.pack_forget()
        self.btn.set('running', 'Starting…', 0.0); self.status.configure(text='', fg=MUTED)
        self.cancel.pack(side='right', padx=(0, 8))
        threading.Thread(target=self._reader, args=(self.proc,), daemon=True).start()

    def _reader(self, p):
        for line in p.stdout:
            line = line.rstrip('\n')
            try: ev = json.loads(line) if line.startswith('{') else None
            except ValueError: ev = None
            self.q.put(('ev', ev) if isinstance(ev, dict) else ('line', line))
        self.q.put(('exit', p.wait()))

    def _cancel(self):
        if self.staging:
            self.stage_cancel.set(); self.status.configure(text='Cancelling…', fg=BAD); return
        if self.proc and self.proc.poll() is None:
            subprocess.Popen(['taskkill', '/PID', str(self.proc.pid), '/T', '/F'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                             creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
            self._write('Cancelled.\n', 'red'); self.cancelled = True

    def _pump(self):
        lines = []
        try:
            for _ in range(300):
                kind, v = self.q.get_nowait()
                if kind == 'line':
                    if v.strip(): lines.append((v + '\n', 'red' if '[RED]' in v or 'Traceback' in v or 'Error' in v else None))
                    continue
                if lines: self._write_many(lines); lines = []
                if kind == 'ev': self._event(v)
                elif kind == 'exit': self._done(v)
                elif kind == 'doctor': self._doctor_done(v)
                elif kind == 'staged': self._staged(v)
                elif kind == 'stage_error': self._stage_error(v)
                elif kind == 'stage_progress': self._stage_progress(v)
        except queue.Empty: pass
        if lines: self._write_many(lines)
        self.after(80 if (self.proc or self.staging) else 400, self._pump)

    def _stage_text(self, k, name, step=''):
        nice = STAGE_NAMES.get(name, name[:1].upper() + name[1:])
        prefix = f'Stage {k} of {self.n}: ' if self.n > 0 else ''
        return prefix + nice + (f'  ·  {step}' if step else '')

    def _event(self, ev):
        e = ev.get('ev')
        if e == 'stage':
            k, self.n = ev.get('k', 0), max(ev.get('n', 1), 1); self.k = k
            self.btn.set('running', self._stage_text(k, ev.get('name', ''), ev.get('step', '')), (k - 1) / self.n)
            self.status.configure(text='', fg=MUTED)
        elif e == 'step':
            self.btn.set('running', self._stage_text(ev.get('k', 1), ev.get('name', ''), ev.get('step', '')))
        elif e == 'progress':
            k, f = ev.get('k', 1), ev.get('frac')
            if f is not None: self.btn.set('running', frac=(k - 1 + f) / self.n)
            parts = []
            if ev.get('done') is not None:
                d, t, u = ev['done'], ev.get('total'), ev.get('unit') or ''
                parts.append((human(d) + (f' of {human(t)}' if t else '')) if u == 'B' else f'{d:,}' + (f' of {t:,}' if t else '') + (f' {u}' if u else ''))
            if ev.get('eta'): self.eta_lbl.configure(text=f'ETA {format_seconds(ev["eta"])}')
            if ev.get('note'): parts.append(ev['note'])
            self.status.configure(text='   ·   '.join(parts), fg=MUTED)
        elif e == 'stage_end':
            ok = ev.get('ok', True)
            self._write(f'{"✓" if ok else "✗"}  {ev.get("name", "")}', 'ok' if ok else 'red')
            self._write(f'   {ev.get("elapsed", 0):.0f} s' + (f' · {ev["summary"]}' if ev.get('summary') else '') + '\n', 'dim')
            self.btn.set('running', frac=ev.get('k', 0) / self.n)
        elif e == 'say':
            msg = ev.get('msg', '')
            m = re.search(r'done: (.+?\.ipa)\b', msg)
            if m: self.out_ipa = m.group(1)
            if '[RED]' in msg: self.warn.append(msg.split('[RED]', 1)[1].strip())
            self._write(msg + '\n', 'red' if '[RED]' in msg else 'dim')

    def _done(self, rc):
        self.proc = None; self.cancel.pack_forget()
        took = time.time() - self.started
        if rc == 0 and self.out_ipa:
            self.last_status_ok = True
            self.btn.set('done', 'Build Again'); self.btn.frac = 0
            self.stage_lbl.configure(text='Build Complete', fg=OK)
            self.eta_lbl.configure(text='')
            self.reveal_btn.pack(side='right')
            self.status.configure(text=f'Finished in {format_seconds(took)}' + (f' · {len(self.warn)} warning(s), see Build Output' if self.warn else ''), fg=MUTED)
            data = Path(self.out_ipa).with_name(Path(self.out_ipa).stem + '-data')
            if self.split and data.is_dir():
                self.res_path.configure(text=f'{self.out_ipa}\n{data}')
                self.res_hint.configure(text="Install the IPA with Sideloadly, then copy the data folder into the app's Documents.")
            else:
                self.res_path.configure(text=self.out_ipa); self.res_hint.configure(text='Sign and install it with Sideloadly or SideStore.')
            self.result.pack(fill='x', pady=(10, 0), before=self.det_link.master)
            self._write(f'\nIPA ready → {self.out_ipa}\n', 'ok')
        else:
            self.last_status_ok = False
            self._refresh()
            last = self.warn[-1] if self.warn else ''
            self.stage_lbl.configure(text='Build Stopped', fg=BAD)
            self.eta_lbl.configure(text='')
            self.status.configure(text=(last[:140] + ('…' if len(last) > 140 else '')) if last else ('Build stopped. See Build Output.' if rc else 'Finished, but the log named no IPA.'), fg=BAD)
            if rc and not getattr(self, 'cancelled', False):
                self._write(f'\nThe build stopped (exit code {rc}). Full logs are in <TitleID>_build\\logs next to the game files.\n', 'red')
                if not self.details: self._toggle_details()
            self.cancelled = False
        self.after_idle(lambda: Surface.fit_all(self))

    def _open_out(self):
        if self.out_ipa and Path(self.out_ipa).exists(): subprocess.run(['explorer', '/select,', str(Path(self.out_ipa))])

    def _write(self, text, tag=None):
        self.log.configure(state='normal'); self.log.insert('end', text, tag); self.log.see('end'); self.log.configure(state='disabled')
        self.log_count += text.count('\n')
        self._update_det_label()

    def _write_many(self, lines):
        self.log.configure(state='normal')
        for text, tag in lines:
            self.log.insert('end', text, tag)
            self.log_count += text.count('\n')
        self.log.see('end'); self.log.configure(state='disabled')
        self._update_det_label()

    def _update_det_label(self):
        arrow = '▾' if self.details else '▸'
        self.det_link.configure(text=f'{arrow}  Build Output ({self.log_count} lines)')

    def _clear_log(self):
        self.log.configure(state='normal'); self.log.delete('1.0', 'end'); self.log.configure(state='disabled')
        self.log_count = 0
        self._update_det_label()

    def _close(self):
        if self.staging:
            if not messagebox.askyesno('Preparing game files', 'Stop preparing the game files and close?'): return
            self.stage_cancel.set()
        if self.proc and self.proc.poll() is None:
            if not messagebox.askyesno('Build running', 'Stop the build and close?'): return
            self._cancel()
        if hasattr(self, 'var_out'):
            self._save_opts()
        else:
            self.s.update(files=self.files, keys=self.keys); save_settings(self.s)
        self.destroy()


if __name__ == '__main__':
    if '--version' in sys.argv[1:] or '-V' in sys.argv[1:] or '--help' in sys.argv[1:] or '-h' in sys.argv[1:]:
        try: print(f'nxnative-builder {GUI_VERSION}' if '--help' not in sys.argv[1:] and '-h' not in sys.argv[1:] else
                   'nxnative for Windows: choose the game files and prod.keys in the window, then Build IPA.\n'
                   'The exe drives a repository checkout found beside/above it (or in NXW_REPO) and runs the pipeline\n'
                   'under the PC\'s Python 3.12+ (NXW_PYTHON names it). See win/README.md, "Windows executable".')
        except Exception: pass
        sys.exit(0)
    try:
        import ctypes; ctypes.windll.shcore.SetProcessDpiAwareness(1)
    except Exception: pass
    try:
        import gpu; gpu.prefer_power_saving()
    except Exception: pass
    App().mainloop()
