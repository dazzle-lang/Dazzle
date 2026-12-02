"""The C backend against the C++ backend over every program in `tests/run` (T-0341).

The seven `tests/bench_programs` only show the patterns they happen to use: a large value
returned by value, a moved-from parameter reset and dropped, a default copied whole. Each
was found because one program had it. This builds every `tests/run` program both ways,
optimised, with the same compiler family, and reports per program:

- the instructions run inside `main` (callgrind, `--toggle-collect=main`, so neither the
  loader nor C++'s static initialisation counts, and a busy machine changes nothing), C
  over C++: a program far above 1 names a construct the C output lowers worse;
- in each binary, the block copies and fills (`rep movs`, `rep stos`) and the calls to
  `memcpy`, `memmove` and `memset`: a large value copied or zeroed whole;
- whether the two print the same. A program with an `expected.cpp.txt` prints differently
  by design (the C++ output runs a moved-from value's drop, r149), so its "NO" is expected.

`threads` reads high or low at random: its `main` spins until a worker has run.

Linux only (valgrind, objdump). Usage:

    python3 tools/c_sweep.py [--dz target/debug/dz] [--cc gcc|clang] [--jobs 4]
                             [--only a,b] [--out target/c_sweep]
"""
import argparse
import concurrent.futures
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
RUN = REPO / "tests/run"


def c_programs():
    """The programs the C backend builds, as `crates/dz/tests/run.rs` lists them."""
    text = (REPO / "crates/dz/tests/run.rs").read_text()
    block = text.split("const C_BACKEND_PROGRAMS: &[&str] = &[", 1)[1].split("];", 1)[0]
    return re.findall(r'"([^"]+)"', block)


def module_name(project):
    m = re.search(r'^name\s*=\s*"([^"]+)"', (project / "dazzle.toml").read_text(), re.M)
    return m.group(1)


def run(cmd, cwd, timeout=600):
    return subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, timeout=timeout)


def instructions(binary, cwd, out_file):
    """Instructions run inside `main` and what the program printed. `LD_BIND_NOW` has the
    loader resolve every library function before `main`: resolved at its first call, as by
    default, each counted in `main`, which is not the program's code."""
    r = subprocess.run(["valgrind", "--tool=callgrind", "--toggle-collect=main",
                        f"--callgrind-out-file={out_file}", str(binary)],
                       cwd=cwd, capture_output=True, text=True, timeout=600,
                       env={**os.environ, "LD_BIND_NOW": "1"})
    m = re.search(r"Collected\s*:\s*(\d+)", r.stderr)
    if not m:
        return None, r.stdout
    # The C library sets up its allocator at the first `malloc`: inside `main` for a C
    # program, before it for a C++ one, whose runtime allocates at start-up. Not the
    # program's code either, so it is taken off.
    a = subprocess.run(["callgrind_annotate", "--inclusive=yes", str(out_file)],
                       capture_output=True, text=True)
    setup = [int(x.group(1).replace(",", "")) for x in
             re.finditer(r"^\s*([\d,]+) .*ptmalloc_init", a.stdout, re.M)]
    return int(m.group(1)) - max(setup, default=0), r.stdout


def copies(binary):
    """Block copies and fills, and calls to the C library's, in `binary`'s own code."""
    text = run(["objdump", "-d", "--no-show-raw-insn", str(binary)], binary.parent).stdout
    counts = {"rep movs": 0, "rep stos": 0, "memcpy": 0, "memmove": 0, "memset": 0}
    for line in text.splitlines():
        if "rep movs" in line:
            counts["rep movs"] += 1
        elif "rep stos" in line:
            counts["rep stos"] += 1
        elif "call" in line or "jmp" in line:
            for f in ("memcpy", "memmove", "memset"):
                if f"<{f}" in line:
                    counts[f] += 1
    return counts


def one(name, args, out):
    src = RUN / name
    work = out / name
    shutil.rmtree(work, ignore_errors=True)
    shutil.copytree(src, work, ignore=shutil.ignore_patterns("build"))
    # A path dependency is relative to the program's own folder: the copy names it whole.
    toml = work / "dazzle.toml"
    toml.write_text(re.sub(r'path = "(\.[^"]*)"',
                           lambda m: f'path = "{(src / m.group(1)).resolve().as_posix()}"',
                           toml.read_text()))
    cxx = {"gcc": "g++", "clang": "clang++"}[args.cc]
    row = {"program": name}
    for side, cmd in (
        ("cpp", [args.dz, "build", "--release", "--cxx", cxx, str(work)]),
        ("c", [args.dz, "build", "--release", "--backend", "c", "--cc", args.cc, str(work)]),
    ):
        r = run(cmd, work)
        if r.returncode != 0:
            row["error"] = f"{side} build failed: {(r.stdout + r.stderr)[-400:]}"
            return row
    exe = module_name(work)
    bins = {"cpp": work / "build/bin" / exe, "c": work / "build/c/bin" / exe}
    printed = {}
    for side, b in bins.items():
        if not b.exists():
            row["error"] = f"no {side} binary at {b}"
            return row
        row[f"ir_{side}"], printed[side] = instructions(b, work, work / f"callgrind.{side}")
        row[f"copies_{side}"] = copies(b)
    row["same_output"] = printed["c"] == printed["cpp"]
    if row["ir_c"] and row["ir_cpp"]:
        row["ratio"] = row["ir_c"] / row["ir_cpp"]
    return row


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--dz", default=str(REPO / "target/debug/dz"))
    p.add_argument("--cc", default="gcc", choices=["gcc", "clang"])
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--only", default="")
    p.add_argument("--out", default=str(REPO / "target/c_sweep"))
    args = p.parse_args()
    out = Path(args.out).resolve() / args.cc
    out.mkdir(parents=True, exist_ok=True)
    names = args.only.split(",") if args.only else c_programs()
    # `hello`'s count is what `main` costs before and after the program's own code: taken
    # off both sides, so a small program's ratio is its own code's.
    if "hello" not in names:
        names.insert(0, "hello")
    rows = []
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for row in pool.map(lambda n: one(n, args, out), names):
            rows.append(row)
            print(f"  {row['program']}", file=sys.stderr, flush=True)
    (out / "sweep.json").write_text(json.dumps(rows, indent=1))

    def block(row, side):
        c = row.get(f"copies_{side}", {})
        return f"{c.get('rep movs', 0)}/{c.get('rep stos', 0)}/{c.get('memcpy', 0) + c.get('memmove', 0)}/{c.get('memset', 0)}"

    base = next((r for r in rows if r["program"] == "hello" and "ratio" in r), None)
    for r in rows:
        if "ratio" in r and base:
            own_c, own_cpp = r["ir_c"] - base["ir_c"], r["ir_cpp"] - base["ir_cpp"]
            r["own_ratio"] = own_c / own_cpp if own_cpp > 0 else r["ratio"]
    if base:
        print(f"hello's main: {base['ir_c']:,} instructions in C, {base['ir_cpp']:,} in C++, "
              "taken off both in 'own'\n")
    print(f"{'program':24} {'C++ Ir':>12} {'C Ir':>12} {'C/C++':>6} {'own':>6}  "
          f"{'movs/stos/cpy/set C++':>22} {'C':>14}  same")
    good = [r for r in rows if "ratio" in r]
    for r in sorted(good, key=lambda r: -r.get("own_ratio", r["ratio"])):
        print(f"{r['program']:24} {r['ir_cpp']:>12,} {r['ir_c']:>12,} {r['ratio']:6.2f} "
              f"{r.get('own_ratio', r['ratio']):6.2f}  "
              f"{block(r, 'cpp'):>22} {block(r, 'c'):>14}  {'yes' if r['same_output'] else 'NO'}")
    for r in rows:
        if "ratio" not in r:
            print(f"{r['program']:24} {r.get('error', 'no count')}")
    total_c = sum(r["ir_c"] for r in good)
    total_cpp = sum(r["ir_cpp"] for r in good)
    if total_cpp:
        print(f"\n{len(good)} programs, {total_c:,} instructions in C, {total_cpp:,} in C++: "
              f"{total_c / total_cpp:.3f}")


if __name__ == "__main__":
    main()
