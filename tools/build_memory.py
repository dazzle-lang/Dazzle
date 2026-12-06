"""Run a build and measure it: its wall time, and the most memory it held at once.

A build is several processes, often at once: `dz` runs a C compiler on each file it
changed, `make -j` one per core, cargo one `rustc` per crate it can. Their memory is summed:
a thread samples every process under the build, found through Linux's
`/proc/<pid>/task/<tid>/children`, which touches only the build's own processes, every
SAMPLE seconds, and adds up their proportional set sizes (a shared page divided among the
processes sharing it). A process that lives less than a sample may be missed, so the result
is also never below the largest single process's resident set, which `wait4` reports for
the build and everything it waited for. Elsewhere only that is known; on Windows, nothing.

Watching costs the build time: reading a process's `smaps_rollup` walks its page tables under
its memory map's lock, and a large `dz` allocating on several threads waits for it. At 100
modules every 10 ms made `emit C` 50% slower, and every 100 ms still 6% (T-0403). So a build
that is timed is run with `watch=False`, and its memory is measured in a build of its own.

Used by `bench_programs.py` and `bench_scale.py`.
"""

import os
import subprocess
import sys
import tempfile
import threading
import time

SAMPLE = 0.01
PAGE = os.sysconf("SC_PAGE_SIZE") if hasattr(os, "sysconf") else 4096


def _tree(pid):
    """`pid` and every process under it, as far as /proc says."""
    found, todo = [], [pid]
    while todo:
        p = todo.pop()
        found.append(p)
        try:
            for tid in os.listdir(f"/proc/{p}/task"):
                with open(f"/proc/{p}/task/{tid}/children", encoding="ascii") as f:
                    todo += [int(c) for c in f.read().split()]
        except (OSError, ValueError):
            pass
    return found


def _resident(pid):
    """`pid`'s proportional set size, in bytes: its resident pages, each shared one divided
    among the processes sharing it, so eight compilers mapping one library count it once.
    Its resident set where the kernel has no `smaps_rollup`."""
    try:
        with open(f"/proc/{pid}/smaps_rollup", encoding="ascii") as f:
            for line in f:
                if line.startswith("Pss:"):
                    return int(line.split()[1]) * 1024
    except (OSError, IndexError, ValueError):
        pass
    try:
        with open(f"/proc/{pid}/statm", encoding="ascii") as f:
            return int(f.read().split()[1]) * PAGE
    except (OSError, IndexError, ValueError):
        return 0


def run(cmd, env=None, cwd=None, watch=True):
    """Run `cmd` to its end. Returns (wall seconds, CompletedProcess with text output, peak
    KiB or None). The output goes to files, not pipes, so a build that writes a lot never
    blocks on a full pipe while nobody reads it. Unwatched, no sampling slows it, and the
    peak is None."""
    with tempfile.TemporaryFile("w+", encoding="utf-8", errors="replace") as out, \
            tempfile.TemporaryFile("w+", encoding="utf-8", errors="replace") as err:
        start = time.perf_counter()
        proc = subprocess.Popen(cmd, stdout=out, stderr=err, env=env, cwd=cwd)
        if not watch or not hasattr(os, "wait4"):
            proc.wait()
            wall, code, peak = time.perf_counter() - start, proc.returncode, None
        else:
            sampled = [0]
            done = threading.Event()

            def sample():
                while not done.is_set():
                    total = sum(_resident(p) for p in _tree(proc.pid))
                    sampled[0] = max(sampled[0], total)
                    done.wait(SAMPLE)

            sampler = None
            if os.path.isdir("/proc"):
                sampler = threading.Thread(target=sample, daemon=True)
                sampler.start()
            _, status, usage = os.wait4(proc.pid, 0)
            wall = time.perf_counter() - start
            done.set()
            if sampler:
                sampler.join()
            code = os.waitstatus_to_exitcode(status)
            # Already reaped: keep Popen from waiting for it again.
            proc.returncode = code
            # macOS gives bytes, Linux KiB.
            largest = usage.ru_maxrss // 1024 if sys.platform == "darwin" else usage.ru_maxrss
            peak = max(sampled[0] // 1024, largest)
        out.seek(0)
        err.seek(0)
        return wall, subprocess.CompletedProcess(cmd, code, out.read(), err.read()), peak


class Watch:
    """Inside a `with`, the most memory every process under this one held at once, this one
    left out, as `peak_kib` once it ends (None where /proc is not there): for a build this
    script drives itself, starting a compiler per file as `make -j` does."""

    def __enter__(self):
        self.peak_kib = None
        self._thread = None
        if not os.path.isdir("/proc"):
            return self
        self._done = threading.Event()
        self._max = 0
        me = os.getpid()

        def sample():
            while not self._done.is_set():
                total = sum(_resident(p) for p in _tree(me) if p != me)
                self._max = max(self._max, total)
                self._done.wait(SAMPLE)

        self._thread = threading.Thread(target=sample, daemon=True)
        self._thread.start()
        return self

    def __exit__(self, *exc):
        if self._thread:
            self._done.set()
            self._thread.join()
            self.peak_kib = self._max // 1024
        return False
