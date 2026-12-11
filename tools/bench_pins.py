#!/usr/bin/env python3
"""Every bench program's peak memory and page faults, held to what was pinned (T-0565).

A change to where memory goes has often made one program better and another worse, found
days later: T-0522's search cost `json` 2% (T-0547), its slots took 2 MiB for every array on
Linux (T-0551), and T-0550 was measured only when a session happened to run the gate.
`tools/bench_ab.py` shows such a cost to whoever runs it, on the system they run it on. This
runs in CI on each system, every push, and fails when any program's peak or faults move.

Time is not held: from run to run it moves by a few percent on a quiet machine and more on
a CI runner. Peak memory and page faults hardly move (`json`: 38,406 to 38,409 faults, 149.1
MiB, over dozens of runs on 2026-12-11), and most of what went wrong showed in them.

    python tools/bench_pins.py --cc clang              # check against the pins
    python tools/bench_pins.py --cc clang --bless      # write the pins from this run
    python tools/bench_pins.py --cc gcc json expr      # some programs only

Each program of `tests/bench_programs` with a C++ half, and `ecs_frames` in each of its forms
(`forms_args.txt`), is built `--release` by the `dz` given and the C compiler named, and run
`--runs` times. The median peak and faults are compared with
`tests/bench_programs/pins/<system>-<cc>.txt`. A row fails when either moved past its
tolerance, either way: a better number fails too, so the pins stay true and a later change
cannot fall back to the old number unseen. The pins are what this system and compiler give,
so they are written only by a run on that system: on a failure the whole new file is
printed, to be copied from the CI log after reading why each row moved.
"""

import argparse
import os
import shutil
import statistics
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.dont_write_bytecode = True
import bench_ab  # noqa: E402
import bench_frame_systems  # noqa: E402
import bench_programs as bp  # noqa: E402

PINS = bp.SUITE / "pins"
WORK = bp.ROOT / "target" / "bench_pins"

# How far a number may move before the row fails. Memory: `ecs_frames`' default form reads
# 13.8 or 14.3 MiB from one run to the next with the same `dz`, and `expr` and
# `parse_then_build` land 0.8 MiB apart on Linux (T-0554); T-0551's cost was 2 MiB, T-0550's
# 1.3. Faults: a few in a thousand between runs, where T-0550 moved 19%.
MEMORY_KIB = 1024
MEMORY_SHARE = 0.015
FAULTS = 300
FAULTS_SHARE = 0.05


def system():
    if os.name == "nt":
        return "windows"
    return "macos" if sys.platform == "darwin" else "linux"


def build(dz, program, cc):
    """`dz build --release` of `program`, copied to `WORK` so the suite's folder stays clean."""
    project = WORK / program
    shutil.rmtree(project, ignore_errors=True)
    shutil.copytree(bp.SUITE / program, project,
                    ignore=shutil.ignore_patterns("build", "main.cpp", "*.hpp", "rust"))
    env = {**os.environ}
    # `bench_ab`'s flags: the program's own (`cxx_flags.txt`), which are clang's and GCC's, and
    # the alignment its timings are taken with, so the pins hold the binaries it compares.
    if cc != "cl":
        cxx = {"clang": "clang++", "gcc": "g++"}.get(cc, cc)
        compile_align, link_align = bp.align_flags(cxx, "release")
        flags = [*bp.program_flags(program), *compile_align]
        if flags:
            env["DZ_CFLAGS"] = " ".join([env.get("DZ_CFLAGS", ""), *flags]).strip()
        if link_align:
            env["DZ_LDFLAGS"] = " ".join([env.get("DZ_LDFLAGS", ""), *link_align]).strip()
    done = subprocess.run([str(dz), "build", "--release", "--cc", cc, str(project)],
                          capture_output=True, text=True, check=False, env=env)
    if done.returncode != 0:
        sys.exit(f"dz build --release failed for {program} with {cc}:\n{done.stdout}{done.stderr}")
    return project / "build" / "c" / "bin" / bp.exe(bp.module_name(project))


def measure(cmd, runs):
    """The peak KiB and the page faults of each of `runs` runs."""
    peaks, faults = [], []
    for _ in range(runs):
        _, peak, fault, out = bench_frame_systems.run(cmd)
        bp.checksum_of(out, cmd[0])
        peaks.append(peak)
        faults.append(fault)
    return peaks, faults


def tolerance(value, least, share):
    return max(least, value * share)


def pinned(values, least, share):
    """What a run pins: its median, or, when its runs spread past the tolerance, the range
    they covered. `ecs_frames fresh buffered` faults 63 or 87 thousand times on Windows, about
    one run in three the first, for the same binary and input (T-0564): a single number would
    fail a CI run in four."""
    median = int(statistics.median(values))
    if max(values) - min(values) > tolerance(median, least, share):
        return min(values), max(values)
    return median, median


def shown(pin):
    lo, hi = pin
    return str(lo) if lo == hi else f"{lo}..{hi}"


def parsed(text):
    lo, _, hi = text.partition("..")
    return int(lo), int(hi or lo)


def read_pins(path):
    pins = {}
    if not path.is_file():
        return pins
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.strip() and not line.startswith("#"):
            name, peak, faults = line.rsplit(None, 2)
            pins[name] = (parsed(peak), parsed(faults))
    return pins


def pin_file(pins, cc):
    lines = [f"# Peak memory (KiB) and page faults of each bench program on {system()} with {cc},",
             "# the median of a run of tools/bench_pins.py --bless, or lo..hi where its runs",
             "# spread past the tolerance (T-0565). Rewritten by a run on this system only; a",
             "# change to a row is explained in its commit.",
             "# program  peak_kib  faults"]
    lines += [f"{name}  {shown(peak)}  {shown(faults)}" for name, (peak, faults) in pins.items()]
    return "\n".join(lines) + "\n"


def moved(now, pin, least, share):
    """'worse' or 'better' when `now` is past the pinned range by more than the tolerance."""
    lo, hi = pin
    if now > hi + tolerance(hi, least, share):
        return "worse"
    if now < lo - tolerance(lo, least, share):
        return "better"
    return None


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--dz", default=str(bp.ROOT / "target" / "debug" / bp.exe("dz")),
                    help="the dz that builds the programs (default: target/debug/dz)")
    ap.add_argument("--cc", default=os.environ.get("DZ_CC") or "clang",
                    help="the C compiler: clang, gcc or cl (default: $DZ_CC, or clang)")
    ap.add_argument("--runs", type=int, default=3, help="runs of each program (default: 3)")
    ap.add_argument("--bless", action="store_true", help="write the pins from this run")
    ap.add_argument("programs", nargs="*", help="programs of tests/bench_programs (default: all)")
    args = ap.parse_args()

    path = PINS / f"{system()}-{args.cc}.txt"
    pins = read_pins(path)
    # A system with no pins yet: a CI run measures it over enough runs to see a row with two
    # modes, prints the file and passes, and the file is committed from the log.
    first = not path.is_file() and not args.bless
    if first:
        args.runs = max(args.runs, 9)
    programs = args.programs or sorted(
        d.name for d in bp.SUITE.iterdir() if (d / "main.cpp").is_file())
    WORK.mkdir(parents=True, exist_ok=True)

    rows = []
    for program in programs:
        binary = build(args.dz, program, args.cc)
        for name, extra in bench_ab.forms(program):
            peaks, faults = measure([str(binary), *extra], args.runs)
            rows.append((name, peaks, faults))
            print(f"{name}: {peaks} KiB, {faults} faults", file=sys.stderr, flush=True)
    measured = {name: (pinned(peaks, MEMORY_KIB, MEMORY_SHARE), pinned(faults, FAULTS, FAULTS_SHARE))
                for name, peaks, faults in rows}
    rel = path.relative_to(bp.ROOT).as_posix()

    if first:
        print(f"::warning::no pins for {system()} with {args.cc}: commit this as {rel}")
        print(f"\n{rel}, from this run:\n")
        print(pin_file(dict(sorted(measured.items())), args.cc))
        return

    if args.bless:
        # A run of some programs keeps the others' pins.
        new = {**pins, **measured} if args.programs else measured
        PINS.mkdir(parents=True, exist_ok=True)
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.write(pin_file(dict(sorted(new.items())), args.cc))
        print(f"wrote {rel}")
        return

    print(f"\n{system()}, {args.cc}, the median of {args.runs} runs against {rel}\n")
    print("| program | pinned KiB | KiB | pinned faults | faults | |")
    print("|---|---:|---:|---:|---:|---|")
    failed = []
    for name, peaks, faults in rows:
        peak, fault = int(statistics.median(peaks)), int(statistics.median(faults))
        if name not in pins:
            failed.append(name)
            print(f"| {name} | - | {peak} | - | {fault} | NOT PINNED |")
            continue
        pin_peak, pin_faults = pins[name]
        out = []
        m = moved(peak, pin_peak, MEMORY_KIB, MEMORY_SHARE)
        if m:
            out.append(f"memory {m}")
        f = moved(fault, pin_faults, FAULTS, FAULTS_SHARE)
        if f:
            out.append(f"faults {f}")
        if out:
            failed.append(name)
        print(f"| {name} | {shown(pin_peak)} | {peak} | {shown(pin_faults)} | {fault} | "
              f"{', '.join(out).upper()} |")
    gone = sorted(set(pins) - set(measured)) if not args.programs else []
    for name in gone:
        print(f"| {name} | {shown(pins[name][0])} | - | {shown(pins[name][1])} | - | "
              "NO LONGER RUN |")

    if failed or gone:
        # The rows that held keep their pins, ranges included, which a few runs may not cover,
        # and so do the programs a partial run left out.
        suggested = {n: p for n, p in pins.items() if n not in gone}
        suggested.update({n: measured[n] for n in failed})
        print(f"\n{len(failed) + len(gone)} row(s) moved from the pins. If each is explained, "
              f"the commit that moved them replaces {rel} with this, the moved rows as this "
              "run measured them:\n")
        print(pin_file(dict(sorted(suggested.items())), args.cc))
        sys.exit(1)
    print("\nevery row within its pin")


if __name__ == "__main__":
    main()
