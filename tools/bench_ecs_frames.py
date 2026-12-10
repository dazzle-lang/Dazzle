#!/usr/bin/env python3
"""Whether a frame loop pays for how it is written (T-0536): `tests/bench_programs/ecs_frames`
in each of its four forms, held against each other rather than against C++ or Rust.

The program's world lives the whole run and is either lent to its systems' `parallel` block
(`lent`, in a shared region, D-0161), used by them in turn (`alone`, in a function's region
that never ends), or lent to systems that never grow it, which ask a command buffer instead,
applied after each system where the world is made (`buffered`, in a region, T-0549); each frame it builds a 60,000-entry snapshot fresh (`fresh`) or refills the
lists last frame left in the world (`kept`), as a program tuned by hand would, and as Goose
makes every program. When placement and the runtime are right, `fresh` costs what `kept` does,
in time and in page faults, whether the world is lent or not. The C++ and Rust halves cannot
say so: written the obvious way, they pay what Dazzle's heap does, and a ratio against them
looked fine while Dazzle ran 1.6 times Goose's time (T-0525).

Each form is built with regions on (`regions`) and off (`heap`, `DZ_REGIONS=0`, every value
on the heap, which is what 0.4 did with a lent world), and with `--base-dz` by an older `dz`
(`before`), every build by the same C compiler. Each runs `--runs` times, alternating, after
one untimed run. The report gives each cell's median time per frame, its page faults per frame
and its peak memory, and then, for each build and world, what `fresh` costs over `kept`: the
time ratio, and the page faults a frame it adds. A line past 1.10 or past 100 faults a frame
is marked.

    python tools/bench_ecs_frames.py                         # clang if there is one, else gcc
    python tools/bench_ecs_frames.py --cc gcc --runs 20
    python tools/bench_ecs_frames.py --base-dz ../before/dz.exe --markdown out.md
    python tools/bench_ecs_frames.py --quick                 # do the forms agree?

Page faults are `PageFaultCount` on Windows (soft and hard) and the minor faults elsewhere, as
in `tools/bench_memory.py`. On Windows a fresh `malloc` of a big block is fresh pages, so the
heap's `fresh` faults every frame; glibc keeps a freed big block for the next, so on Linux the
heap's cost shows less. Every run must print the same checksum.
"""

import argparse
import shutil
import statistics
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.dont_write_bytecode = True
import bench_memory as bm  # noqa: E402
import bench_programs as bp  # noqa: E402
import bench_regions as br  # noqa: E402

PROGRAM = "ecs_frames"
FORMS = ("fresh", "kept")
WORLDS = ("lent", "alone", "buffered")

# Past these, `fresh` is paying for being written so.
SLOWER = 1.10
FAULTS_A_FRAME = 100


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    p.add_argument("--cc", default=None, help="the C compiler (default: clang, else gcc)")
    p.add_argument("--dz", default=None, help="the dz binary (default: target/release/dz)")
    p.add_argument("--base-dz", default=None, help="an older dz, measured as `before`")
    p.add_argument("--runs", type=int, default=10)
    p.add_argument("--units", type=int, default=60000)
    p.add_argument("--frames", type=int, default=200)
    p.add_argument("--quick", action="store_true", help="2,000 units, 20 frames, 2 runs")
    p.add_argument("--markdown", help="also write the report here")
    a = p.parse_args()

    cc = a.cc or next((c for c in ("clang", "gcc") if shutil.which(c)), None)
    if cc is None:
        sys.exit("no C compiler: pass --cc")
    dz = Path(a.dz) if a.dz else bp.ROOT / "target" / "release" / bp.exe("dz")
    if not dz.exists():
        sys.exit(f"{dz} does not exist: build it with `cargo build --release -p dz`")
    units, frames, runs = (2000, 20, 2) if a.quick else (a.units, a.frames, a.runs)
    builds = [("heap", dz, False), ("regions", dz, True)]
    if a.base_dz:
        builds.insert(1, ("before", Path(a.base_dz), True))

    info = bp.machine()
    cells = [(b, f, w) for b, _, _ in builds for w in WORLDS for f in FORMS]
    walls = {c: [] for c in cells}
    faults = {c: [] for c in cells}
    peaks = {c: 0 for c in cells}
    with tempfile.TemporaryDirectory(prefix="dz-ecs-frames-") as tmp:
        work = Path(tmp)
        measure = bm.measure_helper(work)
        binaries = {}
        for name, which, regions in builds:
            project = br.copy_program(PROGRAM, bp.SUITE, work, name)
            binaries[name] = bm.build(which, project, cc, regions)

        def run(cell):
            build, form, world = cell
            return bm.run([str(binaries[build]), str(units), str(frames), form, world], measure)

        for cell in cells:
            run(cell)
        sums = {}
        for r in range(runs):
            for cell in cells[r % len(cells):] + cells[:r % len(cells)]:
                wall, peak, fault, text = run(cell)
                walls[cell].append(wall)
                faults[cell].append(fault)
                peaks[cell] = max(peaks[cell], peak or 0)
                sums.setdefault(bp.checksum_of(text, f"{cell}"), set()).add(cell)
        if len(sums) != 1:
            sys.exit(f"{PROGRAM}: the forms disagree: {sums}")

    def time(c):
        return statistics.median(walls[c])

    def fault(c):
        return statistics.median(faults[c])

    lines = [
        "| Build | World | Snapshot | Per frame | Page faults a frame | Peak |",
        "|---|---|---|---:|---:|---:|",
    ]
    for c in cells:
        lines.append(f"| {c[0]} | {c[2]} | {c[1]} | {time(c) / frames * 1000:.3f} ms "
                     f"| {fault(c) / frames:,.0f} | {bp.mib(peaks[c])} |")
    lines += [
        "",
        "What `fresh` costs over `kept`, the same program refilling its lists:",
        "",
        "| Build | World | Time | Page faults a frame more | |",
        "|---|---|---:|---:|---|",
    ]
    for name, _, _ in builds:
        for world in WORLDS:
            fresh, kept = (name, "fresh", world), (name, "kept", world)
            ratio = time(fresh) / time(kept)
            more = (fault(fresh) - fault(kept)) / frames
            mark = "**pays for it**" if ratio > SLOWER or more > FAULTS_A_FRAME else "even"
            lines.append(f"| {name} | {world} | {ratio:.2f}x | {more:,.0f} | {mark} |")
    lines += [
        "",
        f"{units:,} units, {frames} frames; the median of {runs} runs of each cell, alternating, "
        f"whole process included, built by `{cc}`. `lent`: the world lent to its systems' "
        "`parallel` block; `alone`: the same systems in turn, nothing lent; `buffered`: systems "
        "that never grow the world, asking a command buffer applied after each, so the lent "
        "world stays in a region (T-0549). `fresh`: the "
        "snapshot built each frame and stored, replacing the last; `kept`: refilled in place. "
        "`heap` is `DZ_REGIONS=0`. Per frame is the whole run over the frames, so it includes "
        "building the world; page faults are the whole run's, over the frames. Peak memory is "
        "the largest of any run.",
        "",
        f"- CPU: {info['cpu']} ({info['cores']} threads)",
        f"- OS: {info['os']}",
        f"- `{cc}`: {bp.first_line([cc, '--version'])}",
        f"- Dazzle: commit {info['commit']}",
    ]
    text = "\n".join(lines) + "\n"
    print(text)
    if a.markdown:
        Path(a.markdown).write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()
