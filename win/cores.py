# Build parallelism and power policy for the Windows port, in one place so every pool sizes
# itself the same way: all logical cores minus one for CPU work (one core stays with the
# desktop, the editor and the game being tested), half of that on battery power, and a
# bounded multiple for disk work. NXW_CORES overrides the count outright (and the battery
# halving with it: naming a number is a decision, not a hint). NXW_PRIORITY=normal opts out
# of the below-normal process priority build entry points ask for.
#
# No CPU affinity is set anywhere, on purpose: on hybrid parts (performance and efficiency
# cores) the Windows scheduler already knows each core's efficiency class and migrates
# threads as thermals and foreground load change. Pinning build threads to a fixed mask
# would strand them on efficiency cores when performance cores idle, or fight the
# foreground app when they do not. Priority class plus a job count is the whole lever.
import os


def _override(env):
    raw = (env or {}).get('NXW_CORES') if env is not None else os.environ.get('NXW_CORES')
    try:
        n = int(raw) if raw is not None and str(raw).strip() else None
    except ValueError:
        return None   # a mistyped override falls back to the policy, never to a crash mid-build
    return n if n and n > 0 else None


def on_battery():
    """True on battery power, False on mains, None where it cannot be told (not Windows, or
    the call fails). GetSystemPowerStatus reports ACLineStatus 0 offline / 1 online / 255
    unknown; only a definite offline counts as battery, so a desktop never halves."""
    if os.name != 'nt':
        return None
    try:
        import ctypes

        class _Power(ctypes.Structure):
            _fields_ = [('ACLineStatus', ctypes.c_ubyte), ('BatteryFlag', ctypes.c_ubyte),
                        ('BatteryLifePercent', ctypes.c_ubyte), ('SystemStatusFlag', ctypes.c_ubyte),
                        ('BatteryLifeTime', ctypes.c_ulong), ('BatteryFullLifeTime', ctypes.c_ulong)]

        st = _Power()
        if not ctypes.windll.kernel32.GetSystemPowerStatus(ctypes.byref(st)):
            return None
        return {0: True, 1: False}.get(st.ACLineStatus)
    except Exception:
        return None


def cpu_jobs(count=None, battery=None, env=None):
    """CPU-bound workers: every logical core minus one, at least one, halved (rounding
    down, at least one) on battery. count and battery are injectable for tests; battery
    None asks the OS. An NXW_CORES override wins over both the count and the battery."""
    over = _override(env)
    if over is not None:
        return over
    n = count if count is not None else (os.cpu_count() or 2)
    jobs = max(1, int(n) - 1)
    if battery is None:
        battery = on_battery()
    if battery:
        jobs = max(1, jobs // 2)
    return jobs


def io_jobs(jobs=None, **kw):
    """Disk-bound workers (hard-linking or copying many files): twice the CPU count keeps
    the storage queue fed without a thread storm on small machines, capped at 16 because
    past that the disk, not the thread count, is the limit."""
    return max(1, min(16, 2 * (jobs if jobs is not None else cpu_jobs(**kw))))


def ram_capped_jobs(ram_gb=None, jobs=None, **kw):
    """cpu_jobs(), capped at roughly one worker per GiB of RAM: shader workers each hold a
    package in memory, so a many-core, low-RAM machine must not spawn itself into the
    pagefile. Unknown RAM (0 or None) applies no cap."""
    jobs = jobs if jobs is not None else cpu_jobs(**kw)
    if ram_gb:
        jobs = min(jobs, max(1, int(ram_gb)))
    return max(1, jobs)


def parse_efficiency_classes(buf):
    """{efficiency class: logical processor count} from a
    GetLogicalProcessorInformationEx(RelationProcessorCore) buffer, or None if the buffer
    does not parse. Each entry: Relationship and Size (DWORDs), then
    PROCESSOR_RELATIONSHIP (Flags, EfficiencyClass, 20 reserved bytes, GroupCount WORD,
    then GroupCount GROUP_AFFINITY records of Mask ULONG_PTR + Group WORD + 3 reserved
    WORDs). Higher class means a faster core; one class means a homogeneous part."""
    import struct
    out, off = {}, 0
    try:
        while off + 8 <= len(buf):
            rel, size = struct.unpack_from('<II', buf, off)
            if size < 8 or off + size > len(buf):
                return None
            if rel == 0:   # RelationProcessorCore
                if size < 8 + 24:
                    return None
                eff = buf[off + 8 + 1]
                groups = struct.unpack_from('<H', buf, off + 8 + 22)[0]
                n = 0
                for g in range(groups):
                    at = off + 8 + 24 + g * 16
                    if at + 8 > off + size:
                        return None
                    n += bin(struct.unpack_from('<Q', buf, at)[0]).count('1')
                out[eff] = out.get(eff, 0) + max(1, n)
            off += size
    except (struct.error, IndexError):
        return None
    return out or None


def hybrid_counts():
    """{efficiency class: logical processor count} on Windows, else None. Best effort:
    any failure returns None and callers simply do not mention hybrid cores. The counts
    inform logs and the doctor only; sizing stays all-cores-minus-one and the scheduler
    places the threads (see the module note on affinity)."""
    if os.name != 'nt':
        return None
    try:
        import ctypes
        k32 = ctypes.windll.kernel32
        need = ctypes.c_ulong(0)
        k32.GetLogicalProcessorInformationEx(0, None, ctypes.byref(need))
        if not need.value:
            return None
        buf = ctypes.create_string_buffer(need.value)
        if not k32.GetLogicalProcessorInformationEx(0, buf, ctypes.byref(need)):
            return None
        return parse_efficiency_classes(buf.raw[:need.value])
    except Exception:
        return None


def describe():
    """One log line naming the policy as it applies on this machine."""
    cpu, io = cpu_jobs(), io_jobs()
    bits = [f'{cpu} CPU job(s), {io} I/O job(s)']
    if _override(None) is not None:
        bits.append('NXW_CORES override')
    elif on_battery():
        bits.append('on battery, halved')
    hybrid = hybrid_counts()
    if hybrid and len(hybrid) > 1:
        bits.append('hybrid cores ' + '/'.join(f'class {k}: {v}' for k, v in sorted(hybrid.items())))
    return ', '.join(bits)


BELOW_NORMAL_PRIORITY_CLASS = 0x00004000


def set_build_priority(env=None, platform=None):
    """Drop this process (and, by inheritance, the compilers and linkers it starts) to
    BELOW_NORMAL_PRIORITY_CLASS on Windows, so a full build yields to the foreground app
    instead of competing with it at equal priority. Returns True when the class was set.
    NXW_PRIORITY=normal opts out; off Windows it is a no-op. Never raises: priority is a
    courtesy, not a build requirement."""
    env = os.environ if env is None else env
    if str(env.get('NXW_PRIORITY', '')).strip().lower() == 'normal':
        return False
    if (platform if platform is not None else os.name) != 'nt':
        return False
    try:
        import ctypes
        k32 = ctypes.windll.kernel32
        return bool(k32.SetPriorityClass(k32.GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS))
    except Exception:
        return False


def clamp_fork_pools(env, warn):
    """Windows has no fork, so the upstream multiprocessing pools must stay in-process:
    DMSH_PROCS above 0 and DM_REWRITE_J above 1 crash there. Clamp preset values down and
    say so through warn(message); returns the warnings issued. Defaults are the caller's
    to set first (setdefault), this only repairs values a user or a stale environment
    carried in."""
    warnings = []
    for key, cap in (('DMSH_PROCS', 0), ('DM_REWRITE_J', 1)):
        raw = env.get(key)
        if raw is None:
            continue
        try:
            value = int(raw)
        except (TypeError, ValueError):
            value = None
        if value is None or value > cap:
            env[key] = str(cap)
            msg = f'warning: {key}={raw} cannot run on Windows (its worker pool needs fork); using {key}={cap}'
            warnings.append(msg)
            warn(msg)
    return warnings
