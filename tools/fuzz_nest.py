#!/usr/bin/env python3
"""Every nesting of containers and references, and every clause that names a part of it (T-1361).

A list at the bottom is kept in lists, arrays, `&mut`s, slices and view structs, `--depth` of them in each
other, in every order. A function given the outermost grows the list and says `kills` of one path on the way
to it, each in turn; its caller holds a reference into the list and reads it after the call. Whatever the
clause, that must be refused, in the function or in its caller, so a program that is accepted is a hole.
Three deep is a few seconds, and four, which found what three did not at first, a minute or two.

    cargo build --release -p dz
    python3 tools/fuzz_nest.py                 # three deep
    python3 tools/fuzz_nest.py --depth=4       # after a change to what a clause ends
    python3 tools/fuzz_nest.py --valid         # the caller reads another list, and this one afresh
    python3 tools/fuzz_nest.py --only=RLA_2 --print

A name is the wrappers from the inside out, `R` a `&mut`, `L` a list, `A` an array, `S` a slice of what is
below, `V` a view struct, and the clause's number. `--valid` writes the whole path, so what it prints is
valid code that is refused, but for a list of `&mut List`s: `x@items` is the clause there (spec 6.7).
"""
import argparse
import collections
import itertools
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def build(wrappers):
    """The view structs, the body that makes the value, the path from it to the list, and how it is given."""
    structs = []
    body = ["let mut v0 = List<i32>()", "v0.push(7)"]
    ty, var, path, lent = "List<i32>", "v0", "", False
    element = None
    for i, wrapper in enumerate(wrappers, 1):
        name = f"v{i}"
        if wrapper == "L":
            body += [f"let mut {name} = List<{ty}>()", f"{name}.push({var})"]
            path, element, ty, lent = "[0]" + path, ty, f"List<{ty}>", False
        elif wrapper == "A":
            body.append(f"let mut {name} = [{var}]")
            path, element, ty, lent = "[0]" + path, ty, f"[1]{ty}", False
        elif wrapper == "R":
            if lent:
                return None
            body.append(f"let {name} = &mut {var}")
            element, ty, lent = None, f"&mut {ty}", True
        elif wrapper == "S":
            if element is None:
                return None
            body.append(f"let {name} = {var}[..]")
            element, ty, lent = None, f"&mut []{element}", True
        else:
            structs.append(f"view struct W{i} {{ pub f: {ty} }}")
            body.append(f"let mut {name} = W{i}{{ f: {var} }}")
            path, element, ty, lent = ".f" + path, None, f"W{i}", False
        var = name
    # With no reference in it, the list is a part of what is given, which other tests have.
    if "&mut" not in ty and not structs:
        return None
    mutable = "" if lent else "&mut "
    return structs, body, path, mutable + ty, var, mutable + var


def clauses(path):
    said = [""]
    for step in re.findall(r"\[0\]|\.f", path):
        said.append(said[-1] + step.replace("[0]", "[*]"))
    return [f"{s}{own}" for s in said for own in ("", "@items")]


def programs(depth, valid):
    out = {}
    for n in range(1, depth + 1):
        for wrappers in itertools.product("LARSV", repeat=n):
            built = build(wrappers)
            if built is None:
                continue
            structs, body, path, param, var, given = built
            said = list(enumerate(clauses(path)))
            for k, clause in said[-1:] if valid else said:
                lines = [*structs, "", f"fn g(x: {param}) kills x{clause} {{ x{path}.reserve(1000) }}"]
                lines += ["", "on start() {"]
                if valid:
                    lines += ["    let mut other = List<i32>()", "    other.push(8)"]
                lines += [f"    {line}" for line in body]
                lines.append(f"    let r = &{'other' if valid else var + path}[0]")
                again = f"r, {var}{path}[0]" if valid else "r"
                shown = " ".join("{}" for _ in again.split(", "))
                lines += [f"    g({given})", f'    println!("{shown}", {again})', "}", ""]
                out["".join(wrappers) + f"_{k}"] = "\n".join(lines)
    return out


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--depth", type=int, default=3)
    p.add_argument("--valid", action="store_true")
    p.add_argument("--only", help="names, or their first letters, with commas")
    p.add_argument("--print", action="store_true")
    p.add_argument("--jobs", type=int, default=max(1, (os.cpu_count() or 2) // 2))
    p.add_argument("--work", type=os.path.abspath, default=str(ROOT / "target/fuzz_nest"))
    args = p.parse_args()
    exe = "dz.exe" if os.name == "nt" else "dz"
    dz = os.environ.get("DZ") or str(ROOT / "target/release" / exe)
    todo = programs(args.depth, args.valid)
    if args.only:
        todo = {n: s for n, s in todo.items() if n.startswith(tuple(args.only.split(",")))}
    if args.print:
        print("\n".join(f"// {n}\n{s}" for n, s in todo.items()))
        return 0
    work = Path(args.work)
    work.mkdir(parents=True, exist_ok=True)

    def check(name):
        file = work / f"{name}.dz"
        file.write_text(todo[name], encoding="utf-8")
        run = subprocess.run([dz, "check", str(file)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        text = run.stdout.decode("utf-8", "replace")
        codes = sorted(set(re.findall(r"error\[(DZ\d+)\]", text)))
        # A clause that names no memory there is refused by its own code, and says nothing here.
        fine = {"DZ0413", "DZ0415", "DZ0562"}
        if run.returncode == 0:
            return name, "accepted"
        return name, "+".join(codes) if codes and set(codes) <= fine else f"ODD {'+'.join(codes)}"

    with ThreadPoolExecutor(args.jobs) as pool:
        results = list(pool.map(check, sorted(todo)))
    tally = collections.Counter(told for _, told in results)
    wrong = [f"{n} ({told})" for n, told in results if (told == "accepted") != args.valid]
    if not args.valid:
        wrong += [f"{n} ({told})" for n, told in results if told.startswith("ODD")]
    for name in wrong:
        print(name)
    print(f"{len(results)} programs, {dict(tally)}; {len(wrong)} wrong")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
