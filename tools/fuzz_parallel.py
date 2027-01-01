#!/usr/bin/env python3
"""Fuzz the threads checks against ThreadSanitizer (T-0277, spec §22).

`tools/fuzz_ties.py` does this for one thread under AddressSanitizer; this is the same for
code that runs at the same time. Each case writes a list on other threads while reading a
place that may or may not be the same memory:

- **what is written**: a local, a field, an element of a `List` or an array, a tuple's
  part, the value inside an `Rc` or a `Box`; looped over directly, through a `&mut` held in
  a local, or as a slice;
- **how**: a `parallel for` whose passes each write their element, or a `parallel { … }`
  block one of whose calls writes the whole list; written in place, or inside a function
  given the two that `lends` the written one (spec §22.12);
- **what is read** beside it: the same place, a sibling, the struct, array or tuple it is
  in, a slice of it or of another, a view struct viewing it, a `&` held in a local, another
  `Rc` or the `Box`.

One case in four is a **query** (§22.8) instead: a `parallel` block of two calls on a store
keyed by type, each a `Query` over one or both of two components, each `&` or `&mut`, or a
part read or written directly, or the part grown.

Four kinds more (T-0876), a case in ten each:

- a **thread-local** one: a list of a `#[thread_local]` static, or something made of it, given to
  another thread by a `parallel` block, a loop or a function that does so, beside a call that
  changes the static by its name, on the thread whose it is;
- one `&mut` **twice** in a list, an array or a view struct, whose passes write through each;
- a pass that **ends early**, by an `or return`, `or continue` or `or break` in it or in a loop of
  it: the passes left are to run all the same, so the sum is compared with a plain loop's;
- one that gathers **`into`** a list, a deque, a text, a set, a map or a struct of them (§22.3, T-0443),
  which reads or adds something that may be the same memory, and is compared with a plain loop's too.

Every case goes through `dz check`, and

- **an accepted case** is built under ThreadSanitizer and run. A report is a hole in §22's
  checks: safe code with a data race.
- **a case refused by the threads or ties checks** is built anyway, through a debug `dz`'s
  `DZ_FUZZ_ALLOW`, and run. One that ThreadSanitizer flags is a refusal that was needed; one
  that runs clean may still be (a race is seen only when it happens), so the count is a
  measure, not a verdict.

    cargo build -p dz
    python3 tools/fuzz_parallel.py                    # 120 cases, seed 1
    python3 tools/fuzz_parallel.py --cases 600 --seed 7
    python3 tools/fuzz_parallel.py --cc gcc

Each case is one function of a batch program, so a batch costs two builds, not one per case.
Findings are written to `target/fuzz_parallel/findings/` (`--work` moves it), one program
each, and the run exits 1 if an accepted case raced or its batch failed to build. Linux with
clang++ or g++ and the ThreadSanitizer runtime; on a kernel whose address randomisation is
wider than ThreadSanitizer allows, `sysctl vm.mmap_rnd_bits=28` first, as CI's `tsan` job does.
"""

import argparse
import json
import os
import random
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / "target" / "fuzz_parallel"
SANITIZE = "-fsanitize=thread -fno-omit-frame-pointer -g -O1"

# What the checks of §6.7 and §22 refuse that a run can show to be right or wrong. A refusal
# for any other reason means the generator wrote something it should not have.
CHECKS = {"DZ0413", "DZ0420", "DZ0424", "DZ0430", "DZ0431", "DZ0433", "DZ0434", "DZ0441", "DZ0599"}

MANIFEST = """[module]
name    = "fuzz"
sources = ["src/**/*.dz"]

[dependencies]
std = { open = true }

[build]
output = "executable"
"""

# Long enough that a loop's passes are split over several workers, short enough that every
# pass reading the whole of a list stays quick under ThreadSanitizer.
PRELUDE = """const N: usize = 512

pub struct World {
    pub items: List<i32>
    pub others: List<i32>
}

view struct Look {
    m_of: &List<i32>
    tie @of = m_of

    pub Look(of: &List<i32> into @of) {
        m_of = of
    }

    pub fn of(&self) -> &List<i32> in self@of {
        return m_of
    }
}

fn filled() -> List<i32> {
    let mut xs = List<i32>()
    let mut k: usize = 0
    while k < N {
        xs.push(k as i32)
        k += 1
    }
    return xs
}

fn bump_all(a: &mut List<i32>) {
    for &mut v in a {
        v += 1
    }
}

fn bump_slice(a: &mut []i32) {
    for &mut v in a {
        v += 1
    }
}

fn read_list(b: &List<i32>, out: &mut i32) {
    let mut s = 0
    for &v in b {
        s += v
    }
    out = s
}

fn read_slice(b: &[]i32, out: &mut i32) {
    let mut s = 0
    for &v in b {
        s += v
    }
    out = s
}

fn read_world(b: &World, out: &mut i32) {
    let mut s = 0
    read_list(&b.items, &mut s)
    let mut t = 0
    read_list(&b.others, &mut t)
    out = s + t
}

fn read_lists(b: &List<List<i32>>, out: &mut i32) {
    let mut s = 0
    for &l in b {
        let mut t = 0
        read_list(l, &mut t)
        s += t
    }
    out = s
}

fn read_array(b: &[2]List<i32>, out: &mut i32) {
    let mut s = 0
    read_list(&b[0], &mut s)
    let mut t = 0
    read_list(&b[1], &mut t)
    out = s + t
}

fn read_tuple(b: &(List<i32>, List<i32>), out: &mut i32) {
    let mut s = 0
    read_list(&b.0, &mut s)
    let mut t = 0
    read_list(&b.1, &mut t)
    out = s + t
}

fn read_rc(b: &Rc<List<i32>>, out: &mut i32) {
    if let &l = b {
        read_list(l, out)
    }
}

fn read_box(b: &Box<List<i32>>, out: &mut i32) {
    if let &l = b {
        read_list(l, out)
    }
}

fn read_look(b: &Look, out: &mut i32) {
    read_list(b.of(), out)
}

// A store keyed by type, and a query over a pack of its components (spec §22.8).
trait HasItems {
    fn items(&self) -> &List<i32> in self
    fn items_mut(&mut self) -> &mut List<i32> in self
}

pub struct Left {
    pub m_items: List<i32>
}

pub struct Right {
    pub m_items: List<i32>
}

impl HasItems for Left {
    fn items(&self) -> &List<i32> in self {
        return &m_items
    }

    fn items_mut(&mut self) -> &mut List<i32> in self {
        return &mut m_items
    }
}

impl HasItems for Right {
    fn items(&self) -> &List<i32> in self {
        return &m_items
    }

    fn items_mut(&mut self) -> &mut List<i32> in self {
        return &mut m_items
    }
}

trait Touch {
    fn touch(&mut self) -> i32
}

view struct Read<T> {
    pub(module) part: &T
}

view struct Write<T> {
    pub(module) part: &mut T
}

impl<T: HasItems> Touch for Read<T> {
    fn touch(&mut self) -> i32 {
        let mut s = 0
        read_list(part.items(), &mut s)
        return s
    }
}

impl<T: HasItems> Touch for Write<T> {
    fn touch(&mut self) -> i32 {
        bump_all(part.items_mut())
        return 0
    }
}

trait Access {
    type Component
    view type Pool: Touch

    fn wrap(part: &mut Component) -> Pool in part
}

impl<T: HasItems> Access for &T {
    type Component = T
    type Pool = Read<T>

    fn wrap(part: &mut T) -> Read<T> in part {
        return Read<T>{ part: part }
    }
}

impl<T: HasItems> Access for &mut T {
    type Component = T
    type Pool = Write<T>

    fn wrap(part: &mut T) -> Write<T> in part {
        return Write<T>{ part: part }
    }
}

view struct Query<view ..A: Access> {
    pub(module) pools: (..A::Pool)

    pub fn touch_all(&mut self) -> i32 {
        return sum_of(..pools.touch())
    }
}

fn sum_of(found: ..i32) -> i32 {
    let mut s = 0
    for f in found {
        s += f
    }
    return s
}

pub struct Store {
    m_sets: TypeMap

    tie @[T] = m_sets[T]

    pub Store() {
        m_sets = TypeMap()
        m_sets.insert(Left{ m_items: filled() })
        m_sets.insert(Right{ m_items: filled() })
    }

    pub fn part<T>(&mut self) -> &mut T in self@[T] {
        return m_sets.get_mut<T>() or unreachable
    }

    pub fn query<view ..A: Access>(&mut self) -> Query<..A> in self@[..A::Component] {
        return Query<..A>{ pools: (..A::wrap(self.part<A::Component>()),) }
    }
}

fn run<view ..A: Access>(q: Query<..A>, out: &mut i32) {
    let mut held = q
    out = held.touch_all()
}

fn grow(xs: &mut List<i32>) kills xs@items {
    let mut k = 0
    while k < 64 {
        xs.push(k)
        k += 1
    }
}

#[thread_local]
static MINE: List<i32> = List<i32>()

#[thread_local]
static PAIR: World = World{ items: List<i32>(), others: List<i32>() }

fn grow_mine() kills MINE@items, PAIR.items@items {
    for k in 0..256 {
        MINE.push(k)
        PAIR.items.push(k)
    }
}

struct Gathered {
    pub sum: i64
    pub all: List<i32>

    pub fn add(&mut self, v: i32) kills self.all@items {
        sum += v as i64
        all.push(v)
    }
}

impl Merge for Gathered {
    fn merge(&mut self, part: Gathered) kills self.all@items sends part to self {
        sum += part.sum
        all.merge(part.all)
    }
}

fn part_of(w: &World) -> &List<i32> in w {
    return &w.items
}

fn read_there(b: &List<i32>, out: &mut i32) kills MINE@items, PAIR.items@items lends out {
    parallel {
        grow_mine()
        read_list(b, out)
    }
}

fn read_through(b: &List<i32>, out: &mut i32) kills MINE@items, PAIR.items@items lends out {
    read_there(b, out)
}

view struct Aim {
    pub at: &mut List<i32>
}

fn some_of(i: i32) -> i32? {
    if i % 3 == 0 {
        return none
    }
    return i
}
"""

# Every case starts with these places, each a list of N, or made of them.
PLACES = """    let mut xs = filled()
    let mut ys = filled()
    let mut w = World{ items: filled(), others: filled() }
    let mut ls = List<List<i32>>()
    ls.push(filled())
    ls.push(filled())
    let mut arr = [filled(), filled()]
    let mut t = (filled(), filled())
    let mut rc = Rc<List<i32>>(filled())
    let rc2 = rc.clone()
    let mut bx = Box<List<i32>>(filled())
    let i: usize = 0
    let j: usize = 1"""

# What is written: the place, and the statement it is reached inside, if any.
WRITTEN = [
    ("xs", None),
    ("w.items", None),
    ("ls[0]", None),
    ("ls[i]", None),
    ("arr[0]", None),
    ("arr[i]", None),
    ("t.0", None),
    ("v", "if let &mut v = rc {"),
    ("v", "if let &mut v = bx {"),
]

# What is read: (a statement that makes it, or None; the argument; its reader; its type as a
# parameter). `P` is the written place, for the readers that reach it by construction.
READ = [
    (None, "&P", "read_list", "&List<i32>"),
    (None, "&xs", "read_list", "&List<i32>"),
    (None, "&ys", "read_list", "&List<i32>"),
    (None, "&w.items", "read_list", "&List<i32>"),
    (None, "&w.others", "read_list", "&List<i32>"),
    (None, "&ls[1]", "read_list", "&List<i32>"),
    (None, "&ls[j]", "read_list", "&List<i32>"),
    (None, "&arr[1]", "read_list", "&List<i32>"),
    (None, "&arr[j]", "read_list", "&List<i32>"),
    (None, "&t.1", "read_list", "&List<i32>"),
    (None, "&w", "read_world", "&World"),
    (None, "&ls", "read_lists", "&List<List<i32>>"),
    (None, "&arr", "read_array", "&[2]List<i32>"),
    (None, "&t", "read_tuple", "&(List<i32>, List<i32>)"),
    (None, "&rc", "read_rc", "&Rc<List<i32>>"),
    (None, "&rc2", "read_rc", "&Rc<List<i32>>"),
    (None, "&bx", "read_box", "&Box<List<i32>>"),
    (None, "&P[0..N]", "read_slice", "&[]i32"),
    (None, "&ys[0..N]", "read_slice", "&[]i32"),
    ("let sl = P[0..N]", "&sl", "read_slice", "&[]i32"),
    ("let look = Look(&P)", "&look", "read_look", "&Look"),
    ("let look = Look(&ys)", "&look", "read_look", "&Look"),
    ("let q = &P", "q", "read_list", "&List<i32>"),
]

# How the written place is looped over or handed on: `P` is it, `S` what the writer uses.
SUBJECTS = [
    (None, "P"),
    ("let r = &mut P", "r"),
]

# The writers: (whether it declares a helper, the statements). In the statements `S` is the
# subject, `ARG` the reader's argument and `READER` its function; in a helper, `RT` is the
# reader's parameter type.
WRITERS = [
    ("loop", False,
     "parallel for &mut x in S {\n    let mut s = 0\n    READER(ARG, &mut s)\n    x += s\n}"),
    ("loop_over_slice", False,
     "parallel for &mut x in S[0..N] {\n    let mut s = 0\n    READER(ARG, &mut s)\n    x += s\n}"),
    ("block", False,
     "let mut n = 0\nparallel {\n    bump_all(&mut S)\n    READER(ARG, &mut n)\n}"),
    ("block_over_slice", False,
     "let mut n = 0\nparallel {\n    bump_slice(&mut S[0..N])\n    READER(ARG, &mut n)\n}"),
    ("loop_in_function", True,
     "fn HELPER(a: &mut List<i32>, b: RT) lends a {\n    parallel for &mut x in a {\n"
     "        let mut s = 0\n        READER(b, &mut s)\n        x += s\n    }\n}"),
    ("block_in_function", True,
     "fn HELPER(a: &mut List<i32>, b: RT) lends a {\n    let mut n = 0\n    parallel {\n"
     "        bump_all(a)\n        READER(b, &mut n)\n    }\n}"),
]


def indent(text, by="    "):
    return "\n".join(by + line if line else line for line in text.splitlines())


def gen_query_call(rng, out):
    """One call of a query case, writing its answer to `out`."""
    kind = rng.choice(["query"] * 6 + ["read", "write", "grow"])
    part = rng.choice(["Left", "Right"])
    if kind == "read":
        return f"read_list(st.part<{part}>().items(), &mut {out})"
    if kind == "write":
        return f"bump_all(st.part<{part}>().items_mut())"
    if kind == "grow":
        return f"grow(st.part<{part}>().items_mut())"
    parts = rng.choice([["Left"], ["Right"], ["Left", "Right"], ["Right", "Left"]])
    asked = ", ".join(rng.choice(["&", "&", "&mut "]) + p for p in parts)
    return f"run(st.query<{asked}>(), &mut {out})"


def gen_query_case(rng, k):
    """A `parallel` block of two calls on one store, or on two."""
    first = gen_query_call(rng, "a")
    second = gen_query_call(rng, "b")
    lines = [f"fn case_{k}() {{", "    let mut st = Store()", "    let mut a = 0",
             "    let mut b = 0", "    parallel {", f"        {first}", f"        {second}",
             "    }", "}"]
    return lines, f"query: {first} beside {second}"


# What is given of a thread-local static: (statements before, the argument).
LENT = [
    (None, "&MINE"),
    ("let q = &MINE", "q"),
    (None, "&PAIR.items"),
    (None, "part_of(&PAIR)"),
    ("let q = part_of(&PAIR)", "q"),
    ("let look = Look(&MINE)", "look.of()"),
    ("let refs = [&MINE, &PAIR.items]", "refs[1]"),
    ("let copy = MINE.clone()", "&copy"),
]

# How it is given: `ARG` is it.
GIVEN = [
    "parallel {\n    grow_mine()\n    read_list(ARG, &mut n)\n}",
    "parallel {\n    read_list(ARG, &mut n)\n    grow_mine()\n}",
    "read_there(ARG, &mut n)",
    "read_through(ARG, &mut n)",
    "let f = fn() {\n    let mut s = 0\n    read_list(ARG, &mut s)\n}\nparallel {\n    f()\n    grow_mine()\n}",
    "parallel for i in 0..64 {\n    if i == 0 {\n        grow_mine()\n    }\n    let mut s = 0\n    read_list(ARG, &mut s)\n}",
]


def gen_thread_local_case(rng, k):
    """What a thread-local static holds, given to another thread."""
    make, arg = rng.choice(LENT)
    given = rng.choice(GIVEN).replace("ARG", arg)
    body = ["grow_mine()", "let mut n = 0"] + ([make] if make else []) + given.splitlines()
    lines = [f"fn case_{k}() kills MINE@items, PAIR.items@items {{"] + indent("\n".join(body)).splitlines() + ["}"]
    return lines, f"thread-local: {make + '; ' if make else ''}{' '.join(given.split())}"


def gen_twice_case(rng, k):
    """Two elements that may be one `&mut`, a pass writing through each."""
    second = rng.choice(["r", "r", "s"])
    kind = rng.choice(["list", "array", "aims", "tuple"])
    made = {
        "list": ["let mut refs = List<&mut List<i32>>()", "refs.push(r)", f"refs.push({second})"],
        "array": [f"let mut refs = [r, {second}]"],
        "aims": ["let mut refs = List<Aim>()", "refs.push(Aim{ at: r })",
                 f"refs.push(Aim{{ at: {second} }})"],
        "tuple": [f"let mut refs = [(r, 1), ({second}, 2)]"],
    }[kind]
    each = {"aims": "x.at", "tuple": "x.0"}.get(kind, "x")
    at = {"aims": "refs[i].at", "tuple": "refs[i].0"}.get(kind, "refs[i]")
    use = rng.choice([
        f"parallel for &mut x in refs {{\n    bump_all({each})\n}}",
        f"parallel for &mut x in refs[..] {{\n    bump_all({each})\n}}",
        f"parallel for i in 0..2 {{\n    bump_all({at})\n}}",
        f"parallel {{\n    bump_all({at.replace('[i]', '[0]')})\n    bump_all({at.replace('[i]', '[1]')})\n}}",
    ])
    body = ["let mut a = filled()", "let mut b = filled()", "let r = &mut a", "let s = &mut b",
            "s[0] = 1"] + made + use.splitlines()
    lines = [f"fn case_{k}() {{"] + indent("\n".join(body)).splitlines() + ["}"]
    return lines, f"twice: {kind} of r and {second}, {' '.join(use.split())}"


def gen_early_case(rng, k):
    """A pass that ends early, whose others are to run all the same."""
    end = rng.choice(["return", "continue", "continue", "break"])
    inner = rng.random() < 0.6 or end == "break"
    if inner:
        work = f"for j in 0..4 {{\n    let x = some_of(i + j) or {end}\n    ADD\n}}"
    else:
        work = f"let x = some_of(i) or {end}\nADD"
    par = work.replace("ADD", "n.add(x)")
    seq = work.replace("ADD", "m += x")
    body = ["let n = Atomic<i32>(0)", "parallel for i in 0..1000 {"] + indent(par).splitlines() + \
        ["}", "let mut m = 0", "for i in 0..1000 {"] + indent(seq).splitlines() + \
        ["}", "if n.load() != m {", "    println!(\"{} is not {}\", n.load(), m)", "    Process::exit(3)", "}"]
    lines = [f"fn case_{k}() {{"] + indent("\n".join(body)).splitlines() + ["}"]
    return lines, f"early: or {end}{' in a loop' if inner else ''}"


# What an `into` gathers in: its type, what it starts as, what a pass adds of the number `v`, and what
# is compared with the plain loop's.
GATHERED = [
    ("List<i32>", "filled()", "G.push(v)", "G == H"),
    ("List<String>", "List<String>()", 'G.push(format!("a text that is no short one {}", v))', "G == H"),
    ("List<List<i32>>", "List<List<i32>>()", "G.push(List<i32>([v, v + 1]))", "G == H"),
    ("Deque<i32>", "Deque<i32>()", "G.push_back(v)", "G.len() == H.len() && (G.pop_front() or -1) == (H.pop_front() or -1)"),
    ("String", 'String::from("s")', 'G.push_str(format!("{},", v).as_str())', "G == H"),
    ("HashSet<i32>", "HashSet<i32>()", "G.insert(v % 9)", "G.len() == H.len()"),
    ("HashMap<i32, List<i32>>", "HashMap<i32, List<i32>>()",
     "G.get_or_insert(v % 5, List<i32>()).push(v)",
     "G.get_or_insert(3, List<i32>()).clone() == H.get_or_insert(3, List<i32>()).clone()"),
    ("Gathered", "Gathered{}", "G.add(v)", "G.sum == H.sum && G.all == H.all"),
]
# What a pass adds instead, which may be a view of something that ends, or of what is written.
GATHERED_VIEWS = [
    ("List<&List<i32>>", "G.push(&l)"),
    ("List<&List<i32>>", "let mine = filled()\nG.push(&mine)"),
    ("List<&List<i32>>", "G.push(&w.items)"),
    ("List<&mut List<i32>>", "G.push(&mut l)"),
    ("List<&mut List<i32>>", "G.push(&mut w.items)"),
]


def gen_into_case(rng, k):
    """A loop whose passes gather into one thing, compared with a plain loop's."""
    most = rng.choice(["", "", "(1)", "(3)", "(l.len())"])
    head = rng.choice(["i in 0..90", "i in 0..0", "i in 0..1", "i, &e in l.indexed()", "&e in l",
                       "&mut e in l", "&mut e in w.items", "i, &mut e in l[..].indexed()"])
    v = "i as i32" if "i in" in head else "e"
    if rng.random() < 0.25:
        of, add = rng.choice(GATHERED_VIEWS)
        body = ["let mut w = World{ items: filled(), others: filled() }", "let mut l = filled()",
                f"let mut g = {of}()", f"parallel{most} for {head} into g {{"]
        body += indent(add.replace("G", "g")).splitlines() + ["}", "let mut n = 0"]
        body += rng.choice([[], ["l.push(1)"], ["w.items.push(1)"]])
        body += ["for &x in g {", "    let mut m = 0", "    read_list(x, &mut m)", "    n += m", "}",
                 "println!(\"{}\", n)"]
        lines = [f"fn case_{k}() {{"] + indent("\n".join(body)).splitlines() + ["}"]
        return lines, f"into: views, {of}, parallel{most} for {head}, {' '.join(add.split())}"
    of, start, add, same = rng.choice(GATHERED)
    where = rng.choice(["g", "g", "g", "l", "w.others"]) if of == "List<i32>" else "g"
    name = "gathers" if where == "w.others" else where
    extra = rng.choice([""] * 6 + [
        "if v % 7 == 3 {\n    continue\n}\n",
        "let mut n = 0\nread_list(&w.others, &mut n)\n",
        "let mut n = 0\nread_list(&l, &mut n)\n",
        "let mut n = 0\nread_list(&w.items, &mut n)\n",
        "w.others.push(1)\n",
        "let mut in_it = List<i32>()\nparallel for j in 0..3 into in_it {\n    in_it.push(j)\n}\n",
    ])
    step = "e += 1\n" if "&mut" in head else ""
    made = ["let mut w = World{ items: filled(), others: filled() }", "let mut l = filled()"]

    def loop(parallel, into):
        text = f"{step}let v = {v}\n{extra}{add}".replace("G", into)
        if not parallel:
            text = text.replace("parallel for j in 0..3 into in_it", "for j in 0..3")
        word = f"parallel{most} for {head} into {into}" if parallel else f"for {head}"
        return [f"{word} {{"] + indent(text).splitlines() + ["}"]

    both = []
    for parallel, mine in ((True, "first"), (False, "second")):
        body = list(made)
        target = name
        if where == "g":
            body.append(f"let mut g = {start}")
        elif where == "w.others":
            body.append("let gathers = &mut w.others")
        body += loop(parallel, target)
        body.append(f"return {'g' if where == 'g' else 'move(l)' if where == 'l' else 'gathers.clone()'}"
                    .replace("move(l)", "l"))
        both += [f"fn {mine}_{k}() -> {of} {{"] + indent("\n".join(body)).splitlines() + ["}", ""]
    test = same.replace("G", "g").replace("H", "h")
    body = [f"let mut g = first_{k}()", f"let mut h = second_{k}()", f"if !({test}) {{",
            "    println!(\"not what a plain loop gives\")", "    Process::exit(3)", "}"]
    both += [f"fn case_{k}() {{"] + indent("\n".join(body)).splitlines() + ["}"]
    return both, f"into: {of} in {where}, parallel{most} for {head}; {' '.join(extra.split())}"


def gen_case(rng, k):
    """One case: the helper it declares, if any, then `fn case_k()`; and what it is."""
    kind = rng.random()
    if kind < 0.1:
        return gen_thread_local_case(rng, k)
    if kind < 0.2:
        return gen_twice_case(rng, k)
    if kind < 0.3:
        return gen_early_case(rng, k)
    if kind < 0.45:
        return gen_into_case(rng, k)
    if kind < 0.6:
        return gen_query_case(rng, k)
    place, opener = rng.choice(WRITTEN)
    make, arg, reader, rt = rng.choice(READ)
    let_subject, subject = rng.choice(SUBJECTS)
    name, helper, text = rng.choice(WRITERS)
    arg = arg.replace("P", place)
    helper_name = f"writer_{k}"
    lines = []
    if helper:
        lines += text.replace("HELPER", helper_name).replace("READER", reader).replace("RT", rt) \
            .splitlines()
        lines.append("")
    body = []
    if make:
        body.append(make.replace("P", place))
    if let_subject:
        body.append(let_subject.replace("P", place))
    use = subject.replace("P", place)
    if helper:
        mut_arg = use if let_subject else f"&mut {use}"
        body.append(f"{helper_name}({mut_arg}, {arg})")
    else:
        stmt = text.replace("READER", reader).replace("ARG", arg)
        # A `&mut` held in a local is the subject itself, not lent again.
        stmt = stmt.replace("&mut S", "S" if let_subject else "&mut S").replace("S", use)
        body += stmt.splitlines()
    inner = indent("\n".join(body))
    if opener:
        inner = indent(opener) + "\n" + indent(inner) + "\n    }"
    lines += [f"fn case_{k}() {{", PLACES, inner, "}"]
    what = f"{name}: writes {place}{' in ' + opener if opener else ''}" \
        f"{' through ' + let_subject.replace('P', place) if let_subject else ''}, " \
        f"reads {arg}{' made by ' + make.replace('P', place) if make else ''}"
    return lines, what


def program(cases):
    """A whole program: the prelude, the cases, and a `main` that runs the one named."""
    out = [PRELUDE]
    for _, (lines, _) in cases:
        out.append("\n".join(lines) + "\n")
    main = ["on start() {", "    let args = Process::args()", "    if args.len() < 2 {", "        return",
            "    }", "    let which = args[1].as_str()"]
    for k, _ in cases:
        main += [f"    if which == \"{k}\" {{", f"        case_{k}()", "    }"]
    main.append("}")
    out.append("\n".join(main) + "\n")
    return "\n".join(out)


def write_project(path, cases):
    """Write the batch to `path`; each case's first line (its helper's, if it has one)."""
    if path.exists():
        shutil.rmtree(path)
    (path / "src").mkdir(parents=True)
    (path / "dazzle.toml").write_text(MANIFEST)
    text = program(cases)
    (path / "src" / "main.dz").write_text(text, encoding="utf-8")
    starts = {}
    for n, line in enumerate(text.splitlines(), 1):
        m = re.match(r"fn (?:case|writer|first|second)_(\d+)\(", line)
        if m and int(m.group(1)) not in starts:
            starts[int(m.group(1))] = n
        if line.startswith("on start()"):
            starts[MAIN] = n
    return starts


def case_of(line, starts):
    """Which case a line of the batch is in, or None for the prelude and `main`."""
    found = None
    for k, start in sorted(starts.items(), key=lambda kv: kv[1]):
        if start <= line:
            found = k
    return found


def dz(args, cwd, env_extra=None, timeout=900):
    env = dict(os.environ)
    env.update(env_extra or {})
    return subprocess.run([str(DZ)] + args, cwd=cwd, env=env, capture_output=True, text=True,
                          timeout=timeout)


def check(path, starts):
    """Each case's error codes, from `dz check`."""
    r = dz(["check", "--format=json", "."], path)
    report = json.loads(r.stdout)
    errors = {k: set() for k in starts if k != MAIN}
    stray = []
    for d in report["diagnostics"]:
        if d["severity"] != "error":
            continue
        k = case_of(d["line"], starts)
        if k is None or k == MAIN:
            stray.append(d)
        else:
            errors[k].add(d["code"])
    if stray:
        sys.exit("fuzz_parallel: the prelude or main does not check:\n"
                 + "\n".join(f"  {d['code']} line {d['line']}: {d['message']}" for d in stray))
    return errors


def build(path, cc, regions, allow=None):
    """Build the batch under ThreadSanitizer; the executable, or the build's output."""
    env = {"DZ_CC": cc, "DZ_CFLAGS": SANITIZE, "DZ_REGIONS": regions}
    if allow:
        env["DZ_FUZZ_ALLOW"] = ",".join(sorted(allow))
    r = dz(["build", "."], path, env)
    if r.returncode != 0:
        return None, r.stdout + r.stderr
    return path / "build" / "c" / "bin" / "fuzz", ""


def run_case(exe, k):
    """Run one case: `race`, `report`, `panic`, `crash`, `timeout` or `clean`, and the line."""
    env = dict(os.environ, TSAN_OPTIONS="halt_on_error=1 exitcode=66 second_deadlock_stack=1")
    try:
        r = subprocess.run([str(exe), str(k)], env=env, capture_output=True, text=True,
                           encoding="utf-8", errors="replace", timeout=120)
    except subprocess.TimeoutExpired:
        return "timeout", ""
    err = r.stderr
    if "WARNING: ThreadSanitizer: data race" in err:
        line = next((l for l in err.splitlines() if "main.dz:" in l), "data race")
        return "race", line.strip()
    if "ThreadSanitizer" in err:
        return "report", next(l for l in err.splitlines() if "ThreadSanitizer" in l).strip()
    if r.returncode == 0:
        return "clean", ""
    if "panic:" in err:
        return "panic", next(l for l in err.splitlines() if "panic:" in l).strip()
    return "crash", f"exit {r.returncode}"


def standalone(k, case):
    """One case as a program of its own, for a finding."""
    return program([(k, case)])


def main():
    global DZ
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--cases", type=int, default=120)
    ap.add_argument("--batch", type=int, default=60, help="cases per program built")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--cc", default="clang")
    ap.add_argument("--regions", default="1", help="DZ_REGIONS: 1 for scope regions, 0 for none")
    ap.add_argument("--jobs", type=int, default=max(1, (os.cpu_count() or 4) // 4),
                    help="cases run at once; each starts a worker per core")
    ap.add_argument("--refused", action="store_true",
                    help="also build the refused cases anyway, to see which race when run")
    ap.add_argument("--dz", default=str(ROOT / "target" / "debug" / "dz"),
                    help="a debug build of dz, which reads DZ_FUZZ_ALLOW")
    ap.add_argument("--work", type=os.path.abspath, default=str(WORK),
                    help="where the batches are built and the findings written")
    args = ap.parse_args()
    DZ = Path(args.dz)
    if not DZ.exists():
        sys.exit(f"fuzz_parallel: no {DZ}; run `cargo build -p dz` first")

    rng = random.Random(args.seed)
    work = Path(args.work)
    findings = work / "findings"
    if findings.exists():
        shutil.rmtree(findings)
    findings.mkdir(parents=True)

    tally = {"accepted": {}, "refused": {}, "other": {}}
    other_codes = {}
    refused_codes = {}
    failed_builds = 0
    holes = []

    def save(kind, k, case, note):
        f = findings / f"{kind}-{args.seed}-{k}.dz"
        f.write_text(f"// {kind}: {note}\n// {case[1]}\n" + standalone(k, case), encoding="utf-8")
        return f

    for first in range(0, args.cases, args.batch):
        cases = [(k, gen_case(rng, k)) for k in range(first, min(first + args.batch, args.cases))]
        by_k = dict(cases)
        path = work / "batch"
        # The ownership checks run only on a program that type-checks (spec §17.2), and some
        # of §22's checks are the type checker's (DZ0433 for a loop's own subject), so any
        # refused case is taken out and the rest checked again, until none is refused: only
        # then has every check run on what is left.
        live = cases
        refused_errors = {}
        while True:
            errors = check(path, write_project(path, live))
            bad = {k: e for k, e in errors.items() if e}
            for k, e in bad.items():
                if e <= CHECKS:
                    refused_errors[k] = e
                    continue
                tally["other"][k] = e
                for c in e - CHECKS:
                    other_codes[c] = other_codes.get(c, 0) + 1
                    if other_codes[c] <= 3:
                        save("generator", k, by_k[k], ", ".join(sorted(e)))
            if not bad:
                break
            live = [(k, case) for k, case in live if k not in bad]
        accepted = [k for k, _ in live]
        refused = sorted(refused_errors)
        errors = refused_errors
        for k in refused:
            for c in errors[k]:
                refused_codes[c] = refused_codes.get(c, 0) + 1

        runs = [("accepted", accepted, None)]
        if args.refused:
            # The type checker's own refusal stops the build before anything is emitted.
            buildable = [k for k in refused if "DZ0433" not in errors[k]]
            runs.append(("refused", buildable, CHECKS))
        for label, ks, allow in runs:
            if not ks:
                continue
            part = [(k, by_k[k]) for k in ks]
            write_project(path, part)
            exe, out = build(path, args.cc, args.regions, allow)
            if exe is None:
                failed_builds += 1
                f = findings / f"build-{args.seed}-{first}-{label}.txt"
                f.write_text(out)
                print(f"build failed ({label}, batch from {first}): {f}")
                if label == "accepted":
                    holes.append(f)
                continue
            with ThreadPoolExecutor(args.jobs) as pool:
                results = list(pool.map(lambda k: (k, run_case(exe, k)), ks))
            for k, (outcome, line) in results:
                tally[label][k] = outcome
                if label == "accepted" and outcome in ("race", "report", "crash", "timeout"):
                    holes.append(save("hole", k, by_k[k], line or outcome))
                if label == "refused" and outcome == "clean" and \
                        sum(1 for o in tally["refused"].values() if o == "clean") <= 20:
                    save("clean-refusal", k, by_k[k], ", ".join(sorted(errors[k])))
        done = min(first + args.batch, args.cases)
        print(f"{done}/{args.cases} cases", flush=True)

    def count(label, outcome):
        return sum(1 for o in tally[label].values() if o == outcome)

    print()
    print(f"seed {args.seed}, {args.cases} cases, {args.cc}, regions {args.regions}")
    n = len(tally["accepted"])
    print(f"accepted: {n}  clean {count('accepted', 'clean')}, raced {count('accepted', 'race')}, "
          f"other reports {count('accepted', 'report')}, panicked {count('accepted', 'panic')}, "
          f"crashed {count('accepted', 'crash')}, timed out {count('accepted', 'timeout')}")
    n = sum(1 for k in refused_codes)
    print("refused by the checks: " + ", ".join(f"{c} x{n}" for c, n in sorted(refused_codes.items())))
    if args.refused:
        print(f"  built anyway: raced {count('refused', 'race')}, ran clean {count('refused', 'clean')}"
              " (a race is seen only when it happens, so a clean run is not proof)")
    if tally["other"]:
        print(f"refused for another reason (the generator's to avoid): {len(tally['other'])}  "
              + ", ".join(f"{c} x{n}" for c, n in sorted(other_codes.items())))
    if failed_builds:
        print(f"builds that failed: {failed_builds}")
    print(f"findings: {findings}")
    # A generator that falls behind the language has its cases refused before any check
    # sees them, and finds nothing: half of one fuzzer's did, unnoticed (2026-11-28).
    if len(tally["other"]) > args.cases // 50:
        print(f"fuzz_parallel: {len(tally['other'])} of {args.cases} cases are the generator's "
              "mistakes; see the `generator-*` findings")
        return 1
    if holes:
        print("HOLES:")
        for h in holes:
            print(f"  {h}")
        return 1
    return 0


DZ = None
# The key `write_project` gives `main`'s first line, after every case's.
MAIN = -1

if __name__ == "__main__":
    sys.exit(main())
