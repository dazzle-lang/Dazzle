#!/usr/bin/env python3
"""Where regions keep their memory, program by program (T-0476): each program of
`tests/bench_programs` built by each `dz` named, at its run time, peak memory and page faults.

Each `--build NAME=DZ` is that `dz` building the program with regions on; the first one also
builds it with regions off (`DZ_REGIONS=0`), as `heap`. Every build runs `--runs` times,
alternating, after one untimed run; the report gives each build's median run time, its ratio
to `heap`'s, its largest peak memory and its median page faults. Every build must print the
same checksum.

    python tools/bench_memory.py --build t0471=C:/dz/t0471/dz.exe --build stack=target/release/dz.exe --cc cl
    python tools/bench_memory.py --build stack=target/release/dz --cc clang json load_once
    python tools/bench_memory.py --build stack=target/release/dz --quick   # do they agree?

Peak memory is the peak working set on Windows and the peak resident set elsewhere, read
by `tests/bench_programs/measure.cpp` so the interpreter's own is not counted; page
faults are `PageFaultCount` on Windows (soft and hard) and the minor faults elsewhere.

`--record` writes a run of every program to `tests/bench_programs/memory-<system>.json`
(`linux`, `windows`, `macos`), one file per operating system, which the website's
benchmarks page reads from this repository's `master` and draws as a table, so it follows
the last run recorded on each system with nothing copied by hand. Name the builds for what
they are, as the page shows them: the release a run compares against by its number, the
language as it is being built `current`:

    python tools/bench_memory.py --record --build current=target/release/dz --build 0.4=../v040/dz
"""

import argparse
import json
import os
import platform
import time
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.dont_write_bytecode = True
import bench_frame_systems as bf  # noqa: E402
import bench_programs as bp  # noqa: E402
import bench_regions as br  # noqa: E402

# Each program and its arguments; `--quick` gives the second set. Chosen for what a region's
# memory does in them: a frame's temporaries at several sizes (`frame_systems`,
# `frame_temps`), small values in nested calls (`astar`, `expr`, `generics`), arrays that grow
# (`words`, `json`), and a one-off temporary before data the program keeps (`load_once`,
# `parse_then_build`).
PROGRAMS = {
    "frame_systems": (["300"], ["30"]),
    "frame_temps": ([], []),
    "astar": ([], []),
    "words": ([], []),
    "expr": ([], []),
    "json": ([], []),
    "generics": ([], []),
    "load_once": ([], []),
    "parse_then_build": ([], ["20000"]),
    # And the rest of the suite, whose memory is mostly not in regions: what the regions'
    # memory must not make worse.
    "raytrace": ([], []),
    "nbody": ([], []),
    "ecs": ([], []),
    # The ECS as its README teaches it: a world lent to a `parallel` block, and a big list
    # made fresh each frame and stored in it, replacing the last (T-0524).
    "ecs_frames": ([], ["2000", "20"]),
    # A short thread for each small job: what a thread's regions cost it to start and end.
    "short_threads": ([], ["2000"]),
}


def build(dz, project, cc, regions):
    """`dz build --release` of `project` by `cc`, regions on or off: the binary's path."""
    env = dict(os.environ, DZ_REGIONS="1" if regions else "0")
    cmd = [str(dz), "build", "--release", "--cc", cc, str(project)]
    out = subprocess.run(cmd, capture_output=True, text=True, check=False, env=env)
    if out.returncode != 0:
        sys.exit(f"{dz} build of {project.name} failed with {cc}:\n{out.stdout}{out.stderr}")
    return project / "build" / "c" / "bin" / bp.exe(bp.module_name(project))


def measure_helper(work):
    """`tests/bench_programs/measure.cpp` built, outside Windows. A program started from
    Python reports at least the interpreter's peak (about 18 MiB) until it calls exec, which
    would hide every small program's own; the helper is small enough not to."""
    if os.name == "nt":
        return None
    cxx = next((c for c in ("clang++", "g++", "c++") if shutil.which(c)), None)
    if cxx is None:
        sys.exit("no C++ compiler to build tests/bench_programs/measure.cpp with")
    return bp.build_measure(cxx, work)


def run(cmd, measure):
    """Run `cmd`; return (wall seconds, peak KiB, page faults, stdout)."""
    if measure is None:
        return bf.run(cmd)
    done = subprocess.run([str(measure), *cmd], capture_output=True, text=True, check=False)
    if done.returncode != 0:
        sys.exit(f"{cmd[0]} exited with {done.returncode}:\n{done.stderr}")
    m = re.search(r"^measure: (\S+) (\d+) (\d+)$", done.stderr, re.M)
    if not m:
        sys.exit(f"measure printed nothing for {cmd[0]}:\n{done.stderr}")
    return float(m.group(1)), int(m.group(2)), int(m.group(3)), done.stdout


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    p.add_argument("programs", nargs="*", help=f"which programs (default: {', '.join(PROGRAMS)})")
    p.add_argument("--build", action="append", required=True, metavar="NAME=DZ",
                   help="a dz to build the programs with, regions on (repeatable)")
    p.add_argument("--cc", default="clang", help="the C compiler (default: clang)")
    p.add_argument("--runs", type=int, default=5)
    p.add_argument("--quick", action="store_true", help="small inputs where there are any, and 2 runs")
    p.add_argument("--markdown", help="also write the report here")
    p.add_argument("--record", action="store_true",
                   help="write the run to tests/bench_programs/memory-<system>.json, for the website")
    a = p.parse_args()

    builds = []
    for spec in a.build:
        name, _, dz = spec.partition("=")
        if not dz or not Path(dz).exists():
            sys.exit(f"--build {spec}: give NAME=DZ, a dz binary that exists")
        builds.append((name, Path(dz)))
    sides = [("heap", builds[0][1], False)] + [(n, dz, True) for n, dz in builds]
    programs = a.programs or list(PROGRAMS)
    for prog in programs:
        if prog not in PROGRAMS:
            sys.exit(f"no program {prog}; there are {', '.join(PROGRAMS)}")
    runs = 2 if a.quick else a.runs

    info = bp.machine()
    rows = []
    lines = [
        "| Program | Build | Run | / heap | Peak | Page faults |",
        "|---|---|---:|---:|---:|---:|",
    ]
    with tempfile.TemporaryDirectory(prefix="dz-memory-") as tmp:
        work = Path(tmp)
        measure = measure_helper(work)
        for prog in programs:
            args = PROGRAMS[prog][1 if a.quick else 0]
            binaries = {}
            for name, dz, regions in sides:
                project = br.copy_program(prog, bp.SUITE, work, name)
                binaries[name] = build(dz, project, a.cc, regions)
            names = list(binaries)
            for name in names:
                run([str(binaries[name]), *args], measure)
            got = {n: {"wall": [], "faults": [], "peak": 0} for n in names}
            sums = {}
            for r in range(runs):
                for name in names[r % len(names):] + names[:r % len(names)]:
                    wall, peak, faults, text = run([str(binaries[name]), *args], measure)
                    g = got[name]
                    g["wall"].append(wall)
                    g["faults"].append(faults)
                    g["peak"] = max(g["peak"], peak)
                    sums.setdefault(bp.checksum_of(text, f"{prog} {name}"), set()).add(name)
            if len(sums) != 1:
                sys.exit(f"{prog}: the builds disagree: {sums}")
            base = statistics.median(got["heap"]["wall"])
            for name in names:
                g = got[name]
                wall = statistics.median(g["wall"])
                lines.append(
                    f"| {prog} | {name} | {wall:.3f} s | {wall / base:.2f} | {bp.mib(g['peak'])} "
                    f"| {statistics.median(g['faults']):.0f} |")
                rows.append({"program": prog, "build": name, "seconds": round(wall, 4),
                             "ratio": round(wall / base, 3), "peak_kib": g["peak"],
                             "faults": round(statistics.median(g["faults"]))})
            print(f"{prog} done", file=sys.stderr, flush=True)

    lines += [
        "",
        f"Median of {runs} runs after one untimed run, alternating; peak is the largest. "
        "`heap` is the first build's `dz` with `DZ_REGIONS=0`.",
        "",
        f"- CPU: {info['cpu']}",
        f"- OS: {info['os']}",
        f"- `{a.cc}`: {bp.first_line([a.cc, '--version'] if a.cc != 'cl' else [a.cc])}",
    ]
    for name, dz in builds:
        lines.append(f"- `{name}`: {bp.first_line([str(dz), '--version'])}")
    report = "\n".join(lines) + "\n"
    print(report)
    if a.markdown:
        Path(a.markdown).write_text(report, encoding="utf-8")
    if a.record:
        if a.quick or set(programs) != set(PROGRAMS):
            sys.exit("--record needs every program at its full size: not recorded")
        system = {"Windows": "windows", "Darwin": "macos"}.get(platform.system(), "linux")
        commit = subprocess.run(["git", "-C", str(bp.ROOT), "rev-parse", "--short=7", "HEAD"],
                                capture_output=True, text=True).stdout.strip()
        now = time.localtime()
        compiler = bp.first_line([a.cc, "--version"] if a.cc != "cl" else [a.cc])
        out = {
            "system": system,
            "date": time.strftime("%Y-%m-%d", now),
            "time": time.strftime("%H:%M", now),
            "commit": commit,
            "machine": {**info, "cc": a.cc, "compiler": compiler},
            "runs": runs,
            "builds": ["heap", *[n for n, _ in builds]],
            "results": rows,
        }
        path = bp.SUITE / f"memory-{system}.json"
        path.write_text(json.dumps(out, indent=2) + "\n", encoding="utf-8")
        print(f"written to {path.relative_to(bp.ROOT)}, which the website reads", file=sys.stderr)


if __name__ == "__main__":
    main()
