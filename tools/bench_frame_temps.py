#!/usr/bin/env python3
"""Per-frame temporaries (T-0471): `tests/bench_programs/frame_temps`, a frame loop that
builds about 4 MiB of particles and two thousand labels in fresh lists every frame, against
the same program with the lists kept outside the loop and cleared (`reuse`), the idiom a
programmer should not need.

Each program is built three ways: regions on (as every build is), regions off (`DZ_REGIONS=0`,
everything on the heap), and, with `--base-dz`, regions on by an older `dz`, whose embedded
standard library is the "before" of a change to the regions' runtime. Each build runs in
both modes; the report gives the time per frame (the median run's wall time over the frames)
and the peak memory.

    python tools/bench_frame_temps.py                          # clang, then gcc
    python tools/bench_frame_temps.py --cc clang --runs 20 --frames 1000
    python tools/bench_frame_temps.py --base-dz ../before/dz.exe --markdown out.md
    python tools/bench_frame_temps.py --quick                  # do the modes agree?

Peak memory is the peak working set on Windows and the peak resident set elsewhere, as in
`tools/bench_regions.py`.
"""

import argparse
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.dont_write_bytecode = True
import bench_programs as bp  # noqa: E402
import bench_regions as br  # noqa: E402

PROGRAM = "frame_temps"
MODES = ("fresh", "reuse")


def build(dz, project, cc, regions, dest):
    """`dz build --release` of `project` by `cc`, with regions on or off; the binary is
    copied to `dest`."""
    shutil.rmtree(project / "build", ignore_errors=True)
    env = dict(os.environ)
    env["DZ_REGIONS"] = "1" if regions else "0"
    cmd = [str(dz), "build", "--release", "--cc", cc, str(project)]
    out = subprocess.run(cmd, capture_output=True, text=True, check=False, env=env)
    if out.returncode != 0:
        sys.exit(f"dz build failed with {cc}:\n{out.stdout}{out.stderr}")
    shutil.copy2(project / "build" / "c" / "bin" / bp.exe(PROGRAM), dest)
    return dest


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    p.add_argument("--cc", default=None, help="comma-separated C compilers (default: clang,gcc)")
    p.add_argument("--dz", default=None, help="the dz binary (default: target/release/dz)")
    p.add_argument("--base-dz", default=None, help="an older dz, measured as `before`")
    p.add_argument("--runs", type=int, default=10)
    p.add_argument("--frames", type=int, default=500)
    p.add_argument("--quick", action="store_true", help="20 frames and 2 runs")
    p.add_argument("--markdown", help="also write the report here")
    a = p.parse_args()

    compilers = a.cc.split(",") if a.cc else [c for c in ("clang", "gcc") if shutil.which(c)]
    dz = Path(a.dz) if a.dz else bp.ROOT / "target" / "release" / bp.exe("dz")
    if not dz.exists():
        sys.exit(f"{dz} does not exist: build it with `cargo build --release -p dz`")
    frames = 20 if a.quick else a.frames
    runs = 2 if a.quick else a.runs
    builds = [("heap", dz, False), ("regions", dz, True)]
    if a.base_dz:
        builds.insert(1, ("regions before", Path(a.base_dz), True))

    info = bp.machine()
    rows = []
    with tempfile.TemporaryDirectory(prefix="dz-frame-temps-") as tmp:
        work = Path(tmp)
        measure = bp.build_measure(compilers[0].replace("clang", "clang++").replace("gcc", "g++"), work)
        for cc in compilers:
            binaries = {}
            for name, which, regions in builds:
                project = br.copy_program(PROGRAM, bp.SUITE, work, name.replace(" ", "-"))
                binaries[name] = build(which, project, cc, regions,
                                       work / bp.exe(f"{PROGRAM}-{name.replace(' ', '-')}-{cc}"))
            cells = [(name, mode) for name, _, _ in builds for mode in MODES]
            for name, mode in cells:
                br.run([str(binaries[name]), str(frames), mode], measure)
            walls = {cell: [] for cell in cells}
            peaks = {cell: 0 for cell in cells}
            sums = {}
            for r in range(runs):
                order = cells[r % len(cells):] + cells[:r % len(cells)]
                for cell in order:
                    wall, peak, text = br.run([str(binaries[cell[0]]), str(frames), cell[1]], measure)
                    walls[cell].append(wall)
                    peaks[cell] = max(peaks[cell], peak or 0)
                    sums.setdefault(bp.checksum_of(text, f"{cell} with {cc}"), set()).add(cell)
            if len(sums) != 1:
                sys.exit(f"{PROGRAM} with {cc}: the builds disagree: {sums}")
            print(f"{cc} done", file=sys.stderr)
            for cell in cells:
                rows.append((cc, cell[0], cell[1], statistics.median(walls[cell]) / frames,
                             min(walls[cell]) / frames, peaks[cell]))

    lines = [
        "| Compiler | Build | Lists | Per frame (median) | Per frame (fastest) | Peak |",
        "|---|---|---|---:|---:|---:|",
    ]
    for cc, name, mode, med, fast, peak in rows:
        lines.append(f"| {cc} | {name} | {mode} | {med * 1000:.3f} ms | {fast * 1000:.3f} ms "
                     f"| {bp.mib(peak)} |")
    lines += [
        "",
        f"{frames} frames; the median and fastest of {runs} runs of each, alternating, whole "
        "process included. `fresh` builds both lists in the loop's body every frame; `reuse` "
        "keeps them outside the loop and clears them. `heap` is `DZ_REGIONS=0`. Peak memory "
        "is the largest of any run.",
        "",
        f"- CPU: {info['cpu']} ({info['cores']} threads)",
        f"- OS: {info['os']}",
    ]
    for cc in compilers:
        lines.append(f"- `{cc}`: {bp.first_line([cc, '--version'])}")
    lines.append(f"- Dazzle: commit {info['commit']}")
    text = "\n".join(lines) + "\n"
    print(text)
    if a.markdown:
        Path(a.markdown).write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()
