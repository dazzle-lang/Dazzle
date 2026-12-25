#!/usr/bin/env python3
"""Before and after: two `dz` compilers on the bench suite's Dazzle halves (T-0553).

The gate for a change to how a program's memory is placed or allocated: `std/memory`, the
pages natives in `dz_c`'s runtime, or placement in `dz_flow`. Each such change was measured
on the program that motivated it, and what it cost others turned up days later: T-0522's
search cost `json` 2% (T-0547), and its slots took a 2 MiB huge page for every array on Linux
(T-0551). This runs every program of `tests/bench_programs` with both compilers, alternately,
and reports for each what changed: run time, peak memory, page faults, and with
`--instructions`, the instructions callgrind counts, which a busy machine does not move.

    python tools/bench_ab.py                       # the last commit against the working tree
    python tools/bench_ab.py --base origin/master  # a revision, built once and kept
    python tools/bench_ab.py --base path/to/dz --head path/to/other/dz
    python tools/bench_ab.py --runs 15 json expr   # some programs, more runs
    python tools/bench_ab.py --instructions        # Linux, with valgrind: slower, exact

A revision is built in a worktree under `target/bench_ab/`, and its `dz` kept there by its
commit, so a second run against it builds nothing. The head is the working tree's `dz`,
built `--release` first. Both build each program with the same C compiler (`--cc`, clang by
default), flags and alignment as `bench_programs.py` does.

`ecs_frames` runs in each of its forms (`forms_args.txt`) as a row of its own: its world in a
region showed what its default form, lent to threads, did not (T-0522, T-0551).

A program whose generated C is the same from both compilers is not timed: the same C is the
same program, so nothing can have moved, and a change to placement usually reaches only the
few programs that meet its case. Same means byte for byte but for `#line` directives and the
line numbers of panic locations, which a change moving lines of `std` shifts. `--all` times
every program anyway. So the work is: try the change on the program that motivated it, then
run this, which times only what the change reached.

A row is marked when its median and its fastest run both moved by more than 2% the same way,
memory by half a MiB and 2%, or faults by a tenth and 500. It exits 1 when the two compilers' programs
print different checksums: then they compute different things. A full run of the suite, 7
runs a side, takes about 3 minutes on Linux, more on Windows; the first program prints how
long the rest will take.
"""

import argparse
import os
import re
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bench_programs as bp  # noqa: E402

ROOT = bp.ROOT
WORK = ROOT / "target" / "bench_ab"


def run(cmd, **kw):
    out = subprocess.run(cmd, capture_output=True, text=True, check=False, **kw)
    if out.returncode != 0:
        sys.exit(f"{' '.join(map(str, cmd))} failed:\n{out.stdout}{out.stderr}")
    return out.stdout.strip()


def cargo_build(src, target_dir=None):
    env = {**os.environ}
    if target_dir:
        env["CARGO_TARGET_DIR"] = str(target_dir)
    print(f"building dz --release in {src}...", file=sys.stderr, flush=True)
    run(["cargo", "build", "--release", "-q", "-p", "dz"], cwd=src, env=env)
    return Path(target_dir or src / "target") / "release" / bp.exe("dz")


def compiler(spec):
    """A `dz` from a path, or from a revision, built once in a worktree and kept by commit."""
    if Path(spec).is_file():
        return Path(spec).resolve(), spec
    sha = run(["git", "rev-parse", "--verify", f"{spec}^{{commit}}"], cwd=ROOT)
    kept = WORK / bp.exe(f"dz-{sha[:12]}")
    name = f"{spec} ({sha[:9]})"
    if kept.is_file():
        return kept, name
    src = WORK / "src"
    if src.exists():
        run(["git", "worktree", "remove", "--force", str(src)], cwd=ROOT)
    run(["git", "worktree", "add", "--detach", str(src), sha], cwd=ROOT)
    try:
        built = cargo_build(src, WORK / "target")
        shutil.copy2(built, kept)
    finally:
        run(["git", "worktree", "remove", "--force", str(src)], cwd=ROOT)
    return kept, name


# What a change that moves no code still changes in the C: where each line came from.
WHERE = re.compile(rb"^(#line |static const dz_SourceLocation )")


def generated_c(project):
    """The program's C as one text, without what only says where its lines came from."""
    out = []
    for f in sorted((project / "build" / "c").glob("*.[ch]")):
        out.append(f.name.encode())
        out.extend(l for l in f.read_bytes().splitlines() if not WHERE.match(l))
    return b"\n".join(out)


def build(dz, program, tag, cxx):
    # At `<tag>/<program>`, so the program's own flags (`cxx_flags.txt`) are found by its name.
    project = WORK / tag / program
    shutil.rmtree(project, ignore_errors=True)
    shutil.copytree(bp.SUITE / program, project,
                    ignore=shutil.ignore_patterns("build", "main.cpp", "*.hpp", "rust"))
    bp.dz_build(dz, project, cxx, "release")
    return project / "build" / "c" / "bin" / bp.exe(bp.module_name(project))


def measured(cmd, measure):
    """(wall seconds, peak KiB, minor page faults, stdout) of one run."""
    if os.name == "nt":
        import bench_frame_systems

        wall, peak, faults, out = bench_frame_systems.run(cmd)
        return wall, peak, faults, out
    done = subprocess.run([str(measure), *cmd], capture_output=True, text=True, check=False)
    m = re.search(r"^measure: (\S+) (\d+) (\d+)$", done.stderr, re.M)
    if done.returncode != 0 or not m:
        sys.exit(f"{' '.join(cmd)} failed:\n{done.stderr}")
    return float(m.group(1)), int(m.group(2)), int(m.group(3)), done.stdout


def instructions(cmd):
    """What callgrind counts for one run: the same on a busy machine as on a quiet one."""
    out = WORK / "callgrind.out"
    done = subprocess.run(["valgrind", "--tool=callgrind", f"--callgrind-out-file={out}", *cmd],
                          capture_output=True, text=True, check=False)
    m = re.search(r"Collected : (\d+)", done.stderr)
    if done.returncode != 0 or not m:
        sys.exit(f"callgrind failed on {' '.join(cmd)}:\n{done.stderr[-2000:]}")
    return int(m.group(1))


# The inputs a program's other forms (`forms_args.txt`) follow: its defaults, spelled out,
# since a form's arguments come after them. `ecs_frames`' world in a region showed T-0522's
# and T-0551's costs where its default form, lent to threads, showed nothing.
# `double_buffer`'s queue in `main`'s region, which lives the whole run, is where a list
# emptied by `take` in its own home could grow where the heap stayed flat (T-0566).
FORM_INPUT = {"ecs_frames": ["60000", "200"], "double_buffer": ["100"]}


def forms(program):
    """(name, arguments) for each way the suite runs `program`: its default, and its forms."""
    out = [(program, [])]
    path = bp.SUITE / program / "forms_args.txt"
    if path.is_file() and program in FORM_INPUT:
        for line in path.read_text(encoding="utf-8").splitlines():
            if line.strip():
                out.append((f"{program} {line.strip()}", [*FORM_INPUT[program], *line.split()]))
    return out


def moved(base, head, by):
    return head > base * (1 + by) and "worse" or head < base * (1 - by) and "better" or None


def compare(program, a, b, runs, measure, count):
    side = {"base": a, "head": b}
    walls, peaks, faults, sums = {"base": [], "head": []}, {"base": [], "head": []}, \
        {"base": [], "head": []}, set()
    for r in range(runs):
        for tag in ("base", "head") if r % 2 == 0 else ("head", "base"):
            wall, peak, fault, out = measured(side[tag], measure)
            walls[tag].append(wall)
            peaks[tag].append(peak or 0)
            faults[tag].append(fault or 0)
            sums.add(bp.checksum_of(out, f"{program} ({tag})"))
    row = {"program": program, "agree": len(sums) == 1}
    for tag in ("base", "head"):
        row[tag] = {
            "ms": statistics.median(walls[tag]) * 1000,
            "min_ms": min(walls[tag]) * 1000,
            "mib": statistics.median(peaks[tag]) / 1024,
            "faults": int(statistics.median(faults[tag])),
            "instr": instructions(side[tag]) if count else None,
        }
    return row


def marks(row):
    base, head, out = row["base"], row["head"], []
    t, t_min = moved(base["ms"], head["ms"], 0.02), moved(base["min_ms"], head["min_ms"], 0.02)
    if t and t == t_min:
        out.append(f"time {t}")
    # Half a MiB, or 2% of a big program: `expr` (86 MiB) and `parse_then_build` (172) land
    # 0.8 MiB apart from run to run whatever changed, eighteen times in T-0554's review.
    if abs(head["mib"] - base["mib"]) >= max(0.5, base["mib"] * 0.02):
        out.append(f"memory {'worse' if head['mib'] > base['mib'] else 'better'}")
    if abs(head["faults"] - base["faults"]) > max(500, base["faults"] / 10):
        out.append(f"faults {'worse' if head['faults'] > base['faults'] else 'better'}")
    if base["instr"] and abs(head["instr"] - base["instr"]) > base["instr"] * 0.005:
        out.append(f"instructions {'worse' if head['instr'] > base['instr'] else 'better'}")
    if not row["agree"]:
        out.append("CHECKSUMS DIFFER")
    return ", ".join(out)


def table(rows, count):
    head = ["program", "ms before", "ms after", "", "MiB before", "MiB after", "faults before",
            "faults after"]
    if count:
        head += ["Minstr before", "Minstr after", ""]
    lines = ["| " + " | ".join(head + ["changed"]) + " |",
             "|" + "---|" * (len(head) + 1)]
    for r in rows:
        b, h = r["base"], r["head"]
        cells = [r["program"], f"{b['ms']:.1f}", f"{h['ms']:.1f}", f"{h['ms'] / b['ms']:.3f}x",
                 f"{b['mib']:.1f}", f"{h['mib']:.1f}", str(b["faults"]), str(h["faults"])]
        if count:
            cells += [f"{b['instr'] / 1e6:.1f}", f"{h['instr'] / 1e6:.1f}",
                      f"{h['instr'] / b['instr']:.4f}x"]
        lines.append("| " + " | ".join(cells + [marks(r)]) + " |")
    return "\n".join(lines)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--base", default="HEAD", help="a revision or a dz binary (default: HEAD)")
    ap.add_argument("--head", help="a dz binary (default: the working tree's, built --release)")
    ap.add_argument("--runs", type=int, default=7, help="runs of each side (default: 7)")
    ap.add_argument("--cc", default="clang", choices=["clang", "gcc", "cl"],
                    help="the C compiler both build with (default: clang; `cl` on Windows)")
    ap.add_argument("--instructions", action="store_true",
                    help="count instructions with callgrind too (Linux, valgrind)")
    ap.add_argument("--all", action="store_true",
                    help="time programs whose C is the same from both compilers too")
    ap.add_argument("programs", nargs="*", help="programs of tests/bench_programs (default: all)")
    args = ap.parse_args()
    if args.instructions and not shutil.which("valgrind"):
        sys.exit("--instructions needs valgrind on the path")

    WORK.mkdir(parents=True, exist_ok=True)
    base, base_name = compiler(args.base)
    head, head_name = (Path(args.head).resolve(), args.head) if args.head else \
        (cargo_build(ROOT), "the working tree")
    cxx = {"clang": "clang++", "gcc": "g++", "cl": "cl"}[args.cc]
    measure = bp.build_measure(cxx, WORK)
    # The suite's programs: those with a C++ half print the checksum both sides are held to.
    programs = args.programs or sorted(
        d.name for d in bp.SUITE.iterdir() if (d / "main.cpp").is_file())
    print(f"before: {base_name}\nafter:  {head_name}\n{len(programs)} programs, {args.runs} "
          f"runs a side, {args.cc}; load {bp.load()}", file=sys.stderr, flush=True)

    rows, same, started = [], [], time.monotonic()
    for i, program in enumerate(programs):
        a = build(base, program, "base", cxx)
        b = build(head, program, "head", cxx)
        if not args.all and generated_c(WORK / "base" / program) == generated_c(
                WORK / "head" / program):
            same.append(program)
            print(f"{program}: same C, not timed", file=sys.stderr, flush=True)
            continue
        for name, extra in forms(program):
            rows.append(compare(name, [str(a), *extra], [str(b), *extra], args.runs, measure,
                                args.instructions))
            print(f"{name}: {marks(rows[-1]) or 'no change'}", file=sys.stderr, flush=True)
        if len(rows) == len(forms(program)) and i + 1 < len(programs):
            took = time.monotonic() - started
            print(f"  ({took:.0f} s; at most about {took * (len(programs) - i - 1) / 60:.0f} min "
                  "for the rest, more for the slower programs, less for each whose C is the "
                  "same)", file=sys.stderr, flush=True)

    print(f"\nBefore: {base_name}. After: {head_name}. {args.cc}, --release, median of "
          f"{args.runs} runs a side, alternating; load {bp.load()} at the end.\n")
    if rows:
        print(table(rows, args.instructions))
    if same:
        print(f"\nThe same C from both compilers, so not timed: {', '.join(same)}.")
    if not all(r["agree"] for r in rows):
        sys.exit("\nthe two compilers' programs printed different checksums")


if __name__ == "__main__":
    main()
