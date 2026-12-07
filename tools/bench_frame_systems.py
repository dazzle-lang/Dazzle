#!/usr/bin/env python3
"""A game's frame of several systems (T-0471): `tests/bench_programs/frame_systems`, whose
systems' temporaries come and go at different sizes and rates, measured for each `dz` named.

Each `--build NAME=DZ` is that `dz` building the program with regions on; the first one
also builds it with regions off (`DZ_REGIONS=0`), as `heap`. Every build runs `--runs` times,
alternating, after one untimed run; the report gives, for each, the median over the runs of
the program's own median, 99th percentile and slowest frame, the median wall time, the
largest peak memory, and the median page faults: what the operating system did to give the
program memory it had not touched, which is most of what a `malloc` of a large block costs
where the heap returns such blocks to the system (Windows does, above about 1 MiB).

    python tools/bench_frame_systems.py --build before=../old/dz.exe --build now=target/release/dz.exe
    python tools/bench_frame_systems.py --build now=target/release/dz --cc clang --runs 11
    python tools/bench_frame_systems.py --build now=target/release/dz --quick   # do they agree?
    python tools/bench_frame_systems.py --build a=dz_a --build b=dz_b --each    # the slow frames

`--each` has the program print every frame and adds a second table: the frames in which the
flow field's spike ran and those in which it did not, each pooled over every run, at their
median, 90th and 99th percentile and slowest, and the lowest and highest of the runs' own 99th
percentiles, which says whether a difference in p99 is more than the runs' spread.

Peak memory is the peak working set on Windows and the peak resident set elsewhere; page
faults are `PageFaultCount` on Windows (soft and hard) and the minor faults elsewhere.
"""

import argparse
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.dont_write_bytecode = True
import bench_programs as bp  # noqa: E402
import bench_regions as br  # noqa: E402

PROGRAM = "frame_systems"


def build(dz, project, cc, regions, dest):
    """`dz build --release` of `project` by `cc`, regions on or off, copied to `dest`."""
    shutil.rmtree(project / "build", ignore_errors=True)
    env = dict(os.environ)
    env["DZ_REGIONS"] = "1" if regions else "0"
    cmd = [str(dz), "build", "--release", "--cc", cc, str(project)]
    out = subprocess.run(cmd, capture_output=True, text=True, check=False, env=env)
    if out.returncode != 0:
        sys.exit(f"{dz} build failed with {cc}:\n{out.stdout}{out.stderr}")
    shutil.copy2(project / "build" / "c" / "bin" / bp.exe(PROGRAM), dest)
    return dest


def faults_windows(proc):
    """The page faults of the finished `proc`, read while Popen still holds its handle."""
    import ctypes
    from ctypes import wintypes

    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD)] + [
            (f"f{i}", ctypes.c_size_t) for i in range(8)
        ]

    counters = Counters()
    counters.cb = ctypes.sizeof(Counters)
    get = ctypes.windll.kernel32.K32GetProcessMemoryInfo
    get.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD]
    get.restype = wintypes.BOOL
    if not get(int(proc._handle), ctypes.byref(counters), counters.cb):
        sys.exit("GetProcessMemoryInfo failed")
    return counters.PageFaultCount, counters.f0 // 1024


def run(cmd):
    """Run `cmd`; return (wall seconds, peak KiB, page faults, stdout)."""
    start = time.perf_counter()
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if os.name == "nt":
        out, err = proc.communicate()
        wall = time.perf_counter() - start
        faults, peak = faults_windows(proc)
        code = proc.returncode
    else:
        out = proc.stdout.read()
        err = proc.stderr.read()
        _, status, usage = os.wait4(proc.pid, 0)
        wall = time.perf_counter() - start
        code = os.waitstatus_to_exitcode(status)
        peak = usage.ru_maxrss // 1024 if sys.platform == "darwin" else usage.ru_maxrss
        faults = usage.ru_minflt
        proc.returncode = code
    if code != 0:
        sys.exit(f"{cmd[0]} exited with {code}:\n{err}")
    return wall, peak, faults, out


def frames_of(text, what):
    """The `frame_us p50 … p99 … max …` line's three numbers, in microseconds."""
    for line in text.splitlines():
        if line.startswith("frame_us "):
            f = line.split()
            return int(f[2]), int(f[4]), int(f[6])
    sys.exit(f"{what} printed no `frame_us` line:\n{text}")


def each_of(text):
    """Every `frame <i> <us> <spike>` line: (microseconds, spike) pairs."""
    out = []
    for line in text.splitlines():
        if line.startswith("frame "):
            f = line.split()
            out.append((int(f[2]), f[3] == "1"))
    return out


def pct(xs, q):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, (len(xs) - 1) * q // 100)] if xs else 0


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    p.add_argument("--build", action="append", required=True, metavar="NAME=DZ",
                   help="a dz to build the program with, regions on (repeatable)")
    p.add_argument("--cc", default=None, help="comma-separated C compilers (default: clang,gcc)")
    p.add_argument("--frames", type=int, default=600)
    p.add_argument("--runs", type=int, default=7)
    p.add_argument("--quick", action="store_true", help="30 frames and 2 runs")
    p.add_argument("--markdown", help="also write the report here")
    p.add_argument("--each", action="store_true", help="also the spike and quiet frames, pooled")
    a = p.parse_args()

    builds = []
    for spec in a.build:
        name, _, dz = spec.partition("=")
        if not dz or not Path(dz).exists():
            sys.exit(f"--build {spec}: give NAME=DZ, a dz binary that exists")
        builds.append((name, Path(dz)))
    sides = [("heap", builds[0][1], False)] + [(n, dz, True) for n, dz in builds]
    compilers = a.cc.split(",") if a.cc else [c for c in ("clang", "gcc") if shutil.which(c)]
    if not compilers:
        sys.exit("no C compiler found; pass --cc")
    frames = 30 if a.quick else a.frames
    runs = 2 if a.quick else a.runs

    info = bp.machine()
    lines = []
    slow = []
    args = [str(frames)] + (["each"] if a.each else [])
    with tempfile.TemporaryDirectory(prefix="dz-frame-systems-") as tmp:
        work = Path(tmp)
        for cc in compilers:
            binaries = {}
            for name, dz, regions in sides:
                project = br.copy_program(PROGRAM, bp.SUITE, work, f"{name}-{cc}")
                binaries[name] = build(dz, project, cc, regions,
                                       work / bp.exe(f"run-{name}-{cc}"))
            names = list(binaries)
            for name in names:
                run([str(binaries[name]), *args])
            got = {n: {"p50": [], "p99": [], "max": [], "wall": [], "faults": [], "peak": 0,
                       "spike": [], "quiet": []}
                   for n in names}
            sums = {}
            for r in range(runs):
                order = names[r % len(names):] + names[:r % len(names)]
                for name in order:
                    wall, peak, faults, text = run([str(binaries[name]), *args])
                    p50, p99, slowest = frames_of(text, f"{name} with {cc}")
                    g = got[name]
                    g["p50"].append(p50)
                    g["p99"].append(p99)
                    g["max"].append(slowest)
                    g["wall"].append(wall)
                    g["faults"].append(faults)
                    g["peak"] = max(g["peak"], peak)
                    if a.each:
                        f = each_of(text)
                        g["spike"].append([us for us, sp in f if sp])
                        g["quiet"].append([us for us, sp in f if not sp])
                    sums.setdefault(bp.checksum_of(text, f"{name} with {cc}"), set()).add(name)
            if len(sums) != 1:
                sys.exit(f"{PROGRAM} with {cc}: the builds disagree: {sums}")
            print(f"{cc} done", file=sys.stderr)
            if not lines:
                lines = [
                    "| Compiler | Build | Frame p50 | Frame p99 | Slowest frame | Run | Peak "
                    "| Page faults |",
                    "|---|---|---:|---:|---:|---:|---:|---:|",
                ]
            med = statistics.median
            for name in names:
                g = got[name]
                lines.append(
                    f"| {cc} | {name} | {med(g['p50']) / 1000:.2f} ms | {med(g['p99']) / 1000:.2f} ms "
                    f"| {med(g['max']) / 1000:.2f} ms | {med(g['wall']):.3f} s | {bp.mib(g['peak'])} "
                    f"| {med(g['faults']):,.0f} |")
                if a.each:
                    for kind in ("spike", "quiet"):
                        runs_of = g[kind]
                        pooled = [us for r in runs_of for us in r]
                        per_run = [pct(r, 99) for r in runs_of]
                        slow.append(
                            f"| {cc} | {name} | {kind} | {len(runs_of[0]) if runs_of else 0} "
                            f"| {pct(pooled, 50) / 1000:.2f} | {pct(pooled, 90) / 1000:.2f} "
                            f"| {pct(pooled, 99) / 1000:.2f} | {max(pooled, default=0) / 1000:.2f} "
                            f"| {min(per_run, default=0) / 1000:.2f}–{max(per_run, default=0) / 1000:.2f} |")
    if slow:
        lines += [
            "",
            "| Compiler | Build | Frames | How many a run | p50 ms | p90 ms | p99 ms | Slowest ms "
            "| Runs' own p99, ms |",
            "|---|---|---|---:|---:|---:|---:|---:|---|",
        ] + slow
    lines += [
        "",
        f"{frames} frames; each figure is the median of {runs} runs, alternating, but peak "
        "memory, which is the largest. `heap` is the first build's `dz` with `DZ_REGIONS=0`.",
        "",
        f"- CPU: {info['cpu']} ({info['cores']} threads)",
        f"- OS: {info['os']}",
    ]
    for cc in compilers:
        lines.append(f"- `{cc}`: {bp.first_line([cc, '--version'])}")
    for name, dz in builds:
        lines.append(f"- `{name}`: {bp.first_line([str(dz), '--version'])}")
    text = "\n".join(lines) + "\n"
    print(text)
    if a.markdown:
        Path(a.markdown).write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()
