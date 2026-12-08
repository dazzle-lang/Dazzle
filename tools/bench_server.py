"""A server's memory over time (T-0476): `tests/bench_programs/server`, whose workers each
handle one request about fifty times the usual early on, measured for each `dz` named and
for its Rust half.

    python tools/bench_server.py --build stack=target/release/dz
    python tools/bench_server.py --build a=dz_a --build b=dz_b --runs 3 --no-rust

Each `--build NAME=DZ` is that `dz` building the program with regions on; the first one
also builds it with regions off (`DZ_REGIONS=0`), as `heap`. Each build runs `--runs`
times, alternating, after one untimed run, and its resident memory is read every 5 ms as
it runs: the peak, and **after**, the average over the last 40% of the run, when every
worker's big request is behind it, which is what a server holds once a burst has passed.
Resident memory is `VmRSS` on Linux and the working set on Windows.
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

PROJECT = bp.SUITE / "server"


def build(dz, cc, regions, dest):
    shutil.rmtree(PROJECT / "build", ignore_errors=True)
    env = dict(os.environ, DZ_REGIONS="1" if regions else "0")
    out = subprocess.run([str(dz), "build", "--release", "--cc", cc, str(PROJECT)],
                         capture_output=True, text=True, check=False, env=env)
    if out.returncode != 0:
        sys.exit(f"{dz} build failed:\n{out.stdout}{out.stderr}")
    shutil.copy2(PROJECT / "build" / "c" / "bin" / bp.exe("server"), dest)
    return dest


def resident(proc):
    """The process's resident memory in KiB, or None once it is gone."""
    if os.name == "nt":
        import ctypes
        from ctypes import wintypes

        class Counters(ctypes.Structure):
            _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD)] + [
                (f"f{i}", ctypes.c_size_t) for i in range(8)]

        c = Counters()
        c.cb = ctypes.sizeof(Counters)
        get = ctypes.windll.kernel32.K32GetProcessMemoryInfo
        get.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD]
        if not get(int(proc._handle), ctypes.byref(c), c.cb):
            return None
        return c.f1 // 1024
    try:
        with open(f"/proc/{proc.pid}/status") as f:
            for line in f:
                if line.startswith("VmRSS:"):
                    return int(line.split()[1])
    except OSError:
        return None
    return None


def run(cmd):
    """(wall seconds, peak MiB, after MiB, stdout's last line)."""
    start = time.perf_counter()
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    samples = []
    while proc.poll() is None:
        kib = resident(proc)
        if kib:
            samples.append(kib)
        time.sleep(0.005)
    out = proc.stdout.read()
    wall = time.perf_counter() - start
    if proc.returncode != 0 or not samples:
        sys.exit(f"{cmd[0]} exited with {proc.returncode}")
    tail = samples[int(len(samples) * 0.6):] or samples[-1:]
    last = out.strip().splitlines()[-1] if out.strip() else ""
    return wall, max(samples) / 1024, statistics.mean(tail) / 1024, last


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--build", action="append", required=True, metavar="NAME=DZ")
    ap.add_argument("--cc", default="cl" if os.name == "nt" else "clang")
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--no-rust", action="store_true")
    ap.add_argument("--args", default="", help="the program's arguments, space-separated")
    ap.add_argument("--markdown", type=Path)
    a = ap.parse_args()
    work = Path(tempfile.mkdtemp(prefix="dz-server-"))
    bins = {}
    for i, spec in enumerate(a.build):
        name, dz = spec.split("=", 1)
        if i == 0:
            bins["heap"] = build(dz, a.cc, False, work / bp.exe("heap"))
        bins[name] = build(dz, a.cc, True, work / bp.exe(name))
    if not a.no_rust:
        crate = PROJECT / "rust"
        subprocess.run(["cargo", "build", "--release", "--quiet"], cwd=crate, check=True)
        bins["rust"] = crate / "target" / "release" / bp.exe("idiomatic")
    args = a.args.split()
    names = list(bins)
    data = {n: [] for n in names}
    outputs = set()
    for r in range(a.runs + 1):
        for n in names[r % len(names):] + names[:r % len(names)]:
            wall, peak, after, last = run([str(bins[n]), *args])
            outputs.add(last)
            if r:
                data[n].append((wall, peak, after))
    if len(outputs) != 1:
        print(f"!! the builds' outputs disagree: {outputs}")
    lines = ["| Build | Time | Peak | After the big requests |", "|---|---:|---:|---:|"]
    for n in names:
        xs = data[n]
        lines.append(f"| {n} | {statistics.median(x[0] for x in xs):.3f} s "
                     f"| {max(x[1] for x in xs):.1f} MiB "
                     f"| {statistics.median(x[2] for x in xs):.1f} MiB |")
    lines += ["", f"Median of {a.runs} runs, alternating, after one untimed run; the peak is the "
              f"largest. `--cc {a.cc}`.", ""] + [f"- {k}: {v}" for k, v in bp.machine().items()]
    text = "\n".join(lines)
    print(text)
    if a.markdown:
        a.markdown.write_text(text + "\n", encoding="utf-8")
    shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
