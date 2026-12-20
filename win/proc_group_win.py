# Windows stand-in for dm/tools/proc_group.py, injected by win/build_ipa_windows.py as sys.modules['proc_group']
# before the upstream script loads (upstream's module needs POSIX process groups, killpg, SIGSTOP and
# selectors on a pipe, none of which Windows Python has).
#
# Same surface the pipeline uses: Group (context manager, .p, .stragglers, .drain, .finish(), .lines(),
# .stop(), .pause()/.resume()), run_parallel, ParallelError, describe, DRAIN, stop_all, members.
# The child starts in a new process group (CREATE_NEW_PROCESS_GROUP); stopping it runs
# taskkill /T /F on its pid, which takes the whole tree it started. There is no graceful signal to
# send a console tree on Windows, so stop() is the forceful end after the same grace wait for a
# child that is already on its way out. pause()/resume() have no Windows equivalent here and are
# no-ops (the pipeline's pause is a Mac-host feature).
import codecs, io, locale, os, queue, signal, subprocess, threading, time

GRACE = 5.0
DRAIN = 5.0
REAP = 2.0
TICK = 0.05


def members(pgid):
    """[(pid, name)] still running under the leader pid, best effort: the leader itself while it lives.
    Descendants are not enumerated (no cheap tree walk without psutil); taskkill /T reaches them anyway"""
    try:
        os.kill(pgid, 0)
        return [(pgid, '?')]
    except OSError:
        return []


def describe(stragglers):
    return ', '.join(name if pid is None else f'{name} (pid {pid})' for pid, name in stragglers)


class Group:
    def __init__(self, cmd, grace=None, drain=None, **popen):
        self.grace, self.drain = GRACE if grace is None else grace, DRAIN if drain is None else drain
        self.paused, self.stragglers, self.done = False, [], False
        if os.name == 'nt':
            popen.setdefault('creationflags', subprocess.CREATE_NEW_PROCESS_GROUP)
        else:
            popen.setdefault('start_new_session', True)
        self.p = subprocess.Popen([str(c) for c in cmd], **popen)
        self.pgid = self.p.pid

    def __enter__(self): return self

    def __exit__(self, kind, exc, tb):
        try:
            if kind is not None: self.stop(signal.SIGINT if issubclass(kind, KeyboardInterrupt) else signal.SIGTERM)
            elif not self.done: self.finish()
        finally:
            if self.p.stdout: self.p.stdout.close()
        return False

    def pause(self): self.paused = True    # no SIGSTOP on Windows; see the header
    def resume(self): self.paused = False

    def _kill_tree(self):
        if os.name == 'nt':
            subprocess.run(['taskkill', '/PID', str(self.p.pid), '/T', '/F'],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                           creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
        else:
            try: os.killpg(self.pgid, signal.SIGKILL)
            except (ProcessLookupError, PermissionError): pass

    def stop(self, sig=signal.SIGTERM):
        self.done = True
        if self.p.poll() is None:
            # A short grace for a child already finishing, then the tree goes
            try: self.p.wait(timeout=min(self.grace, 1.0))
            except subprocess.TimeoutExpired: pass
        if self.p.poll() is None:
            self._kill_tree()
        try: self.p.wait(timeout=REAP + self.grace)
        except subprocess.TimeoutExpired: pass

    def finish(self):
        self.p.wait(); self.done = True
        return self.p.returncode

    def lines(self):
        """The output of a group started with stdout=PIPE, a line at a time as text. A reader thread
        feeds a queue (select() on a pipe does not exist on Windows); ends at the end of the output,
        or drain seconds after the direct child's exit while a member still holds the pipe"""
        out = self.p.stdout
        assert out is not None, 'lines() reads a group started with stdout=PIPE'
        dec = io.IncrementalNewlineDecoder(codecs.getincrementaldecoder(locale.getpreferredencoding(False))(errors='replace'), translate=True)
        q = queue.Queue()
        def reader():
            try:
                while True:
                    data = os.read(out.fileno(), 65536)
                    if not data: break
                    q.put(data)
            except OSError:
                pass
            q.put(None)
        threading.Thread(target=reader, daemon=True).start()
        buf, end, stopped = '', None, False
        while True:
            try:
                data = q.get(timeout=0.1)
            except queue.Empty:
                data = b''
            if data is None: break
            if data:
                buf += dec.decode(data)
                *done, buf = buf.split('\n')
                for line in done: yield line + '\n'
            if end is None and self.p.poll() is not None: end = time.monotonic() + self.drain
            if end is not None and time.monotonic() >= end:
                if stopped:
                    self.stragglers.append((None, 'a process outside the group holding its output')); break
                self.stragglers += members(self.pgid) or [(None, 'a process holding its output')]
                self.stop(); stopped, end = True, time.monotonic() + REAP
        buf += dec.decode(b'', final=True)
        if buf: yield buf


def stop_all(groups, sig=signal.SIGTERM):
    for g in groups: g.stop(sig)


class ParallelError(Exception):
    def __init__(self, item, returncode, stragglers, drain, log):
        self.item, self.returncode, self.stragglers, self.drain, self.log = item, returncode, list(stragglers), drain, log
        super().__init__(f'{item}: exit {returncode}' if returncode else f'{item}: stragglers {describe(stragglers)}')


def run_parallel(items, jobs, make_cmd, log_path, *, env=None, tool='subprocess', on_done=None, poll=0.2):
    """Upstream proc_group.run_parallel's contract, on this module's Group"""
    todo = list(items)
    total = len(todo)
    limit = max(1, int(jobs))
    groups, stop_sig = {}, signal.SIGTERM
    try:
        while todo or groups:
            while todo and len(groups) < limit:
                item = todo.pop(0)
                lp = log_path(item)
                f = open(lp, 'w')
                try:
                    grp = Group(make_cmd(item), env=env, stdout=f, stderr=subprocess.STDOUT)
                except BaseException:
                    f.close(); raise
                groups[item] = (grp, f, lp)
            for item in [k for k, (grp, _, _) in groups.items() if grp.p.poll() is not None]:
                grp, f, lp = groups[item]
                if grp.p.returncode:
                    raise ParallelError(item, grp.p.returncode, (), grp.drain, lp)
                groups.pop(item)
                try:
                    rc = grp.finish()
                    if grp.stragglers:
                        msg = f'[RED] {tool} exited, but {describe(grp.stragglers)} still ran {grp.drain:g} s later and was stopped: what it writes may be incomplete\n'
                        os.write(f.fileno(), msg.encode())
                except BaseException:
                    groups[item] = (grp, f, lp); raise
                finally:
                    if item not in groups: f.close()
                if on_done is not None:
                    on_done(total - len(todo) - len(groups))
                if rc or grp.stragglers:
                    raise ParallelError(item, rc, grp.stragglers, grp.drain, lp)
            if todo or groups:
                time.sleep(poll)
    except KeyboardInterrupt:
        stop_sig = signal.SIGINT; raise
    finally:
        try:
            stop_all([grp for grp, _, _ in groups.values()], stop_sig)
        finally:
            for _, fh, _ in groups.values():
                fh.close()
            groups.clear()
