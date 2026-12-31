#!/usr/bin/env python3
"""Whole-program benchmarks: each program in tests/bench_programs, Dazzle against C++.

Each program is written twice, idiomatically: `src/main.dz` and `main.cpp`. For every C++
compiler asked for, this builds the C++ half with it and the Dazzle half with the C compiler
of its family (clang for clang++, gcc for g++), at the same optimisation level, runs them
alternately, and reports run time, peak memory and build time. Both
halves print a `checksum` line, and the run fails if any two disagree: two programs
computing different things measure nothing.

Each program has a Rust half too, a `rust/` crate with one version per binary it declares
(`ecs` has three, T-0172), built with cargo, timed the same way, build time included, and
held to the same checksum. It needs `cargo` on the path; `--quick` leaves it out where there is none.

Build time is measured for all three languages, in debug and in the mode asked for, two ways: from clean, and after
a one-line change to the program (EDIT), as someone working on it waits for. The programs
are copied to target/bench_programs/ to be built, so the edit never reaches the suite.

The Dazzle half is `dz build`'s default, values placed in scope regions (spec §14.6,
T-0152); `DZ_REGIONS=0` in the environment builds it with every value on the heap instead.
`tools/bench_regions.py` measures those two against each other.

    python tools/bench_programs.py                       # every program, clang++ and g++
    python tools/bench_programs.py --cxx g++ --runs 20 astar
    python tools/bench_programs.py --quick               # small inputs: does it all agree?
    python tools/bench_programs.py --markdown out.md --json out.json
    python tools/bench_programs.py --record --markdown tests/bench_programs/RESULTS.md

Every full run is compared with the last one recorded on the same CPU and compiler, ratio
against ratio (`tools/bench_history.py`, T-0075); `--record` adds it to
`tests/bench_programs/history.jsonl`, and `--check` exits 1 when a ratio got worse past the
threshold.

A full run of the whole suite that is recorded also writes itself, every measurement and
its version, date, commit and summary, to `tests/bench_programs/latest.json`. The website's
build reads that file from this repository's `master` (its `scripts/sync.mjs`), and its
benchmarks page shows it as the language as it is being built, the newest point of its
versions chart, so the page follows the last run recorded with nothing copied by hand. At a
release, `--version 0.5` names the run made at the tag; that one is copied into the site's
`src/data/benchmarks/` as the release's own, where it stays.

`--runs-only` measures run time and peak memory alone: each half is built once and no build
is timed, so the whole suite with one compiler takes minutes rather than most of an hour.
Recorded, it goes to `tests/bench_programs/runs-<system>.json`, one file per operating
system, and leaves `latest.json` and the history alone; the website shows the Windows one
beside the Linux run. On Windows, peak memory is the peak working set; the run that is
recorded there is clang's (`--cxx clang++`), which links with `lld`:

    python tools/bench_programs.py --runs-only --cxx clang++ --record

The numbers are only as good as the machine is quiet. The load average is printed before
anything runs, and a run on a busy machine says so in its report.
"""

import argparse
import json
import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import bench_history
import build_memory

ROOT = Path(__file__).resolve().parent.parent
SUITE = ROOT / "tests" / "bench_programs"
# The last whole run recorded, which the website reads (see the docstring).
LATEST = SUITE / "latest.json"


def runs_only_file():
    """Where `--runs-only --record` writes: one file per operating system (`linux`, `windows`,
    `macos`), as `bench_memory.py --record` names its own, beside `latest.json`, which it
    leaves alone."""
    system = {"Windows": "windows", "Darwin": "macos"}.get(platform.system(), "linux")
    return SUITE / f"runs-{system}.json"
# Where each program is copied to be built, since a rebuild is timed after editing it.
BUILDS = ROOT / "target" / "bench_programs"

# The one-line change a rebuild is timed after: a function appended to the program's
# source, whose number changes before each rebuild. Only the program's own generated C++
# changes, as when someone edits a line of their program; the standard library does not.
EDIT = {
    "dazzle": "fn bench_edit() -> i64 {{ return {} }}",
    "cpp": "int bench_edit() {{ return {}; }}",
    "rust": "fn bench_edit() -> i64 {{ {} }}",
}


# The flags `dz build` gives the generated C++ (crates/dz/src/build.rs), per mode. The C++
# half gets the same optimisation, the same standard and the same -fno-exceptions
# -fno-rtti. It does not get -fno-finite-loops or -fno-strict-aliasing, nor the wrapping
# arithmetic the generated code does itself: what C++ leaves undefined and Dazzle defines
# (spec §5.1, §16.5) is a cost that belongs to Dazzle's side of the comparison.
MODES = {
    "release": ["-O2", "-flto=auto"],
    "shipping": ["-O3", "-DNDEBUG", "-flto=auto"],
}
# Debug is built, and its build timed, but never run: timing -O0 measures nothing.
FLAGS = {**MODES, "debug": ["-O0", "-g"]}
CXX_FLAGS = ["-std=c++17", "-fno-exceptions", "-fno-rtti", "-Wall", "-Wextra"]

# Every function and loop starts on a 64-byte boundary in each half's optimised build, all
# three languages alike (T-0346). Where a hot loop lands against the processor's 64-byte
# fetch blocks can move a program's time with no change to its code: shifting the battle's
# code by 16 bytes made its Dazzle half 8.6% slower with clang. Aligned, it no longer moves.
# The other eight programs, in every language, moved by under 2.5% either way, and aligning
# changed their times by under 1.5%. `--natural-layout` builds without it.
#
# For each compiler family: flags for the compile, and for the link alone. clang's
# function alignment is in the IR and outlives link-time optimisation; its loop alignment is
# a code generation option, and LTO generates code at the link, so it goes to the linker's
# LTO plugin (ld64 takes it through `-mllvm`). GCC records both per function.
ALIGN_FLAGS = {
    "clang": (["-falign-functions=64"],
              ["-Wl,-mllvm,-align-loops=64" if sys.platform == "darwin"
               else "-Wl,-plugin-opt,-align-loops=64"]),
    "gcc": (["-falign-functions=64", "-falign-loops=64"], []),
}
# Rust's, through LLVM's own options: rustc runs the link-time optimisation itself.
RUST_ALIGN = ["-C", "llvm-args=-align-all-functions=6", "-C", "llvm-args=-align-loops=64"]
ALIGNED = True


def align_flags(compiler, mode):
    """The alignment flags for `compiler`'s family in `mode`: (compile, link). None in debug,
    whose builds are timed but never run, nor for MSVC, nor on Windows, where clang links
    with `lld-link`, which has no plugin."""
    name = Path(compiler).name
    if not ALIGNED or mode == "debug" or os.name == "nt":
        return [], []
    if "clang" in name:
        return ALIGN_FLAGS["clang"]
    if "g++" in name or "gcc" in name:
        return ALIGN_FLAGS["gcc"]
    return [], []


def windows_lld(compiler, mode):
    """`-fuse-ld=lld` for clang++ in an optimised build on Windows, where its default linker,
    MSVC's `link.exe`, cannot read link-time optimised objects ("LTO requires -fuse-ld=lld").
    `dz build` passes it to clang itself."""
    if os.name == "nt" and mode != "debug" and "clang" in Path(compiler).name:
        return ["-fuse-ld=lld"]
    return []


def exe(name):
    return name + ".exe" if os.name == "nt" else name


def program_flags(program):
    """The flags one program gives both of its halves, from its `cxx_flags.txt`: `raytrace`'s
    `-ffp-contract=off`, so that neither compiler fuses `a * b + c` into one rounding in one
    half and not the other (T-0174). The Dazzle half gets them through `DZ_CFLAGS`, which
    `crates/dz/tests/run.rs` reads from the same file."""
    path = SUITE / program / "cxx_flags.txt"
    flags = path.read_text(encoding="utf-8").split() if path.exists() else []
    # `-pthread` is for the halves that start threads where threads need it; Windows has its
    # own, and clang there warns it unused.
    return [f for f in flags if not (os.name == "nt" and f == "-pthread")]


def module_name(project):
    """The name `dz build` gives the binary: the module's, from `dazzle.toml`. `ecs`'s game
    is `battle`, beside the library it uses, `libs/ecs`."""
    text = (project / "dazzle.toml").read_text(encoding="utf-8")
    m = re.search(r'^name\s*=\s*"([^"]+)"', text, re.M)
    return m.group(1) if m else project.name


def first_line(cmd):
    try:
        out = subprocess.run(cmd, capture_output=True, text=True, check=False)
    except OSError:
        return None
    text = (out.stdout or out.stderr).strip()
    return text.splitlines()[0] if text else None


def cpu_model():
    if sys.platform.startswith("linux"):
        try:
            for line in Path("/proc/cpuinfo").read_text().splitlines():
                if line.startswith("model name"):
                    return line.split(":", 1)[1].strip()
        except OSError:
            pass
    if sys.platform == "darwin":
        name = first_line(["sysctl", "-n", "machdep.cpu.brand_string"])
        if name:
            return name
    return platform.processor() or "unknown"


def machine():
    commit = first_line(["git", "-C", str(ROOT), "rev-parse", "--short", "HEAD"])
    # Only what can change the numbers: the compiler, the standard library and the programs.
    # Untracked files count, since a new program or crate is one.
    dirty = subprocess.run(
        ["git", "-C", str(ROOT), "status", "--porcelain", "--", "crates", "tests/bench_programs",
         "Cargo.toml", "Cargo.lock"],
        capture_output=True,
        text=True,
        check=False,
    ).stdout.strip()
    return {
        "cpu": cpu_model(),
        "cores": os.cpu_count(),
        "os": platform.platform(),
        "commit": (commit or "unknown") + (" plus uncommitted changes to the compiler or the programs" if dirty else ""),
        "load_before": load(),
    }


def load():
    try:
        return round(os.getloadavg()[0], 2)
    except (AttributeError, OSError):
        return None


def timed(cmd, env=None, watch=False):
    """Run `cmd`: its wall time and its result, whose `peak_kib` is, if `watch`, the most
    memory its processes held at once (`build_memory.py`), or None. A timed build is not
    watched, since watching slows it; its memory is measured in a build of its own."""
    wall, out, peak = build_memory.run(cmd, env=env, watch=watch)
    out.peak_kib = peak
    return wall, out


def median_of(values):
    """The median, or None when any value is unknown."""
    values = list(values)
    return None if not values or None in values else statistics.median(values)


def bundled_tcc(dz):
    """The TCC shipped beside `dz`, as a release lays it out (`toolchain::bundled_tcc`), which
    a debug build with no compiler named uses (T-0347); None where there is none."""
    name = exe("tcc")
    for lib in (Path(dz).parent / "lib", Path(dz).parent.parent / "lib"):
        if (lib / "tcc" / name).is_file():
            return lib / "tcc" / name
    return None


def build_measure(cxx, work):
    """The helper that times a run and reads its peak memory (measure.cpp), or None where
    there is no fork and wait4 to build it on."""
    if os.name == "nt":
        return None
    binary = work / "measure"
    out = subprocess.run(
        [cxx, "-std=c++17", "-O2", str(SUITE / "measure.cpp"), "-o", str(binary)],
        capture_output=True,
        text=True,
        check=False,
    )
    if out.returncode != 0:
        sys.exit(f"{cxx} failed on measure.cpp:\n{out.stderr}")
    return binary


def run_measured(cmd, measure):
    """Run `cmd`; return (wall seconds, peak resident KiB or None, stdout). On Windows the
    peak is the process's peak working set, read before its handle closes, as
    `bench_memory.py` reads it: Windows has no fork for `measure.cpp`, and a process started
    there does not inherit the interpreter's memory."""
    if measure is None and os.name == "nt":
        # Imported here: `bench_frame_systems` imports this module.
        import bench_frame_systems

        wall, rss, _, out = bench_frame_systems.run(cmd)
        return wall, rss, out
    if measure is None:
        wall, done = timed(cmd)
        rss = None
    else:
        _, done = timed([str(measure), *cmd])
        m = re.search(r"^measure: (\S+) (\d+)(?: \d+)?$", done.stderr, re.M)
        if not m:
            sys.exit(f"measure printed nothing for {cmd[0]}:\n{done.stderr}")
        wall, rss = float(m.group(1)), int(m.group(2))
    if done.returncode != 0:
        sys.exit(f"{cmd[0]} exited with {done.returncode}:\n{done.stderr}")
    return wall, rss, done.stdout


def checksum_of(text, what):
    m = re.search(r"^checksum (\S+)$", text, re.M)
    if not m:
        sys.exit(f"{what} printed no `checksum` line:\n{text}")
    return m.group(1)


# The phases `dz build --timings` reports that are Dazzle's own work, as opposed to importing
# C and C++ headers with libclang or running the C++ compiler.
DAZZLE_PHASES = [
    "manifests",
    "lex and parse",
    "#if and macros",
    "resolve names",
    "type check",
    "ownership",
    "placement",
    "instantiate generics",
    "lower",
    "emit C++",
    "emit C",
    "cranelift",
    # What the build read, recorded so a build with nothing changed can be skipped (T-0192).
    "build stamp",
]


def parse_timings(stderr):
    """The phases `--timings` printed, as {name: seconds}, the total left out."""
    phases = {}
    lines = stderr.splitlines()
    if "timings:" not in lines:
        return phases
    for line in lines[lines.index("timings:") + 1 :]:
        m = re.match(r"^\s+(.+?)\s+([\d.]+) ms$", line)
        if not m:
            break
        if m.group(1) != "total":
            phases[m.group(1)] = float(m.group(2)) / 1000
    return phases


def c_compiler(cxx):
    """The C compiler of C++ compiler `cxx`'s family, for the C output."""
    name = Path(cxx).name
    if "clang" in name:
        return cxx.replace("clang++", "clang")
    if "g++" in name:
        return cxx.replace("g++", "gcc")
    if name == "cl":
        return cxx
    sys.exit(f"no C compiler known for {cxx}")


# How `dz` makes a debug build with nothing of the machine's: what `--backend` is given, and what the
# report calls it. Cranelift's is the default (T-1606); the TCC a release ships builds the C one.
OWN_BUILDS = {"clif": ("cranelift", "by Cranelift, as `dz build` makes one"),
              "tcc": ("c", "through C, with the TCC a release ships")}


def dz_build(dz, project, cxx, mode, own=None, watch=False):
    """One `dz build` of `project`: its wall time, the phases `--timings` reported, and the
    most memory it held. With `own`, one of OWN_BUILDS, a debug build with no compiler named; the
    run stops where that is not what made it."""
    if own:
        cmd = [str(dz), "build", "--debug", "--backend", OWN_BUILDS[own][0], "--timings", str(project)]
        # Nothing may name another compiler, nor give it flags meant for clang or GCC.
        env = {k: v for k, v in os.environ.items()
               if k not in ("DZ_CC", "DZ_CXX", "DZ_CFLAGS", "DZ_LDFLAGS")}
    else:
        cmd = [str(dz), "build", f"--{mode}", "--timings", "--cc", c_compiler(cxx), str(project)]
        compile_align, link_align = align_flags(cxx, mode)
        env = {**os.environ}
        # `cl` contracts no float unless told to, and takes none of these flags.
        flags = [] if cxx == "cl" else [*program_flags(project.name), *compile_align]
        if link_align:
            env["DZ_LDFLAGS"] = " ".join([os.environ.get("DZ_LDFLAGS", ""), *link_align]).strip()
        if flags:
            env["DZ_CFLAGS"] = " ".join([os.environ.get("DZ_CFLAGS", ""), *flags]).strip()
    wall, out = timed(cmd, env=env, watch=watch)
    if out.returncode != 0:
        which = OWN_BUILDS[own][1] if own else cxx
        sys.exit(f"dz build --{mode} failed for {project.name} with {which}:\n{out.stdout}{out.stderr}")
    # Not the program that is to be measured (T-1502).
    if "without link-time optimisation" in out.stderr:
        sys.exit(f"{project.name}: built without link-time optimisation:\n{out.stderr}")
    if own == "clif" and not (project / "build" / "clif" / "obj" / "program.o").is_file():
        sys.exit(f"{project.name}: the debug build was not made by Cranelift")
    if own == "tcc":
        stamps = list((project / "build" / "c" / "obj" / "dz").glob("*.stamp"))
        if not any(str(bundled_tcc(dz)) in s.read_text(encoding="utf-8", errors="replace")
                   for s in stamps):
            sys.exit(f"{project.name}: the debug build was not made by the bundled TCC")
    return wall, parse_timings(out.stderr), out.peak_kib


def edited(text, line):
    return text.rstrip("\n") + "\n\n" + line + "\n"


def with_peak(results, peak):
    """`results`, each with the memory `peak` measured apart from them."""
    return [(*r[:-1], peak) for r in results]


def build_dazzle(dz, program, cxx, mode, work, builds, own=None):
    """Build the Dazzle half, in a copy of the project so the edits never reach the suite:
    `builds` times from clean, then `builds` times after a one-line change (EDIT), each
    after the one before it, the first of them after one more that is not counted. Return
    the binary of the last clean build and [(wall, phases, peak KiB)] for each of the two
    kinds."""
    project = BUILDS / (f"{program}-{own}" if own else program)
    shutil.rmtree(project, ignore_errors=True)
    shutil.copytree(
        SUITE / program, project, ignore=shutil.ignore_patterns("build", "main.cpp", "*.hpp", "rust")
    )
    # One build not counted, so that what is timed from clean finds the runtime and `std`
    # already compiled with this compiler, mode and flags, as the report says it does; a
    # program's own flags (`program_flags`) would otherwise compile them in its first build.
    dz_build(dz, project, cxx, mode, own)
    clean = []
    for _ in range(builds):
        shutil.rmtree(project / "build", ignore_errors=True)
        clean.append(dz_build(dz, project, cxx, mode, own))
    shutil.rmtree(project / "build", ignore_errors=True)
    clean = with_peak(clean, dz_build(dz, project, cxx, mode, own, watch=True)[2])
    binary = work / exe(f"{program}-dazzle-{own or cxx}-{mode}")
    shutil.copy2(project / "build" / "c" / "bin" / exe(module_name(project)), binary)

    # The first edit adds the line and is not counted: what is timed is someone changing
    # a line in a project they have already built since its last edit.
    main = project / "src" / "main.dz"
    original = main.read_text(encoding="utf-8")
    rebuilt = []
    for n in range(builds + 1):
        main.write_text(edited(original, EDIT["dazzle"].format(n)), encoding="utf-8")
        result = dz_build(dz, project, cxx, mode, own)
        if n:
            rebuilt.append(result)
    main.write_text(edited(original, EDIT["dazzle"].format(builds + 1)), encoding="utf-8")
    rebuilt = with_peak(rebuilt, dz_build(dz, project, cxx, mode, own, watch=True)[2])
    return binary, clean, rebuilt


def cpp_command(program, cxx, mode, source, binary):
    """The command that builds the C++ half. `-I`: an edited copy is compiled elsewhere, and
    finds a header beside `main.cpp` (`ecs`'s library) there."""
    compile_align, link_align = align_flags(cxx, mode)
    return [cxx, *CXX_FLAGS, *FLAGS[mode], *program_flags(program), *compile_align,
            *link_align, *windows_lld(cxx, mode), "-I", str(SUITE / program), str(source),
            "-o", str(binary)]


def build_once(dz, program, cxx, mode, work):
    """Both halves built once, untimed, for `--runs-only`: the two binaries."""
    project = BUILDS / program
    shutil.rmtree(project, ignore_errors=True)
    shutil.copytree(
        SUITE / program, project, ignore=shutil.ignore_patterns("build", "main.cpp", "*.hpp", "rust")
    )
    dz_build(dz, project, cxx, mode)
    dz_bin = work / exe(f"{program}-dazzle-{cxx}-{mode}")
    shutil.copy2(project / "build" / "c" / "bin" / exe(module_name(project)), dz_bin)
    cpp_bin = work / exe(f"{program}-cpp-{cxx}-{mode}")
    out = subprocess.run(cpp_command(program, cxx, mode, SUITE / program / "main.cpp", cpp_bin),
                         capture_output=True, text=True, check=False)
    if out.returncode != 0:
        sys.exit(f"{cxx} failed on {program}/main.cpp:\n{out.stderr}")
    return dz_bin, cpp_bin


def build_cpp(program, cxx, mode, work, builds):
    """Build the C++ half `builds` times from its source, then `builds` times after the same
    one-line change, one more first that is not counted. One file is one compiler
    invocation, so the change compiles all of it again. Return the binary and
    [(wall, peak KiB)] for each kind."""

    def compile_(source, binary, watch=False):
        seconds, out = timed(cpp_command(program, cxx, mode, source, binary), watch=watch)
        if out.returncode != 0:
            sys.exit(f"{cxx} failed on {program}/main.cpp:\n{out.stderr}")
        return seconds, out.peak_kib

    source = SUITE / program / "main.cpp"
    binary = work / exe(f"{program}-cpp-{cxx}-{mode}")
    clean = [compile_(source, binary) for _ in range(builds)]
    clean = with_peak(clean, compile_(source, binary, watch=True)[1])
    copy = work / f"{program}-edited.cpp"
    original = source.read_text(encoding="utf-8")
    rebuilt = []
    for n in range(builds + 1):
        copy.write_text(edited(original, EDIT["cpp"].format(n)), encoding="utf-8")
        seconds = compile_(copy, work / exe(f"{program}-cpp-{cxx}-{mode}-edited"))
        if n:
            rebuilt.append(seconds)
    copy.write_text(edited(original, EDIT["cpp"].format(builds + 1)), encoding="utf-8")
    edited_binary = work / exe(f"{program}-cpp-{cxx}-{mode}-edited")
    rebuilt = with_peak(rebuilt, compile_(copy, edited_binary, watch=True)[1])
    return binary, clean, rebuilt


def build_record(dazzle, cpp=None):
    """The medians of one kind of build: `dazzle` is [(wall, phases, peak KiB)], `cpp`
    [(wall, peak KiB)], or None for a Dazzle build alone (the bundled TCC's).
    `dazzle_frontend` is the sum of Dazzle's own phases; `phases` has every one; a
    `*_peak_kib` is the most memory the build's processes held at once."""
    phases = {n: statistics.median(p.get(n, 0.0) for _, p, _ in dazzle) for n in dazzle[0][1]}
    record = {
        "builds": len(dazzle),
        "dazzle": statistics.median(w for w, _, _ in dazzle),
        "dazzle_frontend": sum(t for n, t in phases.items() if n in DAZZLE_PHASES),
        "phases": phases,
        "dazzle_peak_kib": median_of(k for _, _, k in dazzle),
    }
    if cpp is not None:
        record["cpp"] = statistics.median(w for w, _ in cpp)
        record["cpp_peak_kib"] = median_of(k for _, k in cpp)
    return record


def build_both(dz, program, cxx, mode, work, builds):
    """Both halves in `mode`: the two binaries, and the records from clean and after a
    one-line change."""
    dz_bin, dz_clean, dz_rebuilt = build_dazzle(dz, program, cxx, mode, work, builds)
    cpp_bin, cpp_clean, cpp_rebuilt = build_cpp(program, cxx, mode, work, builds)
    return dz_bin, cpp_bin, build_record(dz_clean, cpp_clean), build_record(dz_rebuilt, cpp_rebuilt)


def summarise(walls):
    return {"median": statistics.median(walls), "min": min(walls), "runs": len(walls)}


def bench(dz, program, cxx, mode, runs, args, work, measure, builds, own=(), runs_only=False):
    # With `runs_only`, each half is built once and no build is timed.
    timings = {}
    own_sums = set()
    if runs_only:
        dz_bin, cpp_bin = build_once(dz, program, cxx, mode, work)
    else:
        dz_bin, cpp_bin, build, rebuild = build_both(dz, program, cxx, mode, work, builds)
        # Built in debug too, what someone waits on all day; none of these is run.
        _, _, debug_build, debug_rebuild = build_both(dz, program, cxx, "debug", work, builds)
        # Build time in `mode` and in debug: from clean, and after a one-line change.
        timings = {"build": build, "rebuild": rebuild, "debug_build": debug_build,
                   "debug_rebuild": debug_rebuild}
        # And in debug with nothing of the machine's. It does not depend on `cxx`, so it is
        # done with the first compiler only. What it makes is run, as many times as it is built.
        for how in own:
            binary, clean, rebuilt = build_dazzle(dz, program, cxx, "debug", work, builds, own=how)
            timings.update({f"{how}_build": build_record(clean), f"{how}_rebuild": build_record(rebuilt)})
            took = [run_measured([str(binary), *args], measure) for _ in range(builds)]
            timings[f"{how}_run"] = summarise([wall for wall, _, _ in took])
            own_sums = {checksum_of(text, f"{program} ({how})") for _, _, text in took}

    sides = {"dazzle": [str(dz_bin), *args], "cpp": [str(cpp_bin), *args]}
    walls = {"dazzle": [], "cpp": []}
    rss = {"dazzle": 0, "cpp": 0}
    sums = {}
    for r in range(runs):
        # Alternate which half goes first, so neither always runs on a warmer machine.
        order = ["dazzle", "cpp"] if r % 2 == 0 else ["cpp", "dazzle"]
        for side in order:
            wall, peak, text = run_measured(sides[side], measure)
            walls[side].append(wall)
            rss[side] = max(rss[side], peak or 0)
            sums.setdefault(checksum_of(text, f"{program} ({side}, {cxx})"), set()).add(side)
        for text in own_sums:
            sums.setdefault(text, set()).add("dazzle in debug")
    if len(sums) != 1:
        sys.exit(f"{program} with {cxx}: the halves disagree: {sums}")

    return {
        "program": program,
        "cxx": cxx,
        "checksum": next(iter(sums)),
        "dazzle": {**summarise(walls["dazzle"]), "peak_kib": rss["dazzle"] or None},
        "cpp": {**summarise(walls["cpp"]), "peak_kib": rss["cpp"] or None},
        **timings,
    }


def rust_crate(program):
    """The program's Rust half, a Cargo crate in `rust/`, if it has one (`ecs`, T-0172)."""
    crate = SUITE / program / "rust"
    return crate if (crate / "Cargo.toml").exists() else None


def rust_versions(crate):
    """The crate's binaries, in the order it declares them: each a version of the program,
    written another way."""
    text = (crate / "Cargo.toml").read_text(encoding="utf-8")
    return re.findall(r'^\[\[bin\]\]\s*\r?\nname\s*=\s*"([^"]+)"', text, re.M)


def build_rust(program, crate, version, mode, work, builds):
    """Build one version of the Rust half in `mode` or in debug, as `build_dazzle` builds:
    `builds` times from clean, then `builds` times after the same one-line change, one more
    first not counted. The crate is copied, so the edit never reaches the suite, and only
    this version's binary is built, so `ecs`'s three are not timed as one. Return its
    binary and the median of each kind. Rust has no compiler to choose, so it is built once
    whatever `--cxx` says; `--release` is its profile in `Cargo.toml`, written to match the
    C++ half's flags, and stands for both optimised modes."""
    project = BUILDS / f"{program}-rust-src"
    target = BUILDS / f"{program}-rust"
    shutil.rmtree(project, ignore_errors=True)
    shutil.copytree(crate, project, ignore=shutil.ignore_patterns("target"))
    profile = "debug" if mode == "debug" else "release"
    cmd = ["cargo", "build", "--locked", "--manifest-path", str(project / "Cargo.toml"),
           "--target-dir", str(target), "--bin", version]
    if profile == "release":
        cmd.append("--release")

    env = rust_env() if profile == "release" else None

    def build(watch=False):
        seconds, out = timed(cmd, env=env, watch=watch)
        if out.returncode != 0:
            sys.exit(f"cargo build failed for {program}/rust:\\n{out.stderr}")
        return seconds, out.peak_kib

    clean = []
    for _ in range(builds):
        shutil.rmtree(target, ignore_errors=True)
        clean.append(build())
    shutil.rmtree(target, ignore_errors=True)
    clean = with_peak(clean, build(watch=True)[1])
    binary = work / exe(f"{program}-rust-{version}-{mode}")
    shutil.copy2(target / profile / exe(version), binary)

    source = project / "src" / "bin" / f"{version}.rs"
    original = source.read_text(encoding="utf-8")
    rebuilt = []
    for n in range(builds + 1):
        source.write_text(edited(original, EDIT["rust"].format(n)), encoding="utf-8")
        result = build()
        if n:
            rebuilt.append(result)
    source.write_text(edited(original, EDIT["rust"].format(builds + 1)), encoding="utf-8")
    rebuilt = with_peak(rebuilt, build(watch=True)[1])

    def kind(results):
        return statistics.median(s for s, _ in results), median_of(k for _, k in results)

    return binary, kind(clean), kind(rebuilt)


def rust_env():
    """The environment an optimised Rust build gets: its code aligned as the other two
    halves' is, so not on Windows, where theirs is not (`align_flags`); None for the
    caller's own."""
    if not aligned_here():
        return None
    return {**os.environ,
            "RUSTFLAGS": " ".join([os.environ.get("RUSTFLAGS", ""), *RUST_ALIGN]).strip()}


def aligned_here():
    """Whether this run aligns code to 64 bytes: not with `--natural-layout`, nor on Windows."""
    return ALIGNED and os.name != "nt"


def build_rust_once(program, crate, version, work):
    """One version of the Rust half built once, untimed, for `--runs-only`: its binary."""
    target = BUILDS / f"{program}-rust"
    cmd = ["cargo", "build", "--locked", "--release", "--manifest-path", str(crate / "Cargo.toml"),
           "--target-dir", str(target), "--bin", version]
    out = subprocess.run(cmd, capture_output=True, text=True, check=False, env=rust_env())
    if out.returncode != 0:
        sys.exit(f"cargo build failed for {program}/rust:\n{out.stderr}")
    binary = work / exe(f"{program}-rust-{version}-release")
    shutil.copy2(target / "release" / exe(version), binary)
    return binary


def bench_rust(program, crate, mode, runs, args, work, measure, builds, runs_only=False):
    """Every version of the Rust half, built as the other two halves are, then run
    alternately, `runs` times each; they must agree."""
    binaries, times = {}, {}
    for v in rust_versions(crate):
        times[v] = {}
        if runs_only:
            binaries[v] = build_rust_once(program, crate, v, work)
            continue
        binaries[v], build, rebuild = build_rust(program, crate, v, mode, work, builds)
        _, debug_build, debug_rebuild = build_rust(program, crate, v, "debug", work, builds)
        for key, (seconds, peak) in [("build", build), ("rebuild", rebuild),
                                     ("debug_build", debug_build), ("debug_rebuild", debug_rebuild)]:
            times[v][key] = seconds
            times[v][f"{key}_peak_kib"] = peak
    versions = list(binaries)
    walls = {v: [] for v in versions}
    rss = {v: 0 for v in versions}
    sums = {}
    for r in range(runs):
        # Rotate which version goes first, as `bench` alternates the other two halves.
        for v in versions[r % len(versions):] + versions[: r % len(versions)]:
            wall, peak, text = run_measured([str(binaries[v]), *args], measure)
            walls[v].append(wall)
            rss[v] = max(rss[v], peak or 0)
            sums.setdefault(checksum_of(text, f"{program} (rust {v})"), set()).add(v)
    if len(sums) != 1:
        sys.exit(f"{program}: the Rust versions disagree: {sums}")
    return {
        "program": program,
        "checksum": next(iter(sums)),
        "versions": {
            v: {**summarise(walls[v]), "peak_kib": rss[v] or None, **times[v]} for v in versions
        },
        # The program's build times and memory: the median of its versions', which differ
        # little.
        **{k: median_of(times[v][k] for v in versions) for k in times[versions[0]]},
    }


def ms(seconds):
    return f"{seconds * 1000:.0f} ms"


def mib(kib):
    return f"{kib / 1024:.1f} MiB" if kib else "—"


def build_kinds(mode):
    """The four builds each result records, as (key, label)."""
    return [
        ("debug_build", "debug, from clean"),
        ("debug_rebuild", "debug, one-line change"),
        ("build", f"{mode}, from clean"),
        ("rebuild", f"{mode}, one-line change"),
    ]


def rust_report(rust_results, results):
    """The Rust halves' table: each version's run time, and Dazzle's against it on each
    compiler."""
    if not rust_results:
        return []
    compilers = list(dict.fromkeys(r["cxx"] for r in results))
    lines = [
        "",
        "Rust halves, each version of a program a binary of its crate in `rust/`, built with "
        "`cargo build --release`:",
        "",
        "| Program | Rust version | Run time | Peak memory | Build from clean | "
        + " | ".join(f"Dazzle / Rust, {c}" for c in compilers)
        + " |",
        "|---|---|---:|---:|---:|" + "---:|" * len(compilers),
    ]
    for rr in rust_results:
        dazzle = {r["cxx"]: r["dazzle"]["median"] for r in results if r["program"] == rr["program"]}
        for v, t in rr["versions"].items():
            ratios = [f"{dazzle[c] / t['median']:.2f}×" if c in dazzle else "—" for c in compilers]
            build = f"{rr['build']:.2f} s" if "build" in rr else "—"
            lines.append(
                f"| {rr['program']} | {v} | {ms(t['median'])} | {mib(t['peak_kib'])} "
                f"| {build} | " + " | ".join(ratios) + " |"
            )
    return lines


def runs_report(info, results, mode, runs, rust_results):
    """The report of a `--runs-only` run: run time and peak memory, no builds."""
    lines = [
        "| Program | Compiler | Dazzle | C++ | Dazzle / C++ | Peak memory (Dazzle / C++) |",
        "|---|---|---:|---:|---:|---:|",
    ]
    for r in results:
        d, c = r["dazzle"], r["cpp"]
        lines.append(
            f"| {r['program']} | {r['cxx']} | {ms(d['median'])} | {ms(c['median'])} "
            f"| {d['median'] / c['median']:.2f}× | {mib(d['peak_kib'])} / {mib(c['peak_kib'])} |"
        )
    lines += rust_report(rust_results, results)
    lines += [
        "",
        f"Run time is the median of {runs} runs of each half, alternating; peak memory is the "
        "largest of any run (the peak working set on Windows). Each half built once, in "
        f"`--{mode}`, and no build timed (`--runs-only`).",
        "",
        f"- CPU: {info['cpu']} ({info['cores']} threads)",
        f"- OS: {info['os']}",
    ]
    for cxx, version in info["compilers"].items():
        lines.append(f"- `{cxx}`: {version}")
    if rust_results:
        lines.append(f"- `rustc`: {info.get('rustc')}")
    lines.append(f"- Dazzle: commit {info['commit']}")
    return "\n".join(lines) + "\n"


def report(info, results, mode, runs, rust_results=()):
    if results and "build" not in results[0]:
        return runs_report(info, results, mode, runs, rust_results)
    flags = " ".join(CXX_FLAGS + MODES[mode])
    lines = [
        "| Program | Compiler | Dazzle | C++ | Dazzle / C++ | Peak memory (Dazzle / C++) "
        "| Build from clean: Dazzle / C++ |",
        "|---|---|---:|---:|---:|---:|---:|",
    ]
    for r in results:
        d, c, b = r["dazzle"], r["cpp"], r["build"]
        lines.append(
            f"| {r['program']} | {r['cxx']} | {ms(d['median'])} | {ms(c['median'])} "
            f"| {d['median'] / c['median']:.2f}× | {mib(d['peak_kib'])} / {mib(c['peak_kib'])} "
            f"| {b['dazzle']:.2f} s / {b['cpp']:.2f} s |"
        )
    kinds = build_kinds(mode)
    rust_builds = {rr["program"]: rr for rr in rust_results}
    lines += [
        "",
        "Build time, Dazzle / C++ / Rust:" if rust_results else "Build time, Dazzle / C++:",
        "",
        "| Program | Compiler | " + " | ".join(label for _, label in kinds) + " |",
        "|---|---|" + "---:|" * len(kinds),
    ]
    for r in results:
        rr = rust_builds.get(r["program"])
        cells = [
            f"{r[k]['dazzle']:.2f} s / {r[k]['cpp']:.2f} s" + (f" / {rr[k]:.2f} s" if rr else "")
            for k, _ in kinds
        ]
        lines.append(f"| {r['program']} | {r['cxx']} | " + " | ".join(cells) + " |")
    for how, (_, title) in OWN_BUILDS.items():
        of_it = [r for r in results if f"{how}_build" in r]
        if not of_it:
            continue
        lines += [
            "",
            f"Dazzle in debug, {title}:",
            "",
            "| Program | From clean | One-line change | Memory, from clean | The program runs |",
            "|---|---:|---:|---:|---:|",
        ]
        for r in of_it:
            clean, rebuilt = r[f"{how}_build"], r[f"{how}_rebuild"]
            lines.append(
                f"| {r['program']} | {clean['dazzle']:.2f} s | {rebuilt['dazzle']:.2f} s "
                f"| {mib(clean['dazzle_peak_kib'])} | {r[f'{how}_run']['median']:.2f} s |"
            )
    lines += [
        "",
        "Build memory from clean, Dazzle / C++" + (" / Rust" if rust_results else "")
        + ": the most the build's processes held at once.",
        "",
        "| Program | Compiler | " + " | ".join(label for _, label in kinds if "clean" in label) + " |",
        "|---|---|" + "---:|" * sum(1 for _, label in kinds if "clean" in label),
    ]
    for r in results:
        rr = rust_builds.get(r["program"])
        cells = [
            f"{mib(r[k].get('dazzle_peak_kib'))} / {mib(r[k].get('cpp_peak_kib'))}"
            + (f" / {mib(rr.get(k + '_peak_kib'))}" if rr else "")
            for k, label in kinds if "clean" in label
        ]
        lines.append(f"| {r['program']} | {r['cxx']} | " + " | ".join(cells) + " |")
    lines += [
        "",
        "<details>",
        "<summary>Where Dazzle's build time goes, from `dz build --timings`</summary>",
        "",
        "| Program | Compiler | Build | Dazzle's own phases | C and C++ headers "
        "| C compiler and link | Other |",
        "|---|---|---|---:|---:|---:|---:|",
    ]
    for r in results:
        for k, label in kinds:
            b = r[k]
            headers = b["phases"].get("C and C++ headers", 0.0)
            # Since T-0102 the link is a phase of its own; the column is the whole C side
            # (the C++ compiler's, before 0.4).
            compiler = (b["phases"].get("C compiler", 0.0) + b["phases"].get("C++ compiler", 0.0)
                        + b["phases"].get("link", 0.0))
            other = max(0.0, b["dazzle"] - b["dazzle_frontend"] - headers - compiler)
            lines.append(
                f"| {r['program']} | {r['cxx']} | {label} | {ms(b['dazzle_frontend'])} "
                f"| {ms(headers)} | {ms(compiler)} | {ms(other)} |"
            )
    lines += ["", "</details>"]
    lines += rust_report(rust_results, results)
    builds = results[0]["build"]["builds"] if results else 0
    lines += [
        "",
        f"Run time is the median of {runs} runs of each half, alternating. Build time is the "
        f"median of {builds} builds, in debug and in `--{mode}`. From clean, `build/` is "
        "deleted first: for Dazzle, `dz build` then compiles the program, and finds the runtime "
        "and the standard library already compiled, and `stdlib.h` already imported, in its "
        "per-user cache, as a C++ program finds its standard library already built; for C++, "
        "one compiler invocation. After a one-line change, a function is "
        "appended to the program's source and its number changed before each build, one more "
        "build first not counted: Dazzle compiles the program's own generated C again and "
        "links, and C++ compiles its one file again. Rust is built by `cargo build`, one "
        "binary from an empty target folder, its standard library already built, and after the "
        "same change to that binary's source; a program written several ways shows the median "
        "of its versions' builds. Dazzle's own "
        "phases are reading the manifests, parsing, macros, resolving names, type checking, "
        "ownership, placement, instantiating generics and emitting the C. Other is what no phase "
        "accounts for, mostly starting `dz` and linking the vendored libraries. Peak memory is "
        "the largest resident set of any run.",
        "",
        f"- CPU: {info['cpu']} ({info['cores']} threads)",
        f"- OS: {info['os']}",
    ]
    for cxx, version in info["compilers"].items():
        lines.append(f"- `{cxx}`: {version}")
    if rust_results:
        lines.append(f"- `rustc`: {info.get('rustc')}")
    lines += [
        f"- Mode: `--{mode}`. C++ flags: `{flags}`; Dazzle's generated code gets the same "
        "and `-fno-finite-loops -fno-strict-aliasing`, and with g++ in an optimised "
        "build `--param max-inline-insns-auto=70` (T-0190), `--param inline-unit-growth=100` "
        "(T-0234) and `-funswitch-loops` (T-0436). A program's `cxx_flags.txt` adds "
        "flags to both of its halves: `raytrace` and `ecs` have `-ffp-contract=off` (T-0174).",
        "- Layout: " + ("every function and loop aligned to 64 bytes, in all three languages "
                        "(T-0346)." if aligned_here() else "as each compiler lays it out "
                        "(`--natural-layout`, or Windows)."),
        f"- Dazzle: commit {info['commit']}",
        f"- Load average before / after: {info['load_before']} / {info['load_after']}",
    ]
    return "\n".join(lines) + "\n"


def stamp(run, version, summary=None, own=(), runs_only=False):
    """The run with what the website shows of it first: its version, when it was made, the
    commit it measured, how the halves were optimised and a one-line summary."""
    commit = subprocess.run(
        ["git", "-C", str(ROOT), "rev-parse", "--short=7", "HEAD"], capture_output=True, text=True
    ).stdout.strip()
    flags = " ".join(MODES[run["mode"]])
    if run["mode"] != "debug":
        flags = flags.replace(" -flto=auto", ", link-time optimised")
    if aligned_here():
        flags += ", code aligned to 64 bytes"
    if summary is None:
        what = (
            "The language as it is being built, measured at master"
            if version == "current"
            else f"{version} as it was released, measured at its tag"
        )
        if runs_only:
            summary = f"{what}: run time and peak memory, each half built once, no build timed."
        else:
            summary = (
                f"{what}: the C output, built by clang or gcc"
                + ("; debug builds also by Cranelift" if "clif" in own else "")
                + (" and by the TCC a release ships" if "tcc" in own else "")
                + ", with every build's memory."
            )
    now = time.localtime()
    head = {
        "version": version,
        "date": time.strftime("%Y-%m-%d", now),
        "time": time.strftime("%H:%M", now),
        "commit": commit,
        "flags": flags,
        "summary": summary,
    }
    return {**head, **run}


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    p.add_argument("programs", nargs="*", help="which programs (default: all)")
    p.add_argument("--cxx", default=None, help="comma-separated compilers (default: clang++,g++)")
    p.add_argument("--dz", default=None, help="the dz binary (default: target/release/dz)")
    p.add_argument("--mode", choices=sorted(MODES), default="release")
    p.add_argument("--natural-layout", action="store_true",
                   help="build without aligning every function and loop to 64 bytes (ALIGN_FLAGS)")
    p.add_argument("--runs", type=int, default=10)
    p.add_argument("--builds", type=int, default=3, help="clean builds of each half (default 3)")
    p.add_argument("--quick", action="store_true", help="small inputs and 2 runs")
    p.add_argument("--markdown", help="also write the report here")
    p.add_argument("--json", help="also write every measurement here")
    p.add_argument(
        "--version",
        default="current",
        help='what the run measures: "current" (the default), or a release made at its tag',
    )
    p.add_argument("--summary", help="the run's one line on the website (default: written for it)")
    p.add_argument(
        "--record",
        action="store_true",
        help="add this run to tests/bench_programs/history.jsonl and write HISTORY.md",
    )
    p.add_argument(
        "--check",
        action="store_true",
        help="exit 1 if a ratio is worse than the last run recorded, past the threshold",
    )
    p.add_argument(
        "--runs-only",
        action="store_true",
        help="run time and peak memory only: each half built once, no build timed; with "
        "--record, written to tests/bench_programs/runs-<system>.json",
    )
    a = p.parse_args()
    if a.quick and (a.record or a.check):
        sys.exit("--quick runs small inputs, which say nothing about speed: not recorded or compared")
    if a.runs_only and a.check:
        sys.exit("--runs-only times no build, and the history compares builds too: not compared")
    global ALIGNED
    ALIGNED = not a.natural_layout

    programs = a.programs or sorted(d.name for d in SUITE.iterdir() if (d / "main.cpp").exists())
    for prog in programs:
        if not (SUITE / prog / "main.cpp").exists():
            sys.exit(f"no program {prog!r} in {SUITE}")
    compilers = a.cxx.split(",") if a.cxx else [c for c in ("clang++", "g++") if shutil.which(c)]
    if not compilers:
        sys.exit("no C++ compiler found; pass --cxx")
    dz = Path(a.dz) if a.dz else ROOT / "target" / "release" / exe("dz")
    if not dz.exists():
        sys.exit(f"{dz} does not exist: build it with `cargo build --release -p dz`, since a "
                 "debug dz makes Dazzle's build time look worse than it is")
    # 0.6 and older have no Cranelift, nor a word of it in their help.
    has_clif = "Cranelift" in subprocess.run(
        [str(dz), "--help"], capture_output=True, text=True, encoding="utf-8", check=False).stdout
    own = [] if a.runs_only else [
        how for how, there in (("clif", has_clif), ("tcc", bundled_tcc(dz) is not None)) if there]
    if bundled_tcc(dz) is None and not a.runs_only:
        print(f"warning: no TCC beside {dz}, so the debug build a release makes with it is "
              "not measured; `python tools/release.py tcc --target <target> --out build/tcc` "
              f"builds one, and its `lib/tcc/` goes in {dz.parent / 'lib'}", file=sys.stderr)
    runs = 2 if a.quick and a.runs == 10 else a.runs

    info = machine()
    info["compilers"] = {c: first_line([c, "--version"]) for c in compilers}
    print(f"{info['cpu']}, load average {info['load_before']}", file=sys.stderr)
    # A load of one or two is a desktop doing nothing much; past an eighth of the threads,
    # something else is running.
    if info["load_before"] is not None and info["load_before"] > max(1.0, (info["cores"] or 8) / 8):
        print("warning: the machine is busy; these numbers will be noisy", file=sys.stderr)

    cargo = shutil.which("cargo")
    if any(rust_crate(p) for p in programs):
        if cargo:
            info["rustc"] = first_line(["rustc", "--version"])
        elif not a.quick:
            sys.exit("cargo is not on the path, and a program has a Rust half (`rust/`)")

    results = []
    rust_results = []
    with tempfile.TemporaryDirectory(prefix="dz-bench-") as tmp:
        measure = build_measure(compilers[0], Path(tmp))
        for prog in programs:
            # `quick_args.txt` is the small input the test suite runs each program on
            # (crates/dz/tests/run.rs); without --quick, a program's defaults are the full size.
            args = (SUITE / prog / "quick_args.txt").read_text().split() if a.quick else []
            builds = 1 if a.quick else a.builds
            for i, cxx in enumerate(compilers):
                print(f"{prog} with {cxx}...", file=sys.stderr)
                results.append(
                    bench(dz, prog, cxx, a.mode, runs, args, Path(tmp), measure, builds, own if i == 0 else (),
                          runs_only=a.runs_only)
                )
            crate = rust_crate(prog)
            if crate and cargo:
                print(f"{prog} in Rust...", file=sys.stderr)
                rr = bench_rust(prog, crate, a.mode, runs, args, Path(tmp), measure, builds,
                                runs_only=a.runs_only)
                theirs = {r["checksum"] for r in results if r["program"] == prog}
                if theirs != {rr["checksum"]}:
                    sys.exit(f"{prog}: the Rust half's checksum {rr['checksum']} is not {theirs}")
                rust_results.append(rr)
    info["load_after"] = load()

    text = report(info, results, a.mode, runs, rust_results)
    print(text)
    if a.markdown:
        Path(a.markdown).write_text(text, encoding="utf-8")
    run = stamp(
        {"machine": info, "mode": a.mode, "backend": "c", "results": results, "rust": rust_results},
        a.version,
        a.summary,
        own=own,
        runs_only=a.runs_only,
    )
    if a.json:
        Path(a.json).write_text(json.dumps(run, indent=2) + "\n", encoding="utf-8")
    whole = set(programs) == {d.name for d in SUITE.iterdir() if (d / "main.cpp").exists()}
    if a.record and whole and a.mode == "release" and not a.quick:
        out = runs_only_file() if a.runs_only else LATEST
        out.write_text(json.dumps(run, indent=2) + "\n", encoding="utf-8")
        print(f"written to {out.relative_to(ROOT)}, which the website reads", file=sys.stderr)

    # A run that timed no build is not in the history, whose records compare builds too.
    if a.quick or a.runs_only:
        return
    # Against the last run recorded on the same CPU and compiler (T-0075): ratios, since
    # the absolute times move between sittings and the ratio within a run much less.
    new = bench_history.records_of(run)
    lines, worse = bench_history.compare(new, bench_history.read())
    print("\nAgainst the last run recorded (tests/bench_programs/HISTORY.md):\n")
    print("\n".join(lines))
    if a.record:
        bench_history.append(new)
        bench_history.RENDERED.write_text(bench_history.render(bench_history.read()), encoding="utf-8")
        print(f"\nrecorded in {bench_history.HISTORY.relative_to(ROOT)}", file=sys.stderr)
    if worse:
        print(
            f"\n{worse} ratio(s) worse than the last run recorded, past "
            f"{bench_history.RUN_THRESHOLD:.0%} (run) or {bench_history.BUILD_THRESHOLD:.0%} (build)",
            file=sys.stderr,
        )
        if a.check:
            sys.exit(1)


if __name__ == "__main__":
    main()
