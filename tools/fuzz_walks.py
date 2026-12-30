"""fuzz_walks.py: a list kept somewhere, walked or viewed, and changed while that goes on (T-1370).

Every function crosses where a list is (a local, a field, an element of a list or an array, behind
a reference, a parameter, a map, an optional, an `Rc`, a `Box`, a loop's name), what is got from it (a
`for` over it, over `iter()`, `filter` or `map`; a view of the program's own, `in` one input or in
two), and how it is changed (grown, cleared, written over, by a method or a function). `bad` ones
change the list itself and go on, and must be refused. `good` ones change another list, or stop
first: a refused one is counted by its code, never wrong, since the check may not tell them apart.
A bad one of a `Cursor`, which keeps a reference to the list and finds its array again at each read,
reads nothing freed (54 were run under AddressSanitizer, T-1394), so it is counted as a good one.

    DZ=target/debug/dz python tools/fuzz_walks.py [--jobs 6] [--work DIR] [--only TEXT]

Prints each `bad` function that is accepted, as a name to give `--only`, and exits 1 if there is any."""

import argparse
import collections
import itertools
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

HEAD = """pub struct Club {
    pub squad: List<i32>
    pub subs:  List<Club>
}

view struct Cursor {
    pub list: &List<i32>

    pub fn at(&self, i: usize) -> &i32 in self.list@items {
        return &list[i]
    }
}

fn numbers() -> List<i32> {
    let mut xs = List<i32>()
    xs.push(5)
    xs.push(6)
    return xs
}

fn club() -> Club {
    let mut c = Club{ squad: numbers() }
    c.subs.push(Club{ squad: numbers() })
    return c
}

fn clubs() -> List<Club> {
    let mut cs = List<Club>()
    cs.push(club())
    return cs
}

fn whole(xs: &List<i32>) -> &[]i32 in xs@* {
    return xs.as_slice()
}

fn cursor(xs: &List<i32>) -> Cursor in xs {
    return Cursor{ list: xs }
}

fn cursor_or(xs: &List<i32>, or_this: &List<i32>) -> Cursor in (xs, or_this) {
    if xs.len() > 0 {
        return Cursor{ list: xs }
    }
    return Cursor{ list: or_this }
}

fn exact(xs: &List<i32>) -> &i32 in xs@items {
    return &xs[0]
}

fn either(xs: &List<i32>, or_this: &i32) -> &i32 in (xs@items, or_this) {
    if xs.len() > 0 {
        return &xs[0]
    }
    return or_this
}

fn choose(xs: &List<i32>, f: view fn(&i32) -> bool) -> &i32 in xs@items {
    for &x in xs {
        if f(x) {
            return x
        }
    }
    return &xs[0]
}

fn grow(xs: &mut List<i32>) kills xs@items {
    xs.reserve(1000)
}

fn lose(xs: &mut List<i32>) kills xs {
    xs = List<i32>()
}

"""

# Where the list is: the parameters, the clause, what comes before with the block it opens, and the list.
PLACES = {
    "local": ("", "", "let mut a = numbers()", "a"),
    "field": ("", "", "let mut a = club()", "a.squad"),
    "tuple": ("", "", "let mut a = (club(), 1)", "a.0.squad"),
    "elem": ("", "", "let mut a = clubs()", "a[0].squad"),
    "elem_i": ("", "", "let mut a = clubs()\n    let i: usize = 0", "a[i].squad"),
    "elem_of": ("", "", "let mut a = List<List<i32>>()\n    a.push(numbers())", "a[0]"),
    "array": ("", "", "let mut a = [club()]", "a[0].squad"),
    "deep": ("", "", "let mut a = clubs()", "a[0].subs[0].squad"),
    "ref": ("", "", "let mut a = clubs()\n    let r = &mut a[0]", "r.squad"),
    "ref_list": ("", "", "let mut a = clubs()\n    let r = &mut a[0].squad", "r"),
    "param": ("r: &mut Club", " kills r", "", "r.squad"),
    "param_list": ("r: &mut List<Club>", " kills r", "", "r[0].squad"),
    "param_self": ("r: &mut List<i32>", " kills r", "", "r"),
    "map": ("", "", "let mut a = HashMap<i32, Club>()\n    a.insert(1, club())\n    if let &mut r = a.get_mut(&1) {", "r.squad"),
    "optional": ("", "", "let mut a: Club? = club()\n    if let &mut r = a {", "r.squad"),
    "rc": ("", "", "let mut a = Rc<Club>(club())\n    if let &mut r = a {", "r.squad"),
    "box": ("", "", "let mut a = Box<Club>(club())\n    if let &mut r = a {", "r.squad"),
    "loop": ("", "", "let mut a = clubs()\n    for &mut r in a {", "r.squad"),
    "loop_deep": ("", "", "let mut a = clubs()\n    for &mut r in a {", "r.subs[0].squad"),
    "loop_map": ("", "", "let mut a = HashMap<i32, Club>()\n    a.insert(1, club())\n    for &mut r in a.values_mut() {", "r.squad"),
}

# What is got from it: a loop's head, or a value and how it is read.
GETS = {
    "for": ("for &p in {x} {{", "p"),
    "for_iter": ("for &p in {x}.iter() {{", "p"),
    "for_filter": ("for &p in {x}.filter(fn(p) {{ return p > 3 }}) {{", "p"),
    "for_map": ("for p in {x}.map(fn(p) {{ return p + 1 }}) {{", "p"),
    "for_slice": ("for &p in {x}.as_slice() {{", "p"),
    "for_whole": ("for &p in whole(&{x}) {{", "p"),
    "index": ("let v = &{x}[0]", "v"),
    "slice": ("let v = {x}[..]", "v[0]"),
    "iter": ("let v = {x}.iter()", None),
    "filter": ("let v = {x}.filter(fn(p) {{ return p > 3 }})", None),
    "map": ("let v = {x}.map(fn(p) {{ return p + 1 }})", None),
    "filter_kept": ("let least = 3\n    let keep = fn(p: &i32) -> bool {{ return p > least }}\n    let v = {x}.filter(keep)", None),
    "whole": ("let v = whole(&{x})", "v[0]"),
    "cursor_fn": ("let v = cursor(&{x})", "v.at(0)"),
    "cursor_or": ("let v = cursor_or(&{x}, &List<i32>())", "v.at(0)"),
    "cursor_two": ("let two = numbers()\n    let v = cursor_or(&{x}, &two)", "v.at(0)"),
    "exact": ("let v = exact(&{x})", "v"),
    "either": ("let v = either(&{x}, &7)", "v"),
    "either_kept": ("let seven = 7\n    let v = either(&{x}, &seven)", "v"),
    "choose": ("let v = choose(&{x}, fn(p) {{ return p > 5 }})", "v"),
    "cursor": ("let v = Cursor{{ list: &{x} }}\n    let w = v.at(0)", "w"),
}

CHANGES = {
    "push": "{x}.push(1)",
    "reserve": "{x}.reserve(1000)",
    "clear": "{x}.clear()",
    "write": "{x} = List<i32>()",
    "grow": "grow(&mut {x})",
    "lose": "lose(&mut {x})",
}


def function(name, place, get, change, way):
    """One case as a function: `bad`, `other` (another list is changed) or `first` (read, then changed)."""
    params, clause, before, x = PLACES[place]
    head, read = GETS[get]
    loop = head.startswith("for")
    if way == "first" and loop:
        return None
    show = f"println!(\"{{}}\", {read})" if read else (
        "for p in v {\n        println!(\"{}\", p)\n    }")
    changed = CHANGES[change].format(x="other" if way == "other" else x)
    lines = [before] if before else []
    lines += ["let mut other = numbers()"] if way == "other" else []
    lines.append(head.format(x=x))
    lines += [changed, show] if way != "first" else [show, changed]
    lines += ["}"] * (loop + before.endswith("{"))
    return f"pub fn {name}({params}){clause} {{\n    " + "\n    ".join(lines) + "\n}\n\n"


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--jobs", type=int, default=6)
    a.add_argument("--work", type=os.path.abspath, default="target/fuzz_walks")
    a.add_argument("--only", default="", help="the names that have this in them")
    o = a.parse_args()
    dz = os.path.abspath(os.environ.get("DZ", "target/debug/dz" + (".exe" if os.name == "nt" else "")))
    os.makedirs(o.work, exist_ok=True)
    files = []
    for place in PLACES:
        for way in ("bad", "other", "first"):
            text, at = HEAD, []
            for get, change in itertools.product(GETS, CHANGES):
                name = f"{way}_{place}_{get}_{change}"
                body = function(name, place, get, change, way) if o.only in name else None
                if body:
                    at.append((text.count("\n") + 1, name))
                    text += body
            if at:
                files.append((way, place, text + "on start() {}\n", at))

    def one(case):
        way, place, text, at = case
        path = os.path.join(o.work, f"{way}_{place}.dz")
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
        r = subprocess.run([dz, "check", path], capture_output=True, text=True, encoding="utf-8")
        said, found = r.stderr + r.stdout, collections.defaultdict(set)
        for code, line in re.findall(r"^error\[(DZ\d+)\].*?\n\s*┌─ .*?:(\d+):\d+$", said, re.M):
            owner = [n for start, n in at if start <= int(line)]
            found[owner[-1] if owner else "head"].add(code)
        if r.returncode and not found:
            found["head"].add("crash")
        return way, [n for _, n in at], found

    holes, good, broken, count = [], collections.Counter(), [], 0
    safe = re.compile(r"_cursor_(fn|or|two)_")
    ownership = {"DZ0402", "DZ0407", "DZ0413", "DZ0414", "DZ0415", "DZ0420", "DZ0436"}
    with ThreadPoolExecutor(o.jobs) as pool:
        for way, names, found in pool.map(one, files):
            count += len(names)
            broken += [(n, sorted(c - ownership)) for n, c in found.items() if c - ownership]
            for n in names:
                if way == "bad" and not safe.search(n) and n not in found and "head" not in found:
                    holes.append(n)
                elif way != "bad" or safe.search(n):
                    good["+".join(sorted(found.get(n, ()))) or "accepted"] += 1
    for n in holes:
        print("ACCEPTED", n)
    for n, c in broken[:12]:
        print("NOT A TEST", n, c)
    print(f"{count} functions, {len(holes)} bad ones accepted, {len(broken)} not a test; good ones: {dict(good)}")
    sys.exit(1 if holes or "crash" in str(broken) else 0)


if __name__ == "__main__":
    main()
