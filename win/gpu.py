# GPU policy for the Windows port: the GPU is used only when a step genuinely needs it,
# and today no step does. Every shader tool in the pipeline (Apple's metal / metallib /
# metal-tt, spirv-cross, glslangValidator, the dmsh translator) is an offline compiler:
# it reads shader source and writes a library, on the CPU, without opening a graphics
# device. The GUI is tkinter (GDI); Windows' compositor may put its window on the
# integrated GPU, which is the shell's business and costs nothing at idle. There is no
# CUDA, NVENC or ffmpeg path anywhere in win/.
#
# So the policy is a guard, not a scheduler:
#   NXW_GPU=auto (default) / off -- child processes inherit an environment that cannot
#       wake a discrete GPU through CUDA or PRIME offload, and the GUI exe asks Windows
#       for the power-saving GPU. Nothing enumerates adapters, at startup or ever.
#   NXW_GPU=on -- opt-in: the environment is left untouched, for a future CUDA/NVENC
#       step or for debugging. Naming it is a decision, like NXW_CORES.
#
# Detection, where it happens at all (doctor's report line), reads adapter names from
# the registry. It never loads a driver library, opens a device or creates a CUDA
# context, so checking cannot wake a sleeping discrete GPU.
import os, re

_POLICIES = ('auto', 'off', 'on')

# Known Nvidia profiles, keyed by a name fragment. Only facts that change a decision:
# VRAM (how many GPU-context jobs could ever run at once without oversubscribing),
# compute capability and NVENC generation (what an opt-in CUDA/encode step may assume).
# An unlisted Nvidia card gets the conservative profile, never an optimistic one.
_PROFILES = (
    ('GTX 1650', {'vram_gb': 4, 'compute': '7.5', 'nvenc': 6, 'arch': 'Turing'}),
    ('GTX 1660', {'vram_gb': 6, 'compute': '7.5', 'nvenc': 6, 'arch': 'Turing'}),
    ('RTX 20', {'vram_gb': 6, 'compute': '7.5', 'nvenc': 6, 'arch': 'Turing'}),
    ('RTX 30', {'vram_gb': 8, 'compute': '8.6', 'nvenc': 7, 'arch': 'Ampere'}),
    ('RTX 40', {'vram_gb': 8, 'compute': '8.9', 'nvenc': 8, 'arch': 'Ada'}),
    ('RTX 50', {'vram_gb': 8, 'compute': '12.0', 'nvenc': 9, 'arch': 'Blackwell'}),
)
_CONSERVATIVE = {'vram_gb': 2, 'compute': None, 'nvenc': None, 'arch': None}


def policy(env=None):
    """'auto', 'off' or 'on'. A mistyped NXW_GPU falls back to auto, never to a crash
    and never to on: waking the GPU must be spelled correctly to count as intent."""
    raw = (env or {}).get('NXW_GPU') if env is not None else os.environ.get('NXW_GPU')
    v = str(raw).strip().lower() if raw else 'auto'
    return v if v in _POLICIES else 'auto'


def child_env(env=None):
    """The environment build subprocesses inherit. auto/off pin CUDA and PRIME offload
    off so no tool, present or future, can wake the discrete GPU by accident; a step
    that one day genuinely needs the GPU runs under NXW_GPU=on and gets the untouched
    environment. Returns a new dict; the caller's is not mutated."""
    out = dict(os.environ if env is None else env)
    if policy(out) != 'on':
        out['CUDA_VISIBLE_DEVICES'] = '-1'        # no CUDA device is visible, so none wakes
        out['__NV_PRIME_RENDER_OFFLOAD'] = '0'    # Linux/Wine path: no render offload
        out['__GLX_VENDOR_LIBRARY_NAME'] = 'mesa'  # GL, if anything asks, stays off Nvidia
    return out


def apply_env():
    """Pin this process's environment for every child it spawns (the driver calls this
    once at startup; subprocesses inherit os.environ by default)."""
    pinned = child_env()
    for k in ('CUDA_VISIBLE_DEVICES', '__NV_PRIME_RENDER_OFFLOAD', '__GLX_VENDOR_LIBRARY_NAME'):
        if k in pinned:
            os.environ[k] = pinned[k]


def adapter_names():
    """Display adapter names from the registry (Windows) -- names only, no device is
    opened and no driver library loaded, so a sleeping discrete GPU stays asleep.
    NXW_GPU_NAME overrides, for tests and for machines the registry describes oddly."""
    override = os.environ.get('NXW_GPU_NAME')
    if override:
        return [override]
    if os.name != 'nt':
        return []
    names = []
    try:
        import winreg
        base = r'SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}'
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, base) as cls:
            for i in range(winreg.QueryInfoKey(cls)[0]):
                try:
                    with winreg.OpenKey(cls, winreg.EnumKey(cls, i)) as sub:
                        name, _ = winreg.QueryValueEx(sub, 'DriverDesc')
                        if name:
                            names.append(str(name))
                except OSError:
                    continue   # a subkey without DriverDesc is not an adapter; skip it
    except OSError:
        return []
    return names


def nvidia_profile(names=None):
    """The Nvidia profile for this machine, or None without an Nvidia adapter. Pure
    name matching over adapter_names(); injectable for tests."""
    for name in (adapter_names() if names is None else names):
        if 'nvidia' not in name.lower() and 'geforce' not in name.lower():
            continue
        for fragment, profile in _PROFILES:
            if fragment.lower() in name.lower():
                return dict(profile, name=name)
        return dict(_CONSERVATIVE, name=name)
    return None


def gpu_jobs(profile=None, env=None):
    """How many GPU-context jobs may run at once. Zero unless NXW_GPU=on: GPU work is
    opt-in, so the default answer to 'how much GPU parallelism' is none. When opted
    in, one job per 2 GiB of VRAM (a shader-compile context plus its buffers), at
    least one -- on a 4 GiB GTX 1650 that is 2, which cannot oversubscribe the card
    alongside the desktop. CPU shader parallelism is cores.ram_capped_jobs(), a
    separate, larger number; this cap binds only work that holds VRAM."""
    if policy(env) != 'on':
        return 0
    p = nvidia_profile() if profile is None else profile
    if not p:
        return 0
    return max(1, int(p['vram_gb']) // 2)


def prefer_power_saving(exe=None):
    """Ask Windows to run this exe on the power-saving (integrated) GPU, via the same
    per-app preference the Settings app writes. Best-effort and silent on failure:
    it is a preference, not a requirement, and only the GUI exe is named -- pinning
    python.exe would follow every Python program on the machine. Skipped under
    NXW_GPU=on, where the user has asked for the discrete GPU."""
    if os.name != 'nt' or policy() == 'on':
        return False
    exe = exe or (os.sys.executable if getattr(os.sys, 'frozen', False) else None)
    if not exe:
        return False
    try:
        import winreg
        key = r'Software\Microsoft\DirectX\UserGpuPreferences'
        with winreg.CreateKey(winreg.HKEY_CURRENT_USER, key) as k:
            winreg.SetValueEx(k, os.path.abspath(exe), 0, winreg.REG_SZ, 'GpuPreference=1;')
        return True
    except OSError:
        return False


def describe(names=None, env=None):
    """One log line: the policy, and the Nvidia profile when there is one."""
    p = nvidia_profile(names)
    bits = [f'GPU {policy(env)} (offline shader compile is CPU-only; no step opens a GPU)']
    if p:
        spec = f"{p['vram_gb']} GiB"
        if p['compute']:
            spec += f", compute {p['compute']}, NVENC gen {p['nvenc']}"
        bits.append(f"{p['name']} ({spec})")
    return ', '.join(bits)
