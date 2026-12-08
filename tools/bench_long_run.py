#!/usr/bin/env python3
"""A real game over a long run (T-0491): `tests/bench_programs/roguelike_frames`, the game of
`examples/roguelike` played by its autopilot, built by each `dz` named and with every value
on the heap, and run at several lengths. For each: run time, its frames' median, 99th and
99.9th percentile and longest, peak memory and page faults.

The question is whether the program scales as it plays: whether its peak memory and its
slow frames stay where they are as the run grows tenfold and a hundredfold, which a program
whose memory leaks, fragments or is kept by a heuristic gone wrong does not.

    python3 tools/bench_long_run.py --build current=target/release/dz --build 0.4=../v040/dz
    python3 tools/bench_long_run.py --build current=target/release/dz --turns 2000,20000

Each `--build NAME=DZ` builds the program with regions on; the first also builds it with
regions off (`DZ_REGIONS=0`), as `heap`. Every build runs `--runs` times at each length,
alternating, after one untimed run; times and percentiles are medians, the longest frame
and the peak the largest. Every build must print the same checksum. Peak memory and page
faults are read as `tools/bench_memory.py` reads them.
"""

import argparse
import re
import statistics
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.dont_write_bytecode = True
import bench_memory as bm  # noqa: E402
import bench_programs as bp  # noqa: E402
import bench_regions as br  # noqa: E402

PROGRAM = "roguelike_frames"
FRAMES_PER_TURN = "4"


def frame_times(text):
    m = re.search(r"^frame_us p50 (\d+) p99 (\d+) p999 (\d+) max (\d+)$", text, re.M)
    if not m:
        sys.exit(f"{PROGRAM} printed no frame times:\n{text}")
    return [int(g) for g in m.groups()]


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--build", action="append", required=True, metavar="NAME=DZ",
                   help="a dz to build the program with, regions on (repeatable)")
    p.add_argument("--cc", default="clang", help="the C compiler (default: clang)")
    p.add_argument("--runs", type=int, default=3)
    p.add_argument("--turns", default="2000,20000,200000",
                   help="the lengths of run, in turns of 4 frames (default: 2000,20000,200000)")
    p.add_argument("--markdown", help="also write the report here")
    a = p.parse_args()

    builds = []
    for spec in a.build:
        name, _, dz = spec.partition("=")
        if not dz or not Path(dz).exists():
            sys.exit(f"--build {spec}: give NAME=DZ, a dz binary that exists")
        builds.append((name, Path(dz).resolve()))
    sides = [("heap", builds[0][1], False)] + [(n, dz, True) for n, dz in builds]
    lengths = [int(t) for t in a.turns.split(",")]

    info = bp.machine()
    lines = [
        "| Turns | Build | Run | / heap | Frame p50 | p99 | p99.9 | Longest | Peak | Page faults |",
        "|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|",
    ]
    with tempfile.TemporaryDirectory(prefix="dz-long-run-") as tmp:
        work = Path(tmp)
        measure = bm.measure_helper(work)
        binaries = {}
        for name, dz, regions in sides:
            project = br.copy_program(PROGRAM, bp.SUITE, work, name)
            binaries[name] = bm.build(dz, project, a.cc, regions)
        names = list(binaries)
        for turns in lengths:
            args = [str(turns), FRAMES_PER_TURN]
            for name in names:
                bm.run([str(binaries[name]), *args], measure)
            got = {n: {"wall": [], "faults": [], "peak": 0, "frames": []} for n in names}
            sums = {}
            for r in range(a.runs):
                for name in names[r % len(names):] + names[:r % len(names)]:
                    wall, peak, faults, text = bm.run([str(binaries[name]), *args], measure)
                    g = got[name]
                    g["wall"].append(wall)
                    g["faults"].append(faults)
                    g["peak"] = max(g["peak"], peak)
                    g["frames"].append(frame_times(text))
                    sums.setdefault(bp.checksum_of(text, f"{PROGRAM} {name}"), set()).add(name)
            if len(sums) != 1:
                sys.exit(f"{turns} turns: the builds disagree: {sums}")
            base = statistics.median(got["heap"]["wall"])
            for name in names:
                g = got[name]
                wall = statistics.median(g["wall"])
                p50, p99, p999 = (statistics.median(f[i] for f in g["frames"]) for i in range(3))
                longest = max(f[3] for f in g["frames"])
                lines.append(
                    f"| {turns:,} | {name} | {wall:.3f} s | {wall / base:.2f} | {p50:.0f} µs "
                    f"| {p99:.0f} µs | {p999:.0f} µs | {longest:,} µs | {bp.mib(g['peak'])} "
                    f"| {statistics.median(g['faults']):,.0f} |")
            print(f"{turns} turns done", file=sys.stderr, flush=True)

    lines += [
        "",
        f"`{PROGRAM}` at each length in turns, {FRAMES_PER_TURN} frames a turn. Median of "
        f"{a.runs} runs after one untimed run, alternating; the longest frame and the peak are "
        "the largest of any run. `heap` is the first build's `dz` with `DZ_REGIONS=0`.",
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


if __name__ == "__main__":
    main()
