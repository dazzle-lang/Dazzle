"""fuzz_held.py: a view struct held in another, and what is read out of it after a free (T-1363).

Every program keeps a view struct in one or more others, each by value, by reference, or in an array, a
list, a slice, an optional or a tuple, gets a reference, a slice, an optional or the view struct itself out of it, by a
method, a free function or a method at each level, and then frees the memory (`bad`, to be
refused with DZ0413) or reads first and frees after (`good`, to be accepted). A `good` one that
another ownership rule refuses is counted, never wrong: the check may say it cannot follow it.

    DZ=target/debug/dz python tools/fuzz_held.py [--depth 2] [--sample N] [--jobs 8] [--work DIR]

Prints each `bad` program that is accepted, and exits 1 if there is any."""

import argparse
import collections
import itertools
import os
import random
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

# How a level keeps what is under it: the field's type, its value from the value `x` below, the read
# of it, its path in a clause (`None`: a clause cannot go on, and names the field), and what is declared first.
HOLDS = {
    "val": ("{t}", "{x}", "{b}", "", None),
    "ref": ("&{t}", "&k{i}", "{b}", "", "let k{i} = {x}"),
    "mref": ("&mut {t}", "&mut k{i}", "{b}", "", "let mut k{i} = {x}"),
    "arr": ("[1]{t}", "[{x}]", "{b}[0]", "[*]", None),
    "list": ("List<{t}>", "k{i}", "{b}[0]", "[*]", "let mut k{i} = List<{t}>()\n    k{i}.push({x})"),
    "slice": ("&[]{t}", "k{i}[..]", "{b}[0]", "[*]", "let k{i} = [{x}]"),
    "opt": ("{t}?", "{x}", "({b} or unreachable)", None, None),
    "tup": ("({t}, i32)", "({x}, 1)", "{b}.0", None, None),
}

# What the innermost views: the field's type, its value, how an `i32` of it is reached, and that in a clause.
VIEWS = {
    "list": ("&List<i32>", "&xs", "[0]", "@items"),
    "mlist": ("&mut List<i32>", "&mut xs", "[0]", "@items"),
    "slice": ("&[]i32", "xs[..]", "[0]", ""),
    "elem": ("&i32", "&xs[0]", "", ""),
}

# What is got: its type, the `return`, whether it is of the elements, and how `main` reads `n`.
GOT = {
    "ref": ("&i32", "return &{e}", True, "n"),
    "opt": ("(&i32)?", "return &{e}", True, "n or unreachable"),
    "tuple": ("(&i32, i32)", "return (&{e}, 1)", True, "n.0"),
    "struct": ("L0", "return {l0}", False, "n.v{r}"),
}
WAYS = ["method", "free", "each"]


def program(levels, view, got, way, bad):
    vt, vx, read, under = VIEWS[view]
    ret, body, elements, use = GOT[got]
    out = [f"view struct L0 {{\n    pub v: {vt}\n"]
    clause0 = f"in self.v{under}" if elements else ""
    if way == "each":
        # A struct got from the innermost is a copy of what the level above reads.
        if got == "struct":
            return None
        out.append(f"\n    pub fn first(&self) -> {ret} {clause0} {{\n        "
                   + body.format(e=f"self.v{read}", l0="self") + "\n    }\n")
    out.append("}\n\n")
    value, first = f"L0{{ v: {vx} }}", []
    chain, path, stopped = "", "", False
    for i, h in enumerate(levels, 1):
        ft, fx, fb, fp, pre = HOLDS[h]
        t = f"L{i - 1}"
        out.append(f"view struct L{i} {{\n    pub f: {ft.format(t=t)}\n")
        if way == "each" or (way == "method" and i == len(levels)):
            # Outside in: the last level's field first.
            expr, where, end = "self", "self", False
            inner = levels[:i][::-1] if way == "method" else [h]
            for k in inner:
                _, _, b, p, _ = HOLDS[k]
                expr = b.format(b=expr + ".f")
                if not end:
                    where += ".f" + (p or "")
                    end = p is None
            if way == "each":
                line = f"return {expr}.first()"
                tail = "" if end else ".v" + under if i == 1 else None
                if tail is None:
                    # The clause goes all the way down, by the levels under this one.
                    tail, e2 = "", False
                    for k in levels[:i - 1][::-1]:
                        p = HOLDS[k][3]
                        if not e2:
                            tail += ".f" + (p or "")
                            e2 = p is None
                    tail += "" if e2 else ".v" + under
            else:
                line = body.format(e=f"{expr}.v{read}", l0=expr)
                tail = "" if end or not elements else ".v" + under
            out.append(f"\n    pub fn first(&self) -> {ret} in {where}{tail} {{\n        {line}\n    }}\n")
        out.append("}\n\n")
        if pre:
            first.append(pre.format(t=t, x=value, i=i))
        value = f"L{i}{{ f: {fx.format(x=value, i=i)} }}"
    if way == "free":
        expr, where, end = "r", "r", False
        for k in levels[::-1]:
            _, _, b, p, _ = HOLDS[k]
            expr = b.format(b=expr + ".f")
            if not end:
                where += ".f" + (p or "")
                end = p is None
        tail = "" if end or not elements else ".v" + under
        out.append(f"fn first(r: &L{len(levels)}) -> {ret} in {where}{tail} {{\n    "
                   + body.format(e=f"{expr}.v{read}", l0=expr) + "\n}\n\n")
    free = ("    xs.clear()\n    xs.shrink_to_fit()\n    let mut ys = List<i32>()\n    ys.push(-7)\n"
            "    println!(\"{}\", ys[0])\n")
    # A view of the list itself is still good once it is cleared: the list has to go.
    if got == "struct" and under:
        free = "    let ys = xs\n    println!(\"{}\", ys.len())\n"
    show = "    println!(\"{}\", " + use.format(r=read) + ")\n"
    call = "first(&r)" if way == "free" else "r.first()"
    out.append("on start() {\n    let mut xs = List<i32>()\n    xs.push(42)\n"
               + "".join(f"    {f}\n" for f in first)
               + f"    let r = {value}\n    let n = {call}\n" + (free + show if bad else show + free) + "}\n")
    return "".join(out)


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--depth", type=int, default=2)
    a.add_argument("--sample", type=int, default=0, help="at most this many of each depth")
    a.add_argument("--jobs", type=int, default=8)
    a.add_argument("--seed", type=int, default=1)
    a.add_argument("--work", type=os.path.abspath, default="target/fuzz_held")
    o = a.parse_args()
    dz = os.path.abspath(os.environ.get("DZ", "target/debug/dz" + (".exe" if os.name == "nt" else "")))
    os.makedirs(o.work, exist_ok=True)
    rng, todo = random.Random(o.seed), []
    for d in range(1, o.depth + 1):
        every = list(itertools.product(itertools.product(HOLDS, repeat=d), VIEWS, GOT, WAYS))
        todo += rng.sample(every, o.sample) if o.sample and len(every) > o.sample else every

    def one(case):
        levels, view, got, way = case
        found = []
        for bad in (True, False):
            text = program(levels, view, got, way, bad)
            if text is None:
                continue
            name = "_".join(["bad" if bad else "good", *levels, view, got, way])
            path = os.path.join(o.work, name + ".dz")
            with open(path, "w", encoding="utf-8", newline="\n") as f:
                f.write(text)
            r = subprocess.run([dz, "check", path], capture_output=True, text=True, encoding="utf-8")
            codes = sorted(set(re.findall(r"^error\[(DZ\d+)\]", r.stderr + r.stdout, re.M)))
            if r.returncode and not codes:
                codes = ["crash"]
            found.append((bad, name, codes))
        return found

    with ThreadPoolExecutor(o.jobs) as pool:
        results = [r for f in pool.map(one, todo) for r in f]
    holes = [n for bad, n, codes in results if bad and not codes]
    good = collections.Counter("+".join(c) or "accepted" for bad, _, c in results if not bad)
    # A mistake of this script's, not of the program: nothing was tested.
    ownership = {"DZ0410", "DZ0413", "DZ0414", "DZ0415", "DZ0420", "DZ0436", "DZ0439", "DZ0570"}
    broken = [(n, c) for _, n, c in results if set(c) - ownership]
    for n in holes:
        print("ACCEPTED", os.path.join(o.work, n + ".dz"))
    for n, c in broken[:10]:
        print("NOT A TEST", n, c)
    print(f"{len(results)} programs, {len(holes)} bad ones accepted, {len(broken)} not a test; good ones: {dict(good)}")
    sys.exit(1 if holes else 0)


if __name__ == "__main__":
    main()
