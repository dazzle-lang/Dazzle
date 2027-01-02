#!/usr/bin/env python3
"""Random operations on the standard library, held to a model in Python, on every C compiler.

`fuzz_mix.py` compares the compilers with each other. Here what is right is known: a case makes a
container, a text, numbers or vectors, does things to them at random, and prints what it sees after
each; Python does the same to its own `list`, `dict`, `str`, `int`, `float` and matrices, and says
what every line should be. Three more things are checked:

- **each value made is dropped once.** `Loud` counts those alive, and the count ends every line, so a
  value dropped twice, never, or late shows at the operation that did it.
- **a limit panics**, at the line of the program that passed it, and nowhere else.
- **AddressSanitizer finds nothing**, and `--track-memory` no leak.

    cargo build --release -p dz
    python3 tools/fuzz_std.py --count=100                    # a few minutes
    python3 tools/fuzz_std.py --seed=41 --print              # one program, as it is run
    python3 tools/fuzz_std.py --count=50 --only=list,text    # those kinds of case alone
    python3 tools/fuzz_std.py --count=50 --on=asan,gcc       # on those compilers, every program

A program runs on TCC, and on one of the others in turn, AddressSanitizer first (`--all`: on every
one). `--release` has gcc and cl optimise, which takes them twenty times as long. What fails is
written to `target/fuzz_std/findings/<seed>/`, with the operation, what it printed and what it should
have.

The model's numbers are Python's: `repr` and `%` for floats, which are correctly rounded as Dazzle's
are, and `f64` for vectors, quaternions and matrices, which are `f32` in Dazzle. Those are compared
within `TOLERANCE` of the size of what went in; `sin` and its like are the C library's.
"""
import argparse
import ctypes
import fractions
import math
import os
import random
import re
import shutil
import struct
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from fuzz_mix import CONFIGS, EXE, environment, run

ROOT = Path(__file__).resolve().parent.parent
MANIFEST = '[module]\nname    = "fuzz"\nsources = ["src/**/*.dz"]\n\n[dependencies]\nstd = { open = true }\n'

PRELUDE = r"""static LIVE: Atomic<i32> = Atomic<i32>(0)

/// What the containers hold: made from a number, and saying which, or less than 0 for a default or
/// for a value that is not what was made.
trait Elem {
    fn make(n: i32) -> Self
    fn n(&self) -> i32
}

fn mk<T: Elem>(n: i32) -> T {
    return T::make(n)
}

impl Elem for i32 {
    fn make(n: i32) -> i32 {
        return n
    }

    fn n(&self) -> i32 {
        return self
    }
}

impl Elem for u8 {
    fn make(n: i32) -> u8 {
        return n as u8
    }

    fn n(&self) -> i32 {
        return self as i32
    }
}

/// Text on either side of what a `String` keeps inside itself, some of it outside ASCII.
fn text_of(n: i32) -> String {
    let mut s = format!("{:04}", n)
    s.push_str(switch n % 4 {
        case 0 { "" }
        case 1 { "é€𝄞" }
        case 2 { "-just15!ok." }
        default { "-a text too long to be kept inside" }
    })
    return s
}

impl Elem for String {
    fn make(n: i32) -> String {
        return text_of(n)
    }

    fn n(&self) -> i32 {
        if self.is_empty() {
            return -1
        }
        let n = self.cut_bytes(0, 4).parse_i64() or return -2
        return if self == text_of(n as i32) { n as i32 } else { -3 }
    }
}

impl Elem for Box<i32> {
    fn make(n: i32) -> Box<i32> {
        return Box<i32>(n)
    }

    fn n(&self) -> i32 {
        return self or -1
    }
}

/// Counted: each one made is dropped once.
struct Loud {
    pub id:   i32 = 777
    pub text: String
}

impl Drop for Loud {
    fn drop(&mut self) {
        if id == 777 {
            return
        }
        if id < 0 {
            print!("!twice ")
        }
        id = -4
        LIVE.store(LIVE.load() - 1)
    }
}

impl Clone for Loud {
    fn clone(&mut self, other: &Self) {
        id = other.id
        text = other.text.clone()
        if id != 777 {
            LIVE.store(LIVE.load() + 1)
        }
    }
}

impl Eq for Loud {
    fn eq(&self, rhs: &Self) -> bool {
        return id == rhs.id
    }
}

impl Ord for Loud {
    fn cmp(&self, rhs: &Self) -> Ordering {
        return self.n().cmp(&rhs.n())
    }
}

impl Hash for Loud {
    fn hash(&self) -> u64 {
        return id.hash()
    }
}

impl Elem for Loud {
    fn make(n: i32) -> Loud {
        LIVE.store(LIVE.load() + 1)
        return Loud{ id: n, text: text_of(n) }
    }

    fn n(&self) -> i32 {
        return if id == 777 { -1 } else if text == text_of(id) { id } else { -3 }
    }
}

/// Plain, and past every size a container treats as small.
struct Wide {
    pub at: [9]i64 = [-1, 0, 0, 0, 0, 0, 0, 0, -1]
}

impl Eq for Wide {
    fn eq(&self, rhs: &Self) -> bool {
        return at == rhs.at
    }
}

impl Ord for Wide {
    fn cmp(&self, rhs: &Self) -> Ordering {
        return at[0].cmp(&rhs.at[0])
    }
}

impl Hash for Wide {
    fn hash(&self) -> u64 {
        return at[0].hash()
    }
}

impl Elem for Wide {
    fn make(n: i32) -> Wide {
        let v = n as i64
        return Wide{ at: [v, 1, 2, 3, 4, 5, 6, 7, v] }
    }

    fn n(&self) -> i32 {
        return if at[0] == at[8] { at[0] as i32 } else { -3 }
    }
}

/// Owning twice over, beside something plain.
struct Pair {
    pub a: Loud
    pub b: String
    pub c: u8 = 0
}

impl Clone for Pair {
    fn clone(&mut self, other: &Self) {
        a = other.a.clone()
        b = other.b.clone()
        c = other.c
    }
}

impl Eq for Pair {
    fn eq(&self, rhs: &Self) -> bool {
        return a == rhs.a && b == rhs.b
    }
}

impl Ord for Pair {
    fn cmp(&self, rhs: &Self) -> Ordering {
        return b.cmp(&rhs.b)
    }
}

impl Hash for Pair {
    fn hash(&self) -> u64 {
        return hash_combine(a.hash(), b.hash())
    }
}

impl Elem for Pair {
    fn make(n: i32) -> Pair {
        return Pair{ a: mk<Loud>(n), b: text_of(n), c: 9 }
    }

    fn n(&self) -> i32 {
        return if a.n() == b.n() { a.n() } else { -3 }
    }
}

impl Elem for List<i32> {
    fn make(n: i32) -> List<i32> {
        let mut xs = List<i32>()
        for _ in 0..n % 3 + 1 {
            xs.push(n)
        }
        return xs
    }

    fn n(&self) -> i32 {
        if self.is_empty() {
            return -1
        }
        return if self.len() as i32 == self[0] % 3 + 1 { self[0] } else { -3 }
    }
}

/// The end of an operation's line: how many are alive.
fn end() {
    println!("|{}", LIVE.load())
}

fn say<T: Elem>(v: T?) {
    if let &x = v {
        print!("{} ", x.n())
    } else {
        print!("none ")
    }
}

fn say_ref<T: Elem>(v: (&T)?) {
    if let x = v {
        print!("{} ", x.n())
    } else {
        print!("none ")
    }
}

fn say_slice<T: Elem>(xs: &[]T) {
    for &x in xs {
        print!("{} ", x.n())
    }
}

fn say_opt_slice<T: Elem>(xs: (&[]T)?) {
    if let s = xs {
        say_slice(s)
    } else {
        print!("none ")
    }
}

fn say_sorted(xs: List<i32>) {
    let mut ys = xs
    ys.sort()
    say_slice(ys.as_slice())
}

/// Every element, by one of the ways there are.
fn walk<T: Elem>(xs: &List<T>, how: i32) {
    switch how {
        case 0 {
            for &x in xs {
                print!("{} ", x.n())
            }
        }
        case 1 {
            for i in 0..xs.len() {
                print!("{} ", xs[i].n())
            }
        }
        case 2 { say_slice(xs.as_slice()) }
        case 3 {
            let mut at: usize = 0
            for i, &x in xs.indexed() {
                print!("{} ", if i == at { x.n() } else { -9 })
                at += 1
            }
        }
        case 4 { say_opt_slice(xs.slice(0, xs.len())) }
        case 5 { say_slice(xs[..]) }
        default {
            for n in xs.map(fn(x) { return x.n() }) {
                print!("{} ", n)
            }
        }
    }
}

/// Text on one line of ASCII: what is not printable is its number, in `<` and `>`.
fn say_text(s: &str) {
    let mut n: usize = 0
    for c in s {
        let cp = c as u32
        if cp > ' ' as u32 && cp < 127 && c != '<' {
            print!("{}", c)
        } else {
            print!("<{:x}>", cp)
        }
        n += 1
    }
    print!("{} ", if n == s.len() { ";" } else { "!length" })
}

fn say_opt_text(s: (&str)?) {
    if let t = s {
        say_text(t)
    } else {
        print!("none ")
    }
}

fn say_opt_char(c: char?) {
    if let x = c {
        print!("{:x} ", x as u32)
    } else {
        print!("none ")
    }
}

fn say_opt_at(i: usize?) {
    if let x = i {
        print!("{} ", x)
    } else {
        print!("none ")
    }
}

/// One that owns others, and knows whose it is.
struct Node {
    pub v:    Loud
    pub kids: List<Rc<Node>>
    pub up:   Weak<Node>
}

fn sum_of(n: &Node) -> i32 {
    let mut all = n.v.n()
    for &one in n.kids {
        if let &x = one {
            all += sum_of(&x)
        }
    }
    return all
}

fn bytes_of(n: i32, k: i32) -> List<u8> {
    let mut xs = List<u8>()
    for i in 0..n {
        xs.push(((i * k + i / 7) & 255) as u8)
    }
    return xs
}

fn say_bytes(xs: &[]u8) {
    let mut h: u32 = 0
    for x in xs {
        h = h.wrapping_mul(31).wrapping_add(x as u32)
    }
    print!("{}:{} ", xs.len, h)
}

fn say_bytes_of(p: &Path) {
    let xs = File::read_bytes(p) or {
        ignore
        print!("none ")
        return
    }
    say_bytes(xs.as_slice())
}

/// A file's bytes, and how long a text it is.
fn say_file(p: &Path) {
    say_bytes_of(p)
    let s = File::read_text(p) or { e ->
        print!("{} ", if e.code == IoError::InvalidData as u32 { "bad" } else { "none" })
        return
    }
    print!("{} ", s.byte_len())
}

fn append(p: &Path, n: i32, k: i32) -> bool {
    let mut f = File::open(p, .Append) or { ignore; return false }
    // In two halves, the second of which goes after the first.
    let xs = bytes_of(n, k)
    f.write(xs[..xs.len() / 2]) or { ignore; return false }
    f.write(xs[xs.len() / 2..]) or { ignore; return false }
    return true
}

fn read_some(f: &mut File, n: i32) !-> void {
    let mut xs = List<u8>()
    xs.resize(n as usize)
    let got = f.read(xs.as_mut_slice()) or return
    say_bytes(xs[..got])
}

fn write_some(f: &mut File, n: i32, k: i32) !-> void {
    f.write(bytes_of(n, k).as_slice()) or return
}

/// Takes a folder away, with all it holds.
fn clean(p: &Path) {
    let all = Directory::list(p) or {
        ignore
        return
    }
    for &e in all {
        if e.is_dir() {
            clean(&e)
        } else {
            File::remove(&e) or { ignore }
        }
    }
    Directory::remove(p) or { ignore }
}

fn say_v2(v: Vec2) {
    print!("{} {} ", v.x, v.y)
}

fn say_v3(v: Vec3) {
    print!("{} {} {} ", v.x, v.y, v.z)
}

fn say_v4(v: Vec4) {
    print!("{} {} {} {} ", v.x, v.y, v.z, v.w)
}

/// A rotation: a quaternion and its opposite are the same one.
fn say_q(q: Quat) {
    let largest = [q.x, q.y, q.z, q.w]
    let mut at: usize = 0
    for i in 1..4 {
        if largest[i].abs() > largest[at].abs() + 0.01 {
            at = i
        }
    }
    let s: f32 = if largest[at] < 0 { -1 } else { 1 }
    print!("{} {} {} {} ", q.x * s, q.y * s, q.z * s, q.w * s)
}

fn say_m(m: Mat4) {
    for i in 0..4 {
        say_v4(m.cols[i])
    }
}

"""


class Kind:
    """A type the containers hold: its name, the numbers it is made from, what it can do, and whether
    `Loud` counts it."""

    def __init__(self, name, hi=9999, can="eq ord hash clone", loud=False, default=-1):
        self.name, self.hi, self.can, self.loud, self.default = name, hi, set(can.split()), loud, default

    def mk(self, n):
        return f"mk<{self.name}>({n})"


KINDS = [Kind("i32", default=0), Kind("u8", 255, default=0), Kind("String"), Kind("Box<i32>", can="clone"),
         Kind("Loud", 770, loud=True), Kind("Wide"), Kind("Pair", 770, loud=True),
         Kind("List<i32>", can="eq hash clone")]


class Near:
    """Numbers to be met within a tolerance: `(value, tolerance)` each."""

    def __init__(self, values, tolerance):
        self.values = [(v, tolerance) for v in values]

    def meets(self, said):
        said = said.split()
        return len(said) == len(self.values) and all(close(s, v, t) for s, (v, t) in zip(said, self.values))

    def __str__(self):
        return " ".join(f"{v:.9g}" for v, _ in self.values) + f" within {self.values[0][1] if self.values else 0:.3g}"


def close(said, value, tolerance):
    try:
        x = float(said)
    except ValueError:
        return False
    if math.isnan(value) or math.isinf(value):
        return x == value or math.isnan(x) and math.isnan(value)
    return abs(x - value) <= tolerance or f32(x) == value


class Case:
    """One function of the program: its operations, and what each should print."""

    def __init__(self, r, family):
        self.r, self.family = r, family
        self.head = []
        self.ops = []
        self.panics = False
        self.kept = []
        self.fns = []

    def function(self, takes, gives):
        """A function beside the case, for what takes one that may not be a closure."""
        name = f"keep_{len(self.fns)}_of_CASE"
        self.fns.append(f"fn {name}({takes}) -> bool {{\n    return {gives}\n}}\n\n")
        return name

    def held(self, kind, model):
        """A container's elements, counted at the end of every line."""
        self.kept.append((kind, model))
        return model

    def alive(self):
        n = 0
        for kind, model in self.kept:
            if kind.loud:
                xs = model.values() if isinstance(model, dict) else model
                n += sum(x is not None and x >= 0 for x in xs)
        return n

    def op(self, code, want=""):
        """`code` printed `want`, and what is alive is what the model holds by now."""
        self.ops.append((code, want, self.alive()))

    def panic(self, code):
        """`code` passes a limit: the case ends there."""
        self.ops.append((code, None, 0))
        self.panics = True


def few(r, kind=None):
    """How many: none, one, about what fits without growing, or many."""
    return r.choice([0, 1, 2, 3, r.randrange(2, 20), r.randrange(15, 80)])


def some_n(r, kind, spread):
    return r.randrange(0, min(kind.hi, spread) + 1)


def shown(xs):
    return " ".join(str(x) for x in xs)


def place(r):
    """Which place an index is at: mostly the ends."""
    return r.choice(["first", "last", "any", "any"])


def index(r, n):
    """An index below `n`, the ends more often."""
    return r.choice([0, n - 1, r.randrange(n), r.randrange(n)])


def usz(n):
    """A `usize` past `i32` is written as one."""
    return str(n) if n < 2 ** 31 else f"({n} as usize)"


BIG = [2 ** 31, 2 ** 32, 2 ** 63 - 1, 2 ** 63, 2 ** 64 - 1]


def keep_some(r):
    """A test of a number, in Dazzle and in Python."""
    k, w = r.randrange(2, 6), 0
    w = r.randrange(k)
    return r.choice([
        (f"{{}} % {k} != {w}", lambda n: math.fmod(n, k) != w),
        (f"{{}} % {k} == {w}", lambda n: math.fmod(n, k) == w),
        ("{} < 0", lambda n: n < 0),
        ("{} >= -5", lambda n: True),
    ])


def list_case(r):
    c = Case(r, "list")
    kind = r.choice(KINDS)
    t, spread = kind.name, r.choice([5, 40, 9999])
    xs, ys = c.held(kind, []), c.held(kind, [])
    new = lambda: some_n(r, kind, spread)
    mk = lambda n: kind.mk(n)
    c.head = [f"let mut xs = List<{t}>({r.choice(['', '', '1', '16', '40'])})", f"let mut ys = List<{t}>()"]
    ops = ["push", "push", "pop", "insert", "insert", "remove", "remove", "remove_range", "retain", "append",
           "reverse", "shrink", "swap_remove", "swap", "sort_by", "clear", "truncate", "resize", "reserve",
           "ends", "get", "slice", "set", "take", "replace", "change", "many", "many", "remove_walking", "move",
           "filter", "swap_lists", "mut_slice", "take_all"]
    if "clone" in kind.can:
        ops += ["extend", "insert_slice", "fill", "clone"]
    if "eq" in kind.can:
        ops += ["contains", "index_of", "equal"]
    if "ord" in kind.can:
        ops += ["sort", "sort"]
    if "hash" in kind.can:
        ops += ["hash"]

    def seen():
        c.op(f"walk(&xs, {r.randrange(7)})", shown(xs))

    for _ in range(r.randrange(8, 26)):
        o = r.choice(ops)
        n = len(xs)
        if o == "push":
            v = new()
            xs.append(v)
            c.op(f"xs.push({mk(v)})")
        elif o == "many":
            k, a, b = few(r), r.randrange(1, 50), r.randrange(1, min(kind.hi, spread) + 2)
            xs += [i * a % b for i in range(k)]
            c.op(f"for i in 0..{k} {{ xs.push(mk<{t}>(i * {a} % {b})) }}")
        elif o == "pop":
            v = xs.pop() if xs else "none"
            c.op("say(xs.pop())", str(v))
        elif o == "insert":
            v, i = new(), index(r, n + 1)
            xs.insert(i, v)
            c.op(f"xs.insert_at({i}, {mk(v)})")
        elif o == "remove" and n:
            i = index(r, n)
            v = xs.pop(i)
            c.op(r.choice([f"print!(\"{{}} \", xs.remove_at({i}).n())", f"say<{t}>(xs.remove_at({i}))"]), str(v))
        elif o == "swap_remove" and n:
            i = index(r, n)
            v, xs[i] = xs[i], xs[-1]
            xs.pop()
            c.op(f"say<{t}>(xs.swap_remove_at({i}))", str(v))
        elif o == "remove_range":
            a = r.randrange(n + 1)
            b = r.choice([a, n, r.randrange(a, n + 1)])
            del xs[a:b]
            c.op(f"xs.remove_range({a}, {b})")
        elif o == "retain":
            code, keep = keep_some(r)
            xs[:] = [x for x in xs if keep(x)]
            c.op(f"xs.retain({c.function(f'x: &{t}', code.format('x.n()'))})")
        elif o == "append":
            k = few(r)
            more = [new() for _ in range(min(k, 6))]
            for v in more:
                ys.append(v)
                c.op(f"ys.push({mk(v)})")
            xs += ys
            ys.clear()
            c.op("xs.append(&mut ys)\nprint!(\"{} \", ys.len())", "0")
        elif o == "swap_lists":
            xs[:], ys[:] = ys[:], xs[:]
            c.op("swap(&mut xs, &mut ys)" if r.random() < 0 else
                 "let held = take(&mut xs)\nxs = take(&mut ys)\nys = held\nprint!(\"{} \", ys.len())", str(len(ys)))
        elif o == "take_all":
            ys[:] = xs[:]
            xs.clear()
            c.op("ys = take(&mut xs)\nprint!(\"{} \", xs.len())", "0")
        elif o == "reverse":
            xs.reverse()
            c.op("xs.reverse()")
        elif o == "shrink":
            c.op("xs.shrink_to_fit()\nprint!(\"{} \", xs.capacity() - xs.len())", "0")
        elif o == "swap" and n:
            i, j = index(r, n), index(r, n)
            xs[i], xs[j] = xs[j], xs[i]
            c.op(f"xs.swap({i}, {j})")
        elif o == "sort":
            xs.sort()
            c.op("xs.sort()")
        elif o == "sort_by":
            k = r.randrange(2, 9)
            order = r.choice([("b.n() < a.n()", lambda n: -n),
                              (f"if a.n() % {k} != b.n() % {k} {{ a.n() % {k} < b.n() % {k} }} else {{ a.n() < b.n() }}",
                               lambda n: (math.fmod(n, k), n))])
            xs.sort(key=order[1])
            c.op(f"xs.sort_by(fn(a, b) {{ return {order[0]} }})")
        elif o == "clear":
            xs.clear()
            c.op("xs.clear()")
        elif o == "truncate":
            k = r.randrange(n + 3)
            del xs[k:]
            c.op(f"xs.truncate({k})")
        elif o == "resize":
            k = few(r)
            xs[:] = xs[:k] + [kind.default] * (k - n)
            c.op(f"xs.resize({k})")
        elif o == "reserve":
            k = r.randrange(40)
            c.op(f"xs.reserve({k})\nlet room = xs.capacity()\nprint!(\"{{}} \", room >= xs.len() + {k})", "true")
        elif o == "ends":
            c.op("say_ref(xs.first())\nsay_ref(xs.last())\nprint!(\"{} \", xs.len())",
                 f"{xs[0] if n else 'none'} {xs[-1] if n else 'none'} {n}")
        elif o == "get":
            i = r.choice([index(r, n + 1), n, r.choice(BIG)])
            c.op(f"say_ref(xs.get({usz(i)}))", str(xs[i]) if i < n else "none")
        elif o == "slice":
            a, b = r.randrange(n + 2), r.choice([r.randrange(n + 2), r.choice(BIG)])
            fits = a <= b <= n
            c.op(f"say_opt_slice(xs.slice({a}, {usz(b)}))", shown(xs[a:b]) if fits else "none")
            if fits:
                i, j = r.randrange(b - a + 1), r.randrange(b - a + 2)
                c.op(f"say_opt_slice(xs[{a}..{b}].slice({i}, {j}))",
                     shown(xs[a:b][i:j]) if i <= j <= b - a else "none")
                c.op(f"say_slice(xs[{a}..][..{b - a}])", shown(xs[a:b]))
        elif o == "set" and n:
            i, v = index(r, n), new()
            xs[i] = v
            c.op(r.choice([f"xs[{i}] = {mk(v)}", f"if let &mut x = xs.get_mut({i}) {{ x = {mk(v)} }}"]))
        elif o == "take" and n:
            i = index(r, n)
            v, xs[i] = xs[i], kind.default
            c.op(f"say<{t}>(take(&mut xs[{i}]))", str(v))
        elif o == "replace" and n:
            i, v = index(r, n), new()
            was, xs[i] = xs[i], v
            c.op(f"say<{t}>(replace(&mut xs[{i}], {mk(v)}))", str(was))
        elif o == "change":
            a = r.randrange(9)
            c.op(f"for &mut x in xs {{ if x.n() % 3 == 0 {{ x = {mk(a)} }} }}")
            xs[:] = [a if x % 3 == 0 and x >= 0 else x for x in xs]
            c.ops[-1] = (c.ops[-1][0], "", c.alive())
        elif o == "remove_walking":
            k = r.randrange(2, 5)
            xs[:] = [x for x in xs if x % k != 1]
            c.op(f"let mut i: usize = 0\nwhile i < xs.len() {{\n    if (xs[i].n() + {k}) % {k} == 1 {{\n"
                 "        xs.remove_at(i)\n    } else {\n        i += 1\n    }\n}")
        elif o == "filter":
            code, keep = keep_some(r)
            c.op(f"for &x in xs.filter(fn(x) {{ return {code.format('x.n()')} }}) {{ print!(\"{{}} \", x.n()) }}",
                 shown(x for x in xs if keep(x)))
        elif o == "mut_slice" and n:
            a = r.randrange(n)
            b = r.randrange(a + 1, n + 1)
            i, v = index(r, b - a), new()
            xs[a + i] = v
            c.op(f"let part = &mut xs[{a}..{b}]\npart[{i}] = {mk(v)}\nsay_slice<{t}>(part)", shown(xs[a:b]))
        elif o == "extend":
            a = r.randrange(len(ys) + 1)
            xs += ys[a:]
            c.op(f"xs.extend(ys[{a}..])")
        elif o == "insert_slice":
            i, a = index(r, n + 1), r.randrange(len(ys) + 1)
            xs[i:i] = ys[a:]
            c.op(f"xs.insert_slice_at({i}, ys[{a}..])")
        elif o == "fill":
            v = new()
            xs[:] = [v] * n
            c.op(f"xs.fill({mk(v)})")
        elif o == "clone":
            ys[:] = xs[:]
            c.op(r.choice(["ys = xs.clone()", "let copy = xs.clone()\nys = copy"]))
        elif o in ("contains", "index_of"):
            v = r.choice([new()] + xs[:3] + xs[-2:])
            if v >= 0:
                if o == "contains":
                    c.op(f"print!(\"{{}} \", xs.contains(&{mk(v)}))", str(v in xs).lower())
                else:
                    c.op(f"say_opt_at(xs.index_of(&{mk(v)}))", str(xs.index(v)) if v in xs else "none")
        elif o == "equal":
            c.op("print!(\"{} \", xs == ys)", str(xs == ys).lower())
        elif o == "hash":
            if xs == ys:
                c.op("print!(\"{} \", xs.hash() == ys.hash())", "true")
        else:
            continue
        if r.random() < 0.5:
            seen()
    seen()
    if r.random() < 0.3:
        n = len(xs)
        past = r.choice([n, n + 1, r.choice(BIG)])
        far = usz(past)
        c.panic(r.choice([
            f"print!(\"{{}}\", xs[{far}].n())", f"xs[{far}] = {mk(1)}", f"xs.insert_at({usz(past + 1 if past < 2 ** 64 - 1 else past)}, {mk(1)})",
            f"let _ = xs.remove_at({far})", f"let _ = xs.swap_remove_at({far})", f"xs.swap(0, {far})",
            f"xs.swap({far}, 0)", f"xs.remove_range(0, {usz(max(past, n + 1))})", f"xs.remove_range({far}, 0)" if past else "xs.remove_range(1, 0)",
            f"say_slice(xs[..{usz(max(past, n + 1))}])", f"say_slice(xs[{usz(max(past, n + 1))}..])",
            f"let s = xs.as_slice()\nprint!(\"{{}}\", s[{far}].n())",
            f"xs.reserve({usz(2 ** 64 - 1)})", f"xs.resize({usz(2 ** 63)})",
        ]))
    return c


def deque_case(r):
    c = Case(r, "deque")
    kind = r.choice(KINDS)
    t, spread = kind.name, r.choice([5, 9999])
    xs, ys = c.held(kind, []), c.held(kind, [])
    new = lambda: some_n(r, kind, spread)
    c.head = [f"let mut xs = Deque<{t}>({r.choice(['', '', '1', '5', '16'])})", f"let mut ys = Deque<{t}>()"]
    ops = ["back", "back", "front", "front", "pop_back", "pop_front", "pop_front", "ends", "index", "set", "take",
           "clear", "reserve", "many", "turn", "change", "indexed", "filter", "clone", "move"]
    for _ in range(r.randrange(8, 26)):
        o, n = r.choice(ops), len(xs)
        if o in ("back", "front"):
            v = new()
            xs.insert(n if o == "back" else 0, v)
            c.op(f"xs.push_{o}({kind.mk(v)})")
        elif o in ("pop_back", "pop_front"):
            v = xs.pop(-1 if o == "pop_back" else 0) if n else "none"
            c.op(f"say(xs.{o}())", str(v))
        elif o == "ends":
            c.op("say_ref(xs.front())\nsay_ref(xs.back())\nprint!(\"{} {} \", xs.len(), xs.is_empty())",
                 f"{xs[0] if n else 'none'} {xs[-1] if n else 'none'} {n} {str(n == 0).lower()}")
        elif o == "index" and n:
            i = index(r, n)
            c.op(f"print!(\"{{}} \", xs[{i}].n())", str(xs[i]))
        elif o == "set" and n:
            v = new()
            i, code = r.choice([(index(r, n), None), (0, "front_mut"), (n - 1, "back_mut")])
            xs[i] = v
            c.op(f"if let &mut x = xs.{code}() {{ x = {kind.mk(v)} }}" if code else f"xs[{i}] = {kind.mk(v)}")
        elif o == "take" and n:
            i = index(r, n)
            v, xs[i] = xs[i], kind.default
            c.op(f"say<{t}>(take(&mut xs[{i}]))", str(v))
        elif o == "clear":
            xs.clear()
            c.op("xs.clear()")
        elif o == "reserve":
            k = r.randrange(40)
            c.op(f"xs.reserve({k})\nprint!(\"{{}} \", xs.capacity() >= xs.len() + {k})", "true")
        elif o == "many":
            k, a, b = few(r), r.randrange(1, 50), r.randrange(1, min(kind.hi, spread) + 2)
            side = r.choice(["back", "front"])
            more = [i * a % b for i in range(k)]
            xs[:] = xs + more if side == "back" else more[::-1] + xs
            c.op(f"for i in 0..{k} {{ xs.push_{side}(mk<{t}>(i * {a} % {b})) }}")
        elif o == "turn" and n:
            k = r.randrange(1, 30)
            for _ in range(k):
                xs.append(xs.pop(0))
            c.op(f"for _ in 0..{k} {{\n    let v = xs.pop_front() or unreachable\n    xs.push_back(v)\n}}")
        elif o == "change" and n:
            a = r.randrange(9)
            xs[:] = [a if x % 3 == 0 and x >= 0 else x for x in xs]
            c.op(f"for i in 0..xs.len() {{ if xs[i].n() % 3 == 0 {{ xs[i] = {kind.mk(a)} }} }}")
        elif o == "indexed":
            c.op("for i, &x in xs.indexed() { print!(\"{}:{} \", i, x.n()) }",
                 " ".join(f"{i}:{x}" for i, x in enumerate(xs)))
        elif o == "filter":
            code, keep = keep_some(r)
            c.op(f"for &x in xs.filter(fn(x) {{ return {code.format('x.n()')} }}) {{ print!(\"{{}} \", x.n()) }}",
                 shown(x for x in xs if keep(x)))
        elif o == "clone":
            ys[:] = xs[:]
            c.op("ys = xs.clone()\nprint!(\"{} \", ys.len())", str(n))
        elif o == "move":
            ys[:] = xs[:]
            xs.clear()
            c.op("ys = take(&mut xs)\nprint!(\"{} \", xs.len())", "0")
        else:
            continue
        if r.random() < 0.6:
            w = r.choice(["xs", "xs", "ys"])
            c.op(f"for &x in {w} {{ print!(\"{{}} \", x.n()) }}", shown(xs if w == "xs" else ys))
    if r.random() < 0.2:
        far = usz(r.choice([len(xs), len(xs) + 1, r.choice(BIG)]))
        c.panic(r.choice([f"print!(\"{{}}\", xs[{far}].n())", f"xs[{far}] = {kind.mk(1)}",
                          f"xs.reserve({usz(2 ** 64 - 1)})"]))
    return c


def map_case(r):
    c = Case(r, "map")
    key, val = r.choice([k for k in KINDS if "hash" in k.can]), r.choice(KINDS)
    kt, vt, spread = key.name, val.name, r.choice([6, 60, 9999])
    m, held = {}, []
    c.held(val, m)
    c.kept.append((key, m_keys := KeysOf(m)))
    other = {}
    c.held(val, other)
    c.kept.append((key, KeysOf(other)))
    k_new, v_new = (lambda: some_n(r, key, spread)), (lambda: some_n(r, val, 9999))
    some = lambda: r.choice(list(m)) if m and r.random() < 0.6 else k_new()
    c.head = [f"let mut m = HashMap<{kt}, {vt}>({r.choice(['', '', '1', '7', '30'])})",
              f"let mut o = HashMap<{kt}, {vt}>()"]
    ops = ["insert"] * 5 + ["replace", "replace", "get_or", "get_or", "get", "set", "contains", "remove", "remove",
                            "remove", "retain", "values_mut", "iter_mut", "clear", "reserve", "many", "many", "churn", "clone",
                            "move", "slots", "keys", "values", "take", "remove_walking"]
    if kt == "String":
        ops += ["str", "str", "str"]

    def seen():
        how = r.randrange(3)
        if how == 0:
            c.op("let mut all = List<i32>()\nfor &k, &v in m { all.push(k.n() * 10000 + v.n()) }\nsay_sorted(all)",
                 shown(sorted(k * 10000 + v for k, v in m.items())))
        elif how == 1:
            c.op("let mut all = List<i32>()\nfor &k in m.keys() {\n"
                 "    let v = m.get(k) or unreachable\n    all.push(k.n() * 10000 + v.n())\n}\nsay_sorted(all)",
                 shown(sorted(k * 10000 + v for k, v in m.items())))
        else:
            c.op("print!(\"{} {} \", m.len(), m.is_empty())", f"{len(m)} {str(not m).lower()}")

    for _ in range(r.randrange(8, 28)):
        o = r.choice(ops)
        if o == "insert":
            k, v = some(), v_new()
            m[k] = v
            c.op(f"m.insert({key.mk(k)}, {val.mk(v)})")
        elif o == "replace":
            k, v = some(), v_new()
            was = m.get(k, "none")
            m[k] = v
            c.op(f"say(m.replace({key.mk(k)}, {val.mk(v)}))", str(was))
        elif o == "get_or":
            k, v = some(), v_new()
            m.setdefault(k, v)
            if r.random() < 0.5:
                c.op(f"print!(\"{{}} \", m.get_or_insert({key.mk(k)}, {val.mk(v)}).n())", str(m[k]))
            else:
                m[k] = w = v_new()
                c.op(f"let at = m.get_or_insert({key.mk(k)}, {val.mk(v)})\nat = {val.mk(w)}")
        elif o == "get":
            k = some()
            c.op(f"say_ref(m.get(&{key.mk(k)}))", str(m.get(k, "none")))
        elif o == "set":
            k, v = some(), v_new()
            if k in m:
                m[k] = v
            c.op(f"if let &mut v = m.get_mut(&{key.mk(k)}) {{ v = {val.mk(v)} }}")
        elif o == "take":
            k = some()
            was = m.get(k, "none")
            if k in m:
                m[k] = val.default
            c.op(f"if let &mut v = m.get_mut(&{key.mk(k)}) {{ say<{vt}>(take(&mut v)) }} else {{ print!(\"none \") }}",
                 str(was))
        elif o == "contains":
            k = some()
            c.op(f"print!(\"{{}} \", m.contains(&{key.mk(k)}))", str(k in m).lower())
        elif o == "remove":
            k = some()
            c.op_after = None
            was = m.pop(k, "none")
            c.op(f"say(m.remove(&{key.mk(k)}))", str(was))
        elif o == "retain":
            code, keep = keep_some(r)
            of_key = r.random() < 0.5
            for k in [k for k, v in m.items() if not keep(k if of_key else v)]:
                del m[k]
            keeps = c.function(f"_k: &{kt}, _v: &mut {vt}", code.format("_k.n()" if of_key else "_v.n()"))
            c.op(f"m.retain({keeps})")
        elif o in ("values_mut", "iter_mut"):
            if vt not in ("i32", "u8", "Wide"):
                continue        # A value that owns ends the walk when it is changed (T-0286).
            v = v_new() % 9
            for k in m:
                if m[k] % 2 == 0:
                    m[k] = v
            over = "&mut v in m.values_mut()" if o == "values_mut" else "_, &mut v in m"
            c.op(f"for {over} {{ if v.n() % 2 == 0 {{ v = {val.mk(v)} }} }}")
        elif o == "clear":
            m.clear()
            c.op("m.clear()")
        elif o == "reserve":
            k = r.randrange(60)
            c.op(f"m.reserve({k})\nprint!(\"{{}} \", m.capacity() >= m.len() + {k})", "true")
        elif o == "many":
            k, a, b = few(r), r.randrange(1, 50), r.randrange(1, min(key.hi, spread) + 2)
            for i in range(k):
                m[i * a % b] = i
            c.op(f"for i in 0..{k} {{ m.insert(mk<{kt}>(i * {a} % {b}), mk<{vt}>(i)) }}")
        elif o == "churn":
            # A key in and out again and again: the markers removal leaves must not fill the map.
            k, a = r.randrange(5, 60), r.randrange(min(key.hi, 700) - 60)
            for i in range(k):
                m.pop(a + i, None)
            c.op(f"for i in 0..{k} {{\n    m.insert(mk<{kt}>({a} + i), mk<{vt}>(i))\n"
                 f"    let _ = m.remove(&mk<{kt}>({a} + i))\n}}")
        elif o == "clone":
            other.clear()
            other.update(m)
            c.op("o = m.clone()\nprint!(\"{} \", o.len())" if {"clone"} <= key.can & val.can else "print!(\"\")",
                 str(len(m)))
        elif o == "move":
            other.clear()
            other.update(m)
            m.clear()
            c.op("o = take(&mut m)\nprint!(\"{} \", m.len())", "0")
        elif o == "slots":
            c.op("let mut all = List<i32>()\nfor i in 0..m.slot_count() {\n    let k = m.key_at(i) or continue\n"
                 "    let v = m.value_at(i) or unreachable\n    all.push(k.n() * 10000 + v.n())\n}\nsay_sorted(all)",
                 shown(sorted(k * 10000 + v for k, v in m.items())))
        elif o == "remove_walking":
            k = r.randrange(2, 5)
            for x in [x for x in m if x % k == 1]:
                del m[x]
            c.op(f"let mut gone = List<i32>()\nfor &k in m.keys() {{ if k.n() % {k} == 1 {{ gone.push(k.n()) }} }}\n"
                 f"for n in gone {{ let _ = m.remove(&mk<{kt}>(n)) }}")
        elif o == "keys":
            c.op("let mut all = List<i32>()\nfor &k in m.keys() { all.push(k.n()) }\nsay_sorted(all)", shown(sorted(m)))
        elif o == "values":
            c.op("let mut all = List<i32>()\nfor &v in m.values() { all.push(v.n()) }\nsay_sorted(all)",
                 shown(sorted(m.values())))
        elif o == "str":
            k = some()
            what = r.choice(["get", "contains", "remove", "get_mut"])
            if what == "get":
                c.op(f"say_ref(m.get_str(text_of({k}).as_str()))", str(m.get(k, "none")))
            elif what == "contains":
                c.op(f"print!(\"{{}} \", m.contains_str(text_of({k}).as_str()))", str(k in m).lower())
            elif what == "remove":
                was = m.pop(k, "none")
                c.op(f"say(m.remove_str(text_of({k}).as_str()))", str(was))
            else:
                v = v_new()
                if k in m:
                    m[k] = v
                c.op(f"if let &mut v = m.get_mut_str(text_of({k}).as_str()) {{ v = {val.mk(v)} }}")
        if r.random() < 0.5:
            seen()
    seen()
    if r.random() < 0.15:
        c.panic(r.choice(["let far = m.slot_count()\nsay_ref(m.key_at(far))", "say_ref(m.value_at(m.slot_count()))",
                          f"m.reserve({usz(2 ** 64 - 1)})"]))
    return c


class KeysOf:
    """A map's keys, counted as its values are."""

    def __init__(self, m):
        self.m = m

    def __iter__(self):
        return iter(self.m)


def set_case(r):
    c = Case(r, "set")
    kind = r.choice([k for k in KINDS if "hash" in k.can])
    t, spread = kind.name, r.choice([6, 60, 9999])
    m = {}
    c.kept.append((kind, KeysOf(m)))
    new = lambda: r.choice(list(m)) if m and r.random() < 0.5 else some_n(r, kind, spread)
    c.head = [f"let mut m = HashSet<{t}>({r.choice(['', '1', '20'])})"]
    ops = ["insert"] * 4 + ["remove", "remove", "contains", "retain", "clear", "reserve", "many", "many"]
    if t == "String":
        ops += ["str"] * 3
    for _ in range(r.randrange(8, 24)):
        o, v = r.choice(ops), new()
        if o == "insert":
            fresh = v not in m
            m[v] = 1
            c.op(f"print!(\"{{}} \", m.insert({kind.mk(v)}))", str(fresh).lower())
        elif o == "remove":
            c.op(f"print!(\"{{}} \", m.remove(&{kind.mk(v)}))", str(m.pop(v, None) is not None).lower())
            c.ops[-1] = (*c.ops[-1][:2], c.alive())
        elif o == "contains":
            c.op(f"print!(\"{{}} \", m.contains(&{kind.mk(v)}))", str(v in m).lower())
        elif o == "retain":
            code, keep = keep_some(r)
            for k in [k for k in m if not keep(k)]:
                del m[k]
            c.op(f"m.retain({c.function(f'x: &{t}', code.format('x.n()'))})")
        elif o == "clear":
            m.clear()
            c.op("m.clear()")
        elif o == "reserve":
            k = r.randrange(60)
            c.op(f"m.reserve({k})\nprint!(\"{{}} \", m.capacity() >= m.len() + {k})", "true")
        elif o == "many":
            k, a, b = few(r), r.randrange(1, 50), r.randrange(1, min(kind.hi, spread) + 2)
            m.update({i * a % b: 1 for i in range(k)})
            c.op(f"for i in 0..{k} {{ let _ = m.insert(mk<{t}>(i * {a} % {b})) }}")
        elif o == "str":
            if r.random() < 0.5:
                c.op(f"print!(\"{{}} \", m.contains_str(text_of({v}).as_str()))", str(v in m).lower())
            else:
                was = m.pop(v, None) is not None
                c.op(f"print!(\"{{}} \", m.remove_str(text_of({v}).as_str()))", str(was).lower())
        c.op("let mut all = List<i32>()\nfor &x in m { all.push(x.n()) }\nsay_sorted(all)", shown(sorted(m)))
    return c


def heap_case(r):
    c = Case(r, "heap")
    kind = r.choice([k for k in KINDS if "ord" in k.can])
    t, spread, least = kind.name, r.choice([5, 9999]), r.random() < 0.4
    held = f"Reverse<{t}>" if least else t
    wrap = (lambda s: f"{held}{{ value: {s} }}") if least else (lambda s: s)
    n_of = ".value.n()" if least else ".n()"
    best = min if least else max
    xs = c.held(kind, [])
    start = few(r) if r.random() < 0.4 else 0
    if start:
        a, b = r.randrange(1, 50), r.randrange(1, min(kind.hi, spread) + 2)
        xs += [i * a % b for i in range(start)]
        c.head = [f"let mut from = List<{held}>()",
                  f"for i in 0..{start} {{ from.push({wrap(f'mk<{t}>(i * {a} % {b})')}) }}",
                  f"let mut h = BinaryHeap<{held}>(from)"]
    else:
        c.head = [f"let mut h = BinaryHeap<{held}>({r.choice(['', '9'])})"]
    for _ in range(r.randrange(8, 30)):
        o = r.choice(["push", "push", "push", "pop", "pop", "peek", "all", "clear", "many", "drain"])
        if o == "push":
            v = some_n(r, kind, spread)
            xs.append(v)
            c.op(f"h.push({wrap(kind.mk(v))})")
        elif o == "pop":
            v = best(xs) if xs else "none"
            if xs:
                xs.remove(v)
            c.op(f"if let v = h.pop() {{ print!(\"{{}} \", v{n_of}) }} else {{ print!(\"none \") }}", str(v))
        elif o == "peek":
            c.op(f"if let v = h.peek() {{ print!(\"{{}} \", v{n_of}) }} else {{ print!(\"none \") }}",
                 str(best(xs) if xs else "none"))
        elif o == "all":
            c.op(f"let mut all = List<i32>()\nfor &x in h.as_slice() {{ all.push(x{n_of}) }}\nsay_sorted(all)",
                 shown(sorted(xs)))
        elif o == "clear" and r.random() < 0.3:
            xs.clear()
            c.op("h.clear()\nprint!(\"{} \", h.is_empty())", "true")
        elif o == "many":
            k, a, b = few(r), r.randrange(1, 50), r.randrange(1, min(kind.hi, spread) + 2)
            xs += [i * a % b for i in range(k)]
            c.op(f"for i in 0..{k} {{ h.push({wrap(f'mk<{t}>(i * {a} % {b})')}) }}")
        elif o == "drain" and r.random() < 0.4:
            want = shown(sorted(xs, reverse=not least))
            xs.clear()
            c.op(f"loop {{\n    let v = h.pop() or break\n    print!(\"{{}} \", v{n_of})\n}}", want)
    return c


def bits_case(r):
    c = Case(r, "bits")
    xs, ys = set(), set()
    hi = r.choice([10, 64, 130, 3000])
    c.head = [f"let mut xs = BitSet({r.choice(['', '1', '64', '65', '200'])})", "let mut ys = BitSet()"]
    new = lambda: r.choice([r.randrange(hi), 0, 63, 64, 127, 128])
    for _ in range(r.randrange(10, 30)):
        o = r.choice(["insert"] * 5 + ["remove", "remove", "contains", "clear", "reserve", "union", "intersect",
                                       "difference", "equal", "copy", "many", "swap"])
        v = r.choice(sorted(xs)) if xs and r.random() < 0.4 else new()
        if o == "insert":
            fresh = v not in xs
            xs.add(v)
            c.op(f"print!(\"{{}} \", xs.insert({v}))", str(fresh).lower())
        elif o == "remove":
            had = v in xs
            xs.discard(v)
            c.op(f"print!(\"{{}} \", xs.remove({v}))", str(had).lower())
        elif o == "contains":
            v = r.choice([v, v, r.choice(BIG)])
            c.op(f"print!(\"{{}} \", xs.contains({usz(v)}))", str(v in xs).lower())
        elif o == "clear" and r.random() < 0.4:
            xs.clear()
            c.op("xs.clear()")
        elif o == "reserve":
            c.op(f"xs.reserve({v})\nprint!(\"{{}} \", xs.capacity() >= {v})", "true")
        elif o in ("union", "intersect", "difference"):
            (xs.update if o == "union" else xs.intersection_update if o == "intersect" else xs.difference_update)(ys)
            c.op(f"xs.{o}_with(&ys)")
        elif o == "equal":
            c.op("print!(\"{} \", xs == ys)", str(xs == ys).lower())
        elif o == "copy":
            ys = set(xs)
            c.op("ys = xs.clone()")
        elif o == "swap":
            xs, ys = ys, xs
            c.op("let held = take(&mut xs)\nxs = take(&mut ys)\nys = held")
        elif o == "many":
            k, a = few(r), r.randrange(1, 70)
            xs |= {i * a for i in range(k)}
            c.op(f"for i in 0..{k} {{ let _ = xs.insert(i * {a}) }}")
        c.op("print!(\"{} {} \", xs.len(), xs.is_empty())\nfor n in xs { print!(\"{} \", n) }",
             f"{len(xs)} {str(not xs).lower()} {shown(sorted(xs))}".strip())
    return c


def slots_case(r):
    c = Case(r, "slots")
    kind = r.choice(KINDS)
    t = kind.name
    made = c.held(kind, [])       # by the order they were made: None once removed
    c.head = [f"let mut m = SlotMap<{t}>({r.choice(['', '1', '20'])})", f"let mut ks = List<Key<{t}>>()"]
    alive = lambda: [v for v in made if v is not None]
    for _ in range(r.randrange(10, 30)):
        o = r.choice(["insert"] * 5 + ["remove"] * 3 + ["get", "get", "set", "contains", "retain", "clear", "many",
                                                       "take", "back", "null"])
        i = r.randrange(len(made)) if made else 0
        if o == "insert":
            v = some_n(r, kind, 9999)
            made.append(v)
            c.op(f"ks.push(m.insert({kind.mk(v)}))")
        elif o == "many":
            k = few(r)
            made += range(k)
            c.op(f"for i in 0..{k} {{ ks.push(m.insert(mk<{t}>(i))) }}")
        elif o == "null":
            c.op(f"say_ref(m.get(Key<{t}>()))\nprint!(\"{{}} \", Key<{t}>().is_null())", "none true")
        elif o == "clear" and r.random() < 0.4:
            made[:] = [None] * len(made)
            c.op("m.clear()")
        elif o == "retain":
            code, keep = keep_some(r)
            made[:] = [v if v is not None and keep(v) else None for v in made]
            c.op(f"m.retain({c.function(f'_k: Key<{t}>, x: &mut {t}', code.format('x.n()'))})")
        elif not made:
            continue
        elif o == "remove":
            v, made[i] = made[i], None
            c.op(f"say(m.remove(ks[{i}]))", "none" if v is None else str(v))
        elif o == "get":
            c.op(f"say_ref(m.get(ks[{i}]))", "none" if made[i] is None else str(made[i]))
        elif o == "set":
            v = some_n(r, kind, 9999)
            if made[i] is not None:
                made[i] = v
            c.op(f"if let &mut x = m.get_mut(ks[{i}]) {{ x = {kind.mk(v)} }}")
        elif o == "take":
            v = made[i]
            if v is not None:
                made[i] = kind.default
            c.op(f"if let &mut x = m.get_mut(ks[{i}]) {{ say<{t}>(take(&mut x)) }} else {{ print!(\"none \") }}",
                 "none" if v is None else str(v))
        elif o == "contains":
            c.op(f"print!(\"{{}} \", m.contains(ks[{i}]))", str(made[i] is not None).lower())
        elif o == "back":
            c.op("for i in 0..m.len() {\n    let v = m.get(m.key_at(i)) or unreachable\n"
                 "    if v.n() != m.values()[i].n() { print!(\"!\") }\n}")
        what = r.randrange(3)
        if what == 0:
            c.op("let mut all = List<i32>()\nfor &x in m.values() { all.push(x.n()) }\nsay_sorted(all)", shown(sorted(alive())))
        elif what == 1:
            c.op("let mut all = List<i32>()\nfor k, &x in m { all.push(if m.contains(k) { x.n() } else { -9 }) }\n"
                 "say_sorted(all)", shown(sorted(alive())))
        else:
            c.op("print!(\"{} {} \", m.len(), m.is_empty())", f"{len(alive())} {str(not alive()).lower()}")
    if r.random() < 0.15:
        c.panic("let _ = m.key_at(m.len())")
    return c


def types_case(r):
    c = Case(r, "types")
    m = {}
    for k in KINDS:
        c.kept.append((k, One(m, k.name)))
    c.head = ["let mut m = TypeMap()"]
    for _ in range(r.randrange(8, 25)):
        k, v = r.choice(KINDS), 0
        t, v = k.name, some_n(r, k, 9999)
        o = r.choice(["insert", "insert", "get", "set", "take", "len"])
        if o == "insert":
            m[t] = v
            c.op(f"m.insert({k.mk(v)})")
        elif o == "get":
            c.op(f"say_ref(m.get<{t}>())", str(m.get(t, "none")))
        elif o == "set":
            if t in m:
                m[t] = v
            c.op(f"if let &mut x = m.get_mut<{t}>() {{ x = {k.mk(v)} }}")
        elif o == "take":
            was = m.get(t, "none")
            if t in m:
                m[t] = k.default
            c.op(f"if let &mut x = m.get_mut<{t}>() {{ say<{t}>(take(&mut x)) }} else {{ print!(\"none \") }}", str(was))
        else:
            c.op("print!(\"{} \", m.len())", str(len(m)))
    return c


class One:
    """One type's value in a `TypeMap`."""

    def __init__(self, m, name):
        self.m, self.name = m, name

    def __iter__(self):
        return iter([self.m[self.name]] if self.name in self.m else [])


# --- text ---

ALPHABET = ["a", "b", "A", "z", "Z", "0", "9", ",", "=", " ", " ", "\t", "\n", "\r\n", "é", "ß", "€", "𝄞", "\u00a0",
            "\u0301", "\x7f", "\x0b", "ab", "\U0010ffff", "\ud7ff", "\ue000", "\x01", "\u0080", "\u07ff", "\u0800", "\uffff", "\U00010000"]
SPACES = " \t\n\r\x0b\x0c"


def some_text(r, long=False):
    n = r.choice([0, 1, 1, 2, 3, 5, 9] + ([14, 20, 60] if long else []))
    pick = ALPHABET if r.random() < 0.6 else r.sample(ALPHABET, 3)
    return "".join(r.choice(pick) for _ in range(n))


def lit(s):
    """A `str` literal."""
    out = []
    for ch in s:
        out.append({"\\": "\\\\", '"': '\\"', "\n": "\\n", "\r": "\\r", "\t": "\\t"}.get(ch)
                   or (f"\\u{{{ord(ch):x}}}" if ord(ch) < 32 or 126 < ord(ch) < 0xa1 or ord(ch) >= 0xd000 or ord(ch) == 0x301 else ch))
    return '"' + "".join(out) + '"'


def lit_char(ch):
    return {"'": "'\\''", "\\": "'\\\\'"}.get(ch) or "'" + lit(ch)[1:-1].replace('\\"', '"') + "'"


def told(s):
    """As `say_text` writes it."""
    return "".join(ch if 32 < ord(ch) < 127 and ch != "<" else f"<{ord(ch):x}>" for ch in s) + ";"


def told_all(xs):
    return " ".join(told(x) for x in xs)


def split_lines(s):
    out = s.split("\n")
    if out[-1] == "":
        out.pop()
        return [x[:-1] if x.endswith("\r") else x for x in out]
    return [x[:-1] if x.endswith("\r") else x for x in out[:-1]] + out[-1:]


def ascii_case(s, lower):
    return "".join((ch.lower() if lower else ch.upper()) if ch.isascii() else ch for ch in s)


def text_case(r):
    c = Case(r, "text")
    s, t = some_text(r, True), some_text(r)
    c.head = [f"let mut s = String({lit(s)})", f"let mut t = String({lit(t)})"]
    enc = lambda x: x.encode("utf8")
    at_byte = lambda i: len(enc(s[:i]))

    def piece():
        """Text likely to be in `s`."""
        if s and r.random() < 0.6:
            a = r.randrange(len(s))
            return s[a:a + r.randrange(1, 4)]
        return some_text(r)

    def found(i):
        return "none" if i < 0 else str(at_byte(i))

    each = lambda xs: "for p in %s { say_text(p) }" % xs
    simple = ["push", "push_str", "push_str", "add", "insert", "insert_str", "remove", "pop", "truncate", "clear", "reserve",
              "clone", "move", "equal", "sizes", "find", "rfind", "contains", "starts", "strip", "once", "split", "lines",
              "words", "trim", "case", "replace", "repeat", "char", "byte", "cut_bytes", "cut_chars", "compare",
              "ignore", "hash", "bytes", "swap", "chars", "join", "own", "boundary", "cstr"]
    for _ in range(r.randrange(12, 34)):
        o, n, p = r.choice(simple), len(s), None
        if o == "push":
            ch = r.choice([a for a in ALPHABET if len(a) == 1])
            s += ch
            c.op(r.choice([f"s.push({lit_char(ch)})", f"s += {lit_char(ch)}"]))
        elif o in ("push_str", "add"):
            p = some_text(r, True)
            s += p
            c.op(f"s.push_str({lit(p)})" if o == "push_str" else r.choice([f"s += {lit(p)}", f"s += String({lit(p)})"]))
        elif o == "insert":
            i, ch = index(r, n + 1), r.choice([a for a in ALPHABET if len(a) == 1])
            at = at_byte(i)
            s = s[:i] + ch + s[i:]
            c.op(f"s.insert_at({at}, {lit_char(ch)})")
        elif o == "insert_str":
            i, p = index(r, n + 1), some_text(r, True)
            at = at_byte(i)
            s = s[:i] + p + s[i:]
            c.op(f"s.insert_str_at({at}, {lit(p)})")
        elif o == "remove" and n:
            i = index(r, n)
            at, ch = at_byte(i), s[i]
            s = s[:i] + s[i + 1:]
            c.op(f"print!(\"{{:x}} \", s.remove_at({at}) as u32)", f"{ord(ch):x}")
        elif o == "pop":
            c.op("say_opt_char(s.pop())", f"{ord(s[-1]):x}" if n else "none")
            s = s[:-1]
        elif o == "truncate":
            i = r.randrange(n + 1)
            at = r.choice([at_byte(i), at_byte(i), len(enc(s)) + 3])
            if at < len(enc(s)):
                s = s[:i]
            c.op(f"s.truncate({at})")
        elif o == "clear" and r.random() < 0.4:
            s = ""
            c.op("s.clear()")
        elif o == "reserve":
            k = r.randrange(80)
            c.op(f"s.reserve({k})\nprint!(\"{{}} \", s.capacity() >= s.byte_len() + {k})", "true")
        elif o == "clone":
            t = s
            c.op("t = s.clone()")
        elif o == "move":
            t, s = s, ""
            c.op("t = take(&mut s)")
        elif o == "swap":
            s, t = t, s
            c.op("let held = take(&mut s)\ns = take(&mut t)\nt = held")
        elif o == "equal":
            c.op("print!(\"{} {} \", s == t, s.as_str() == t.as_str())", " ".join([str(s == t).lower()] * 2))
        elif o == "compare":
            q = r.choice([t, piece(), s + "a"])
            c.op(f"let q = String({lit(q)})\nprint!(\"{{}} {{}} \", s < q, s >= q)",
                 f"{str(enc(s) < enc(q)).lower()} {str(enc(s) >= enc(q)).lower()}")
        elif o == "hash":
            c.op(f"print!(\"{{}} \", s.hash() == {lit(s)}.hash())", "true")
        elif o == "sizes":
            c.op("print!(\"{} {} {} \", s.len(), s.byte_len(), s.is_empty())", f"{n} {len(enc(s))} {str(not s).lower()}")
        elif o in ("find", "rfind", "contains"):
            p = piece()
            at = s.find(p) if o != "rfind" else s.rfind(p)
            c.op(f"say_opt_at(s.{o}({lit(p)}))" if o != "contains" else f"print!(\"{{}} \", s.contains({lit(p)}))",
                 found(at) if o != "contains" else str(p in s).lower())
        elif o == "starts":
            p = r.choice([piece(), s[:3], s[-3:], s + "x"])
            c.op(f"print!(\"{{}} {{}} \", s.starts_with({lit(p)}), s.ends_with({lit(p)}))",
                 f"{str(s.startswith(p)).lower()} {str(s.endswith(p)).lower()}")
        elif o == "strip":
            p = r.choice([piece(), s[:2], s[-2:]])
            c.op(f"say_opt_text(s.strip_prefix({lit(p)}))\nsay_opt_text(s.strip_suffix({lit(p)}))",
                 (told(s[len(p):]) if s.startswith(p) else "none") + " "
                 + (told(s[:n - len(p)]) if s.endswith(p) else "none"))
        elif o == "once":
            p = piece()
            i = s.find(p)
            c.op(f"if let (a, b) = s.split_once({lit(p)}) {{\n    say_text(a)\n    say_text(b)\n}} else {{ print!(\"none \") }}",
                 f"{told(s[:i])} {told(s[i + len(p):])}" if i >= 0 else "none")
        elif o == "split":
            p = piece()
            c.op(each(f"s.split({lit(p)})"), told_all(s.split(p) if p else [s]))
        elif o == "lines":
            c.op(each("s.lines()"), told_all(split_lines(s)))
        elif o == "words":
            c.op(each("s.split_whitespace()"), told_all(x for x in re.split(f"[{SPACES}]+", s) if x))
        elif o == "trim":
            c.op("say_text(s.trim())\nsay_text(s.trim_start())\nsay_text(s.trim_end())",
                 told_all([s.strip(SPACES), s.lstrip(SPACES), s.rstrip(SPACES)]))
        elif o == "case":
            c.op("say_text(s.to_ascii_lowercase().as_str())\nsay_text(s.to_ascii_uppercase().as_str())",
                 told_all([ascii_case(s, True), ascii_case(s, False)]))
        elif o == "ignore":
            q = r.choice([ascii_case(s, True), ascii_case(s, False), s + "a", t])
            c.op(f"print!(\"{{}} \", s.eq_ignore_ascii_case({lit(q)}))",
                 str(ascii_case(s, True) == ascii_case(q, True)).lower())
        elif o == "replace":
            p, q = piece(), some_text(r)
            c.op(f"say_text(s.replace({lit(p)}, {lit(q)}).as_str())", told(s.replace(p, q) if p else s))
        elif o == "repeat" and n < 80:
            k = r.randrange(5)
            c.op(f"say_text(s.repeat({k}).as_str())", told(s * k))
        elif o == "char":
            i = r.choice([index(r, n + 1), n, r.choice(BIG)])
            c.op(f"say_opt_char(s.get_char({usz(i)}))", f"{ord(s[i]):x}" if i < n else "none")
            if i < n:
                c.op(f"print!(\"{{:x}} \", s.char({i}) as u32)", f"{ord(s[i]):x}")
        elif o == "byte":
            b = enc(s)
            i = r.choice([index(r, len(b) + 1), r.choice(BIG)])
            c.op(f"if let x = s.get_byte({usz(i)}) {{ print!(\"{{}} \", x) }} else {{ print!(\"none \") }}",
                 str(b[i]) if i < len(b) else "none")
        elif o == "cut_bytes":
            b = enc(s)
            i, j = r.randrange(len(b) + 2), r.choice([r.randrange(len(b) + 2), r.choice(BIG)])
            try:
                want = told(b[i:j].decode()) if i <= j <= len(b) and b[:i].decode() is not None else "none"
            except UnicodeDecodeError:
                want = "none"
            c.op(f"say_opt_text(s.slice_bytes({i}, {usz(j)}))", want)
        elif o == "cut_chars":
            i, j = r.randrange(n + 2), r.choice([r.randrange(n + 2), r.choice(BIG)])
            fits = i <= j <= n
            c.op(f"say_opt_text(s.slice_chars({i}, {usz(j)}))", told(s[i:j]) if fits else "none")
            if fits:
                c.op(f"say_text(s.cut_chars({i}, {j}))", told(s[i:j]))
        elif o == "boundary":
            b = enc(s)
            i = r.randrange(len(b) + 2)
            c.op(f"print!(\"{{}} \", s.is_char_boundary({i}))",
                 str(i <= len(b) and (i == len(b) or b[i] & 0xc0 != 0x80)).lower())
        elif o == "bytes":
            c.op("let mut sum: u32 = 0\nfor b in s.as_bytes() { sum = sum.wrapping_mul(31).wrapping_add(b as u32) }\nprint!(\"{} \", sum)",
                 str(poly(enc(s))))
        elif o == "chars":
            c.op("let mut last: usize = 0\nlet mut it = s.chars()\nwhile it.valid() {\n    last = it.offset()\n"
                 "    it.advance()\n}\nprint!(\"{} \", last)", str(at_byte(n - 1) if n else 0))
        elif o == "join":
            xs = [some_text(r) for _ in range(r.randrange(5))]
            code = "\n".join(["let mut xs = List<String>()"] + [f"xs.push(String({lit(x)}))" for x in xs])
            p = some_text(r)
            c.op(f"{code}\nsay_text(xs.join({lit(p)}).as_str())", told(p.join(xs)))
        elif o == "own":
            c.op("let mut u = format!(\"{}{}\", s, t)\nu += s.as_str()\nsay_text(u.as_str())", told(s + t + s))
        elif o == "cstr":
            if "\0" not in s:
                c.op("print!(\"{} \", format!(\"{}\", s.as_cstr()).byte_len())", str(len(enc(s))))
        else:
            continue
        if r.random() < 0.6:
            c.op("say_text(s.as_str())", told(s))
    c.op("say_text(s.as_str())\nsay_text(t.as_str())", told_all([s, t]))
    if r.random() < 0.3:
        b = enc(s)
        inside = [i for i in range(len(b)) if b[i] & 0xc0 == 0x80]
        past = usz(r.choice([len(b) + 1, r.choice(BIG)]))
        bad = usz(r.choice(inside)) if inside and r.random() < 0.6 else past
        c.panic(r.choice([
            f"s.insert_at({bad}, 'x')", f"s.insert_str_at({bad}, \"xy\")", f"let _ = s.remove_at({bad})",
            f"let _ = s.remove_at({len(b)})", f"print!(\"{{}}\", s.byte({usz(len(b))}))",
            f"print!(\"{{}}\", s.char({n if (n := len(s)) else 0}))", f"say_text(s.cut_bytes(0, {bad}))",
            f"say_text(s.cut_chars(0, {len(s) + 1}))", f"say_text(s.cut_bytes({past}, {past}))",
            f"s.reserve({usz(2 ** 64 - 1)})", f"say_text(\"ab\".repeat({usz(2 ** 63)}).as_str())"]
            + ([f"s.truncate({inside[0]})"] if inside else [])))
    return c


def poly(b):
    n = 0
    for x in b:
        n = (n * 31 + x) & 0xffffffff
    return n


def bytes_case(r):
    """Bytes that may not be UTF-8, where Python's strict decoder says which are."""
    c = Case(r, "bytes")
    for _ in range(8):
        b = bytearray(some_text(r).encode())
        for _ in range(r.randrange(3)):
            bad = r.choice([0x80, 0xbf, 0xc0, 0xc1, 0xc2, 0xdf, 0xe0, 0xed, 0xef, 0xf0, 0xf4, 0xf5, 0xff, 0xa0, 0x9f, 0x90, 0x8f])
            if b and r.random() < 0.5:
                b[r.randrange(len(b))] = bad
            else:
                b.insert(r.randrange(len(b) + 1), bad)
        if b and r.random() < 0.2:
            b.pop()
        try:
            want = told(bytes(b).decode())
        except UnicodeDecodeError:
            want = "none"
        push = "".join(f"b.push({x})\n" for x in b)
        c.op(f"let mut b = List<u8>()\n{push}if let t = String::from_utf8(b.as_slice()) {{ say_text(t.as_str()) }}"
             " else { print!(\"none \") }\nprint!(\"{} \", str::from_utf8(b.as_slice()) == none)",
             f"{want} {str(want == 'none').lower()}")
    return c


# --- numbers ---

INTS = {f"{s}{w}": (w, s == "i") for s in "iu" for w in (8, 16, 32, 64)}


def wrap(n, t):
    w, signed = INTS[t]
    n &= 2 ** w - 1
    return n - 2 ** w if signed and n >= 2 ** (w - 1) else n


def limits(t):
    w, signed = INTS[t]
    return (-2 ** (w - 1), 2 ** (w - 1) - 1) if signed else (0, 2 ** w - 1)


def some_int(r, t):
    lo, hi = limits(t)
    return r.choice([lo, hi, lo + 1, hi - 1, 0, 1, wrap(-1, t), wrap(r.getrandbits(64) >> r.randrange(64), t),
                     wrap(10 ** r.randrange(20), t), wrap(1 << r.randrange(64), t), r.randrange(lo, hi + 1)])


def lit_int(n, t):
    return f"({n} as {t})"


def f32(x):
    """The nearest `f32`."""
    if math.isnan(x) or math.isinf(x):
        return x
    try:
        return struct.unpack("<f", struct.pack("<f", x))[0]
    except OverflowError:
        return math.copysign(math.inf, x)


def bits_of(x, single):
    return struct.unpack("<I" if single else "<Q", struct.pack("<f" if single else "<d", x))[0]


def of_bits(b, single):
    return struct.unpack("<f" if single else "<d", struct.pack("<I" if single else "<Q", b))[0]


def some_float(r, single):
    w = 32 if single else 64
    how = r.randrange(8)
    if how == 0:
        x = r.choice([0.0, -0.0, math.inf, -math.inf, math.nan, 1.0, -1.0, 0.1, 0.5, 1.5, 2.5, -0.5, 1e21, 1e22, 1e23, 1e15,
                      1e16, 123456789.0, 0.3, 1 / 3, 9.995, 99.95, 0.05, 0.95, 9.5, 0.045, 1e-7])
        return f32(x) if single else x
    if how == 1:
        return of_bits(r.choice([1, 2, 3, (1 << (23 if single else 52)) - 1, 1 << (23 if single else 52),
                                 (0x7f7fffff if single else 0x7fefffffffffffff)]) | r.randrange(2) << (w - 1), single)
    if how == 2:
        return of_bits(r.getrandbits(w), single)
    if how == 3:
        # A power of two, where the next one down is nearer than the next one up.
        x = 2.0 ** r.randrange(*((-149, 128) if single else (-1074, 1024)))
        return x
    if how == 4:
        return float(r.randrange(-1000, 1000)) / r.choice([1, 2, 4, 8, 16, 1024])
    x = r.uniform(-1, 1) * 10.0 ** r.randrange(-9, 12) if how < 7 else round(r.uniform(-1000, 1000), r.randrange(6))
    return f32(x) if single else x


def lit_float(x, single):
    t = "f32" if single else "f64"
    return f"{t}::from_bits(0x{bits_of(x, single):x})"


def shortest(x, single):
    """The fewest digits that read back as `x`, nearest to it, and in plain decimal."""
    if not single:
        s = repr(x)
    else:
        for p in range(1, 10):
            s = f"{x:.{p - 1}e}"
            if f32(float(s)) == x:
                break
            # Between two halves of what rounds to it, fewer digits than the nearest may do.
            m, e = s.split("e")
            step = fractions.Fraction(10) ** (int(e) - p + 1)
            near = [s2 for k in (-1, 1) for s2 in [fractions.Fraction(s) + k * step]
                    if nearest_f32(s2) == x]
            if near:
                s = min(near, key=lambda q: abs(q - fractions.Fraction(x)))
                s = f"{int(s / step)}e{int(e) - p + 1}"
                break
    return plain(s)


def nearest_f32(q):
    """A fraction to the nearest `f32`, half to even: a decimal read as an `f64` first may round twice."""
    if q == 0:
        return 0.0
    sign, q = (-1 if q < 0 else 1), abs(q)
    e = q.numerator.bit_length() - q.denominator.bit_length()
    if fractions.Fraction(2) ** e > q:
        e -= 1
    ulp = fractions.Fraction(2) ** (max(e, -126) - 23)
    n = round(q / ulp)
    v = n * ulp
    return sign * (math.inf if v >= fractions.Fraction(2) ** 128 else float(v))


def plain(s):
    """`1.5e-7` as `0.00000015`."""
    sign, s = ("-", s[1:]) if s.startswith("-") else ("", s)
    m, _, e = s.partition("e")
    whole, _, part = m.partition(".")
    digits, at = whole + part, len(whole) + int(e or 0)
    if at <= 0:
        digits, at = "0" * (1 - at) + digits, 1
    digits = digits.ljust(at, "0")
    whole, part = digits[:at].lstrip("0") or "0", digits[at:].rstrip("0")
    return sign + whole + ("." + part if part else "")


def number_word(x):
    return "NaN" if math.isnan(x) else "inf" if x > 0 else "-inf"


def padded(s, side, zero, width, number):
    if len(s) >= width:
        return s
    if zero:
        sign = "-" if s.startswith("-") else ""
        return sign + "0" * (width - len(s)) + s[len(sign):]
    right = side == ">" or not side and number
    return s.rjust(width) if right else s.ljust(width)


def format_case(r):
    c = Case(r, "format")
    for _ in range(r.randrange(8, 20)):
        width = r.choice([0, 0, r.randrange(1, 30), r.randrange(1, 12), 100, 128])
        side = r.choice(["", "", "<", ">"]) if width else ""
        zero = bool(width) and side != "<" and r.random() < 0.35
        what = r.choice(["int", "int", "float", "float", "float", "text", "char", "bool"])
        spec, number, zeros = "", True, True
        if what == "int":
            t = r.choice(list(INTS))
            n = some_int(r, t)
            arg, hexed = lit_int(n, t), r.choice(["", "", "x", "X"])
            s = str(n) if not hexed else format(n % 2 ** INTS[t][0], hexed)
            spec = hexed
        elif what == "float":
            single = r.random() < 0.5
            x = some_float(r, single)
            arg = lit_float(x, single)
            digits = r.choice([None, None, 0, 1, 2, 3, 6, r.randrange(20), 24, 25, 60, 330])
            s = number_word(x) if not math.isfinite(x) else shortest(x, single) if digits is None else f"{x:.{digits}f}"
            spec = "" if digits is None else f".{digits}"
            zeros = math.isfinite(x)        # Neither `inf` nor `NaN` has digits to put zeros before.
        elif what == "bool":
            b = r.random() < 0.5
            arg = s = str(b).lower()
            zero = number = False
        else:
            s = some_text(r, True) if what == "text" else r.choice([a for a in ALPHABET if len(a) == 1])
            arg = lit(s) if what == "text" else lit_char(s)
            zero = number = False
            if what == "text" and r.random() < 0.5:
                arg = f"String({arg})"
        w = f"{side}{'0' if zero else ''}{width}" if width else ""
        spec = f"{{:{w}{spec}}}" if w or spec else "{}"
        want = padded(s, side, zero and zeros, width, number)
        # Once into a string, and once to standard output, whose padding is code of its own.
        c.op(f"let s = format!(\"[{spec}]\", {arg})\nsay_text(s.as_str())", told(f"[{want}]"))
        if want.isascii() and want.isprintable():
            c.op(f"print!(\"[{spec}]\", {arg})", f"[{want}]")
    return c


BAD_NUMBERS = ["", "-", "+", "+-1", "--1", " 1", "1 ", "1_000", "0x10", "1.5", "1e3", "١", "1\0", "1,5", "９", "-0", "+0", "00012",
               "1e", "1e+", ".", "-.", "e5", ".e1", "1.e1", "1.", ".5", "-.5e-3", "1.2.3", "inf", "-inf", "+inf", "INF",
               "infinity", "NaN", "nan", "-NaN", "1f", "1d", "0x1p3", "1e400", "-1e400", "1e-400", "1e99999999999999999999",
               "1e-99999999999999999999", "0e99999999999999999999", "0.0e999999999999", "4.9406564584124654e-324", "2.4703282292062327e-324", "2.4703282292062328e-324",
               "1.7976931348623157e308", "1.7976931348623158e308", "1.7976931348623159e308", "3.4028235e38", "3.4028235677973366e38", "3.4028235677973365e38", "3.4028236e38",
               "9007199254740993", "9007199254740992.9999999999999999999", "9223372036854775807", "9223372036854775808",
               "-9223372036854775808", "-9223372036854775809", "18446744073709551615", "18446744073709551616",
               "0." + "0" * 400 + "1e401", "1" + "0" * 400 + "e-400", "1.00000005960464477539062500000001", "1.000000059604644775390625",
               "7.0064923216240853546186479164495807e-46", "7.0064923216240853546186479164495808e-46", "1e-46"]
FLOAT_TEXT = re.compile(r"[+-]?(\d+(\.\d*)?|\.\d+)([eE][+-]?\d+)?", re.A)


def read_float(s, single):
    """What `parse_f64` or `parse_f32` gives, or None."""
    if s in ("inf", "-inf", "NaN"):
        return float(s)
    if not FLOAT_TEXT.fullmatch(s):
        return None
    m, _, e = s.lower().partition("e")
    e = int(e or 0)
    if abs(e) > 5000 or not any(ch in "123456789" for ch in m):
        x = 0.0 if e < 0 or not any(ch in "123456789" for ch in m) else math.inf
        x = -x if s[0] == "-" else x
    elif single:
        m = "0" + m if m[0] == "." else m
        x = nearest_f32(fractions.Fraction(m.replace("+", "").replace("-.", "-0.").rstrip(".")) * fractions.Fraction(10) ** e)
        x = -0.0 if x == 0 and s[0] == "-" else x
    else:
        x = float(s)
    return None if math.isinf(x) else x


def parse_case(r):
    c = Case(r, "parse")
    for _ in range(r.randrange(8, 20)):
        what = r.choice(["i64", "u64", "f64", "f32"])
        single = what == "f32"
        if r.random() < 0.4:
            s = r.choice(BAD_NUMBERS)
        elif what[0] in "iu":
            s = str(some_int(r, r.choice(["i64", "u64"])) + r.choice([0, 0, 1, -1]))
            if r.random() < 0.3:
                s = s[:-1] + r.choice(["", "a", "0", "00", " "])
        else:
            x = some_float(r, single)
            if not math.isfinite(x):
                s = number_word(x)
            else:
                s = r.choice([repr(x), f"{x:.{r.randrange(30)}e}", shortest(x, single), f"{x:.{r.randrange(40)}f}"])
                if r.random() < 0.3 and x:
                    # Half way to the next one up, exactly, and just past it.
                    y = of_bits(bits_of(x, single) + 1, single)
                    if math.isfinite(y):
                        q = (fractions.Fraction(x) + fractions.Fraction(y)) / 2
                        s = exact(q) + r.choice(["", "0000001"])
        if what[0] in "iu":
            ok = re.fullmatch(r"[+-]?\d+" if what == "i64" else r"\d+", s, re.A)
            lo, hi = limits(what)
            want = str(int(s)) if ok and lo <= int(s) <= hi else "none"
            c.op(f"if let n = {lit(s)}.parse_{what}() {{ print!(\"{{}} \", n) }} else {{ print!(\"none \") }}", want)
        else:
            x = read_float(s, single)
            want = "none" if x is None else "NaN" if math.isnan(x) else f"{bits_of(x, single):x}"
            c.op(f"if let x = {lit(s)}.parse_{what}() {{\n    if x.is_nan() {{ print!(\"NaN \") }} else {{ print!(\"{{:x}} \", x.to_bits()) }}\n"
                 "} else { print!(\"none \") }", want)
    return c


def exact(q):
    """A fraction whose denominator is a power of two, in full."""
    if q < 0:
        return "-" + exact(-q)
    n, k = q.denominator.bit_length() - 1, q.numerator
    digits = str(k * 5 ** n).rjust(n + 1, "0")
    return digits[:len(digits) - n] + "." + (digits[len(digits) - n:] or "0")


def ints_case(r):
    """`Integer`'s methods and the operators, on every width."""
    c = Case(r, "ints")
    t = r.choice(list(INTS))
    w, signed = INTS[t]
    lo, hi = limits(t)
    for _ in range(r.randrange(10, 24)):
        a, b = some_int(r, t), some_int(r, t)
        A, B = lit_int(a, t), lit_int(b, t)
        o = r.choice(["add", "sub", "mul", "checked", "saturating", "div", "rem", "min", "clamp", "abs", "pow", "bits",
                      "shift", "logic", "cast", "float", "to_float", "compare"])
        put = lambda code, want: c.op(f"let a = {A}\nlet b = {B}\nprint!(\"{{}} \", {code})", str(want))
        if o in ("add", "sub", "mul"):
            exact_ = {"add": a + b, "sub": a - b, "mul": a * b}[o]
            if lo <= exact_ <= hi:  # one that does not fit stops a debug build (spec 5.1)
                put(f"a {dict(add='+', sub='-', mul='*')[o]} b", exact_)
            put(f"a.wrapping_{o}(b)", wrap(exact_, t))
        elif o in ("checked", "saturating"):
            op = r.choice(["add", "sub", "mul"] if o == "checked" else ["add", "sub"])
            n = {"add": a + b, "sub": a - b, "mul": a * b}[op]
            if o == "checked":
                c.op(f"let a = {A}\nlet b = {B}\nif let n = a.checked_{op}(b) {{ print!(\"{{}} \", n) }} else {{ print!(\"none \") }}",
                     str(n) if lo <= n <= hi else "none")
            else:
                put(f"a.saturating_{op}(b)", min(max(n, lo), hi))
        elif o in ("div", "rem") and b:
            q = abs(a) // abs(b) * (1 if (a < 0) == (b < 0) else -1)
            if o == "rem" or q <= hi:
                put("a / b" if o == "div" else "a % b", q if o == "div" else a - q * b)
        elif o == "min":
            c.op(f"print!(\"{{}} {{}} \", {A}.min({B}), {A}.max({B}))", f"{min(a, b)} {max(a, b)}")
        elif o == "clamp":
            x, y = sorted([b, some_int(r, t)])
            put(f"a.clamp({lit_int(x, t)}, {lit_int(y, t)})", min(max(a, x), y))
        elif o == "abs":
            put("a.abs()", wrap(abs(a), t))
            put("a.sign()", (a > 0) - (a < 0))
        elif o == "pow":
            e = r.choice([0, 1, 2, 3, r.randrange(70)])
            put(f"a.pow({e})", wrap(a ** e, t))
        elif o == "bits":
            u = a % 2 ** w
            c.op(f"let a = {A}\nprint!(\"{{}} {{}} {{}} {{}} \", a.count_ones(), a.leading_zeros(), a.trailing_zeros(), a.is_power_of_two())",
                 f"{bin(u).count('1')} {w - u.bit_length()} {(u & -u).bit_length() - 1 if u else w} "
                 f"{str(a > 0 and a & (a - 1) == 0).lower()}")
        elif o == "shift":
            n = r.randrange(2 * w)
            c.op(f"let a = {A}\nlet n = {lit_int(n, t)}\nprint!(\"{{}} {{}} \", a << n, a >> n)",
                 f"{wrap(a << n % w, t)} {a >> n % w}")
        elif o == "logic":
            c.op(f"let a = {A}\nlet b = {B}\nprint!(\"{{}} {{}} {{}} {{}} \", a & b, a | b, a ^^ b, ~a)",
                 f"{wrap(a & b, t)} {wrap(a | b, t)} {wrap(a ^ b, t)} {wrap(~a, t)}")
        elif o == "cast":
            to = r.choice(list(INTS))
            put(f"a as {to}", wrap(a, to))
        elif o == "float":
            single = r.random() < 0.5
            x = nearest_f32(fractions.Fraction(a)) if single else float(a)
            c.op(f"let a = {A}\nprint!(\"{{:x}} \", (a as {'f32' if single else 'f64'}).to_bits())", f"{bits_of(x, single):x}")
        elif o == "to_float":
            single = r.random() < 0.5
            x = r.choice([some_float(r, single), some_float(r, single), f32(float(r.choice([lo, hi])))])
            n = 0 if math.isnan(x) else min(max(int(x), lo), hi) if math.isfinite(x) else hi if x > 0 else lo
            c.op(f"print!(\"{{}} \", {lit_float(x, single)} as {t})", str(n))
        elif o == "compare":
            c.op(f"let a = {A}\nlet b = {B}\nprint!(\"{{}} {{}} {{}} \", a < b, a == b, a >= b)",
                 " ".join(str(x).lower() for x in (a < b, a == b, a >= b)))
    if r.random() < 0.1:
        c.panic(f"let a = {lit_int(some_int(r, t), t)}\nlet zero = {lit_int(0, t)} & a\nlet z = zero ^^ zero\n"
                f"print!(\"{{}}\", a {r.choice(['/', '%'])} z)")
    return c


def floats_case(r):
    """`Float`'s methods whose answer IEEE 754 gives exactly, to the bit."""
    c = Case(r, "floats")
    single = r.random() < 0.6
    t, fit = ("f32", f32) if single else ("f64", lambda x: x)
    word = lambda x: "NaN" if math.isnan(x) else f"{bits_of(x, single):x}"

    def put(code, want):
        c.op(f"let r = {code}\nif r.is_nan() {{ print!(\"NaN \") }} else {{ print!(\"{{:x}} \", r.to_bits()) }}", word(want))

    def away(x):
        n = fractions.Fraction(abs(x)) + fractions.Fraction(1, 2)
        return math.copysign(float(n.numerator // n.denominator), x)

    for _ in range(r.randrange(10, 24)):
        x, y = some_float(r, single), some_float(r, single)
        X, Y = lit_float(x, single), lit_float(y, single)
        o = r.choice(["whole", "whole", "sqrt", "abs", "min", "rem", "sum", "class", "cmp", "fract", "euclid", "narrow"])
        if o == "whole" and math.isfinite(x):
            put(f"{X}.floor()", math.copysign(float(math.floor(x)), x) if math.floor(x) == 0 else float(math.floor(x)))
            put(f"{X}.ceil()", math.copysign(float(math.ceil(x)), x))
            put(f"{X}.trunc()", math.copysign(float(math.trunc(x)), x))
            put(f"{X}.round()", away(x))
        elif o == "sqrt":
            put(f"{X}.sqrt()", x if x == 0 else math.nan if x < 0 or math.isnan(x) else fit(math.sqrt(x)))
        elif o == "abs":
            put(f"{X}.abs()", abs(x))
            if not math.isnan(x):
                put(f"{X}.sign()", float((x > 0) - (x < 0)))
        elif o == "min" and not math.isnan(x + y) and x != y:
            put(f"{X}.min({Y})", min(x, y))
            put(f"{X}.max({Y})", max(x, y))
        elif o == "rem":
            put(f"{X} % {Y}", math.nan if math.isnan(x) or math.isnan(y) or math.isinf(x) or y == 0 else math.fmod(x, y))
        elif o == "sum" and math.isfinite(x) and math.isfinite(y):
            put(f"{X} + {Y}", add(x, y, fit, 1))
            put(f"{X} - {Y}", add(x, y, fit, -1))
            put(f"{X} * {Y}", fit(x * y))
            if y:
                put(f"{X} / {Y}", divide(x, y, fit))
        elif o == "class":
            c.op(f"print!(\"{{}} {{}} \", {X}.is_nan(), {X}.is_finite())",
                 f"{str(math.isnan(x)).lower()} {str(math.isfinite(x)).lower()}")
        elif o == "cmp":
            key = lambda v: (math.isnan(v), 0 if math.isnan(v) else v)
            c.op(f"let a = {X}\nlet b = {Y}\nprint!(\"{{}} {{}} {{}} \", a < b, a.cmp(&b) == Ordering::Less, a.eq(&b))",
                 f"{str(x < y).lower()} {str(key(x) < key(y)).lower()} {str(key(x) == key(y)).lower()}")
        elif o == "fract" and math.isfinite(x):
            c.op(f"let r = {X}.fract()\nprint!(\"{{}} \", r >= 0 && r < 1)", "true")
        elif o == "euclid" and math.isfinite(x) and math.isfinite(y) and y:
            c.op(f"let r = {X}.rem_euclid({Y})\nprint!(\"{{}} \", r >= 0 && r < {Y}.abs())", "true")
            a, b = sorted([x, y])
            if a != b and math.isfinite(fit(b - a)):
                z = some_float(r, single)
                if math.isfinite(z) and abs(z) < 1e30:
                    c.op(f"let a = {lit_float(a, single)}\nlet b = {lit_float(b, single)}\nlet r = {lit_float(z, single)}.wrap(a, b)\n"
                         "print!(\"{} \", r >= a && r < b)", "true")
        elif o == "narrow":
            z = some_float(r, False)
            c.op(f"let r = {lit_float(z, False)} as f32\nif r.is_nan() {{ print!(\"NaN \") }} else {{ print!(\"{{:x}} \", r.to_bits()) }}",
                 "NaN" if math.isnan(z) else f"{bits_of(f32(z), True):x}")
    return c


def curves_case(r):
    """`Float`'s methods for motion and angles, within a tolerance."""
    c = Case(r, "curves")
    single = r.random() < 0.7
    t = "f32" if single else "f64"
    lit_ = lambda x: f"({plain(repr(x))} as {t})"
    tau, small = 2 * math.pi, TOLERANCE if single else 1e-13
    for _ in range(r.randrange(10, 24)):
        x, a, b = (f32(round(r.uniform(-20, 20), r.randrange(4))) for _ in range(3))
        k = f32(r.choice([0.0, 1.0, 0.5, round(r.uniform(-0.5, 1.5), 3)]))
        lo, hi = min(a, b), max(a, b)
        span = hi - lo

        def put(code, want, scale=20.0):
            c.op(f"let x = {lit_(x)}\nlet a = {lit_(a)}\nlet b = {lit_(b)}\nlet k = {lit_(k)}\nprint!(\"{{}} \", {code})",
                 Near([want], small * scale))

        def turned(got, want, whole):
            """Both ends of a turn are one place: how far apart they are, round it."""
            put(f"({got} - {lit_(want)} + {lit_(whole * 1.5)}) % {lit_(whole)}", whole / 2, 60)

        o = r.choice(["lerp", "inverse", "remap", "smooth", "towards", "euclid", "wrap", "pong", "angle", "lerp_angle", "near",
                      "degrees", "clamp"])
        if o == "lerp":
            put("a.lerp(b, k)", a + (b - a) * k)
        elif o == "clamp":
            put("x.clamp(a.min(b), a.max(b))", min(max(x, lo), hi), 0)
        elif o == "inverse" and span > 0.1:
            put("x.inverse_lerp(a, b)", (x - a) / (b - a), 400 / span)
        elif o == "remap" and span > 0.1:
            put("x.remap(a, b, 3, k)", 3 + (k - 3) * (x - a) / (b - a), 2000 / span)
        elif o == "smooth" and span > 0.1:
            s = min(max((x - lo) / span, 0), 1)
            put("x.smoothstep(a.min(b), a.max(b))", s * s * (3 - 2 * s), 200 / span)
        elif o == "towards":
            step = abs(k)
            put("a.move_towards(b, k.abs())", b if abs(b - a) <= step else a + math.copysign(step, b - a))
        elif o == "euclid" and abs(b) > 0.1:
            c.op(f"print!(\"{{}} \", {lit_(x)}.rem_euclid({lit_(b)}))", Near([x - abs(b) * math.floor(x / abs(b))], small))
        elif o == "wrap" and span > 0.1:
            turned("x.wrap(a.min(b), a.max(b))", lo + (x - lo) % span, span)
        elif o == "pong" and span > 0.1:
            m = x % (2 * span)
            put("x.ping_pong((b - a).abs())", m if m <= span else 2 * span - m, 60)
        elif o == "angle":
            turned("a.angle_difference(b)", (b - a + math.pi) % tau - math.pi, tau)
            c.op(f"let d = {lit_(a)}.angle_difference({lit_(b)})\nprint!(\"{{}} \", d >= -3.1415928 && d < 3.1415928)", "true")
        elif o == "lerp_angle":
            d = (b - a + math.pi) % tau - math.pi
            if abs(abs(d) - math.pi) > 0.01:
                turned("a.lerp_angle(b, k)", a + d * k, tau)
        elif o == "near":
            e = abs(a - b) + r.choice([-0.01, 0.01])
            c.op(f"print!(\"{{}} \", {lit_(a)}.approx_eq({lit_(b)}, {lit_(e)}))", str(abs(a - b) <= e).lower())
        elif o == "degrees":
            put("x.to_radians()", math.radians(x), 1)
            put("x.to_degrees()", math.degrees(x), 1200)
    return c


def add(x, y, fit, sign):
    y = sign * y
    try:
        return fit(x + y)
    except OverflowError:
        return math.copysign(math.inf, x)


def divide(x, y, fit):
    try:
        return fit(x / y)
    except OverflowError:
        return math.copysign(math.inf, x) * math.copysign(1, y)


# --- vectors, quaternions, matrices ---

# Of the largest number that went in or came out: about forty roundings of an `f32`.
TOLERANCE = 5e-6


def dot(a, b):
    return sum(x * y for x, y in zip(a, b))


def size(v):
    return math.sqrt(dot(v, v))


def plus(a, b, k=1):
    return [x + k * y for x, y in zip(a, b)]


def scaled(a, k):
    return [x * k for x in a]


def unit(v):
    return scaled(v, 1 / size(v)) if size(v) else v


def cross(a, b):
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]


def turn(axis, angle):
    """Rodrigues' formula, as a 3 by 3 matrix of rows."""
    x, y, z = unit(axis)
    c, s, k = math.cos(angle), math.sin(angle), 1 - math.cos(angle)
    return [[c + x * x * k, x * y * k - z * s, x * z * k + y * s],
            [y * x * k + z * s, c + y * y * k, y * z * k - x * s],
            [z * x * k - y * s, z * y * k + x * s, c + z * z * k]]


def times(a, b):
    return [[sum(a[i][k] * b[k][j] for k in range(len(b))) for j in range(len(b[0]))] for i in range(len(a))]


def apply(m, v):
    return [dot(row, v) for row in m]


def four(m, t=(0, 0, 0)):
    return [m[i] + [t[i]] for i in range(3)] + [[0, 0, 0, 1]]


def columns(m):
    return [m[i][j] for j in range(4) for i in range(4)]


def inverse(m):
    """By elimination over fractions: the exact inverse of what the `f32`s are."""
    a = [[fractions.Fraction(x) for x in row] + [fractions.Fraction(i == j) for j in range(4)] for i, row in enumerate(m)]
    det = fractions.Fraction(1)
    for i in range(4):
        p = max(range(i, 4), key=lambda k: abs(a[k][i]))
        if a[p][i] == 0:
            return None, 0.0
        if p != i:
            a[i], a[p], det = a[p], a[i], -det
        det *= a[i][i]
        a[i] = [x / a[i][i] for x in a[i]]
        for k in range(4):
            if k != i:
                a[k] = [x - a[k][i] * y for x, y in zip(a[k], a[i])]
    return [[float(x) for x in row[4:]] for row in a], float(det)


def quat_matrix(q):
    x, y, z, w = q
    return [[1 - 2 * (y * y + z * z), 2 * (x * y - w * z), 2 * (x * z + w * y)],
            [2 * (x * y + w * z), 1 - 2 * (x * x + z * z), 2 * (y * z - w * x)],
            [2 * (x * z - w * y), 2 * (y * z + w * x), 1 - 2 * (x * x + y * y)]]


def quat_turn(axis, angle):
    n, s = unit(axis), math.sin(angle / 2)
    return [n[0] * s, n[1] * s, n[2] * s, math.cos(angle / 2)]


def quat_times(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]


def quat_told(q):
    """As `say_q`: the one of the two whose largest part is positive."""
    at = 0
    for i in range(1, 4):
        if abs(q[i]) > abs(q[at]) + 0.01:
            at = i
    return scaled(q, -1 if q[at] < 0 else 1)


def sure(q):
    """Whether the sign `say_q` picks is not a matter of rounding."""
    at = 0
    for i in range(1, 4):
        if abs(abs(q[i]) - abs(q[at]) - 0.01) < 1e-3:
            return False
        if abs(q[i]) > abs(q[at]) + 0.01:
            at = i
    return abs(q[at]) > 1e-3


def vec(v):
    """A vector's literal, and its parts as the `f32`s they are."""
    names = "xyzw"
    return f"Vec{len(v)}{{ " + ", ".join(f"{names[i]}: {plain(repr(x))}" for i, x in enumerate(v)) + " }"


def some_vec(r, n, big=10.0):
    how = r.random()
    if how < 0.05:
        return [0.0] * n
    if how < 0.2:
        v = [0.0] * n
        v[r.randrange(n)] = r.choice([1.0, -1.0])
        return v
    k = r.choice([1.0, big, 0.01, 1000.0]) if big > 1 else 1.0
    return [f32(round(r.uniform(-k, k), 4)) for _ in range(n)]


def some_axis(r):
    while size(v := [f32(round(r.uniform(-1, 1), 3)) for _ in range(3)]) < 0.1:
        pass
    return v


def some_angle(r):
    return f32(r.choice([0.0, 1e-4, 0.5, round(r.uniform(-7, 7), 4), round(r.uniform(-3.1, 3.1), 4), math.pi, math.pi / 2, -math.pi / 2,
                         3.1415, 2 * math.pi]))


def vectors_case(r):
    c = Case(r, "vectors")
    for _ in range(r.randrange(8, 18)):
        n = r.choice([2, 3, 4])
        say, a, b = f"say_v{n}", some_vec(r, n), some_vec(r, n)
        if r.random() < 0.2:
            b = [f32(x * r.choice([1, 1, -1]) + r.uniform(-1, 1) * 10 ** r.uniform(-6, -1)) for x in a]
        A, B, t = vec(a), vec(b), f32(round(r.uniform(-0.2, 1.2), 3))
        big = max(map(abs, a + b + [1e-3]))

        def put(code, want, scale=big):
            c.op(f"let a = {A}\nlet b = {B}\n{say}({code})" if isinstance(want, list) else
                 f"let a = {A}\nlet b = {B}\nprint!(\"{{}} \", {code})",
                 Near(want if isinstance(want, list) else [want], TOLERANCE * scale))

        every = ["add", "mul", "dot", "length", "unit", "lerp", "ends", "clamp", "steps", "project", "whole", "equal"]
        o = r.choice(every + (["cross", "cross", "turned", "slerp", "slerp", "angle", "signed", "reflect", "refract"] if n == 3 else
                              ["perp", "turned2", "angle2", "reflect", "refract"] if n == 2 else []))
        if o == "add":
            put("a + b", plus(a, b))
            put("a - b", plus(a, b, -1))
        elif o == "mul":
            put("a * b", [x * y for x, y in zip(a, b)], big * big)
            put(f"a * {t}", scaled(a, t))
            put(f"{t} * a", scaled(a, t))
            put("-a", scaled(a, -1))
            if all(abs(x) > 1e-3 for x in b):
                put("a / b", [x / y for x, y in zip(a, b)], big / min(map(abs, b)))
        elif o == "dot":
            put("a.dot(b)", dot(a, b), big * big)
        elif o == "length":
            put("a.length()", size(a))
            put("a.length_squared()", dot(a, a), big * big)
            put("a.distance(b)", size(plus(a, b, -1)))
            put("a.distance_squared(b)", size(plus(a, b, -1)) ** 2, big * big * 4)
        elif o == "unit":
            put("a.normalized()", unit(a), 1)
        elif o == "lerp":
            put(f"a.lerp(b, {t})", plus(scaled(a, 1 - t), scaled(b, t)))
        elif o == "ends":
            put("a.min(b)", [min(x, y) for x, y in zip(a, b)], 0)
            put("a.max(b)", [max(x, y) for x, y in zip(a, b)], 0)
            put("a.abs()", [abs(x) for x in a], 0)
        elif o == "whole":
            put("a.floor()", [math.floor(x) for x in a], 0)
            put("a.ceil()", [math.ceil(x) for x in a], 0)
            put("a.sign()", [(x > 0) - (x < 0) for x in a], 0)
        elif o == "clamp":
            most = f32(round(r.uniform(0, big * 1.5), 3))
            put(f"a.clamp_length({most})", scaled(a, min(1, most / size(a))) if size(a) else a)
            lo, hi = [min(x, y) for x, y in zip(b, a[::-1])], [max(x, y) for x, y in zip(b, a[::-1])]
            put(f"a.clamp({vec(lo)}, {vec(hi)})", [min(max(x, l), h) for x, l, h in zip(a, lo, hi)], 0)
        elif o == "steps":
            step, d = f32(round(r.uniform(0, big), 3)), plus(b, a, -1)
            put(f"a.move_towards(b, {step})", b if size(d) <= step else plus(a, d, step / size(d)))
        elif o == "project" and size(b) > 0.05:
            along = scaled(b, dot(a, b) / dot(b, b))
            put("a.project_onto(b)", along, 3 * big * max(1, size(a) / size(b)))
            put("a.reject_from(b)", plus(a, along, -1), 3 * big * max(1, size(a) / size(b)))
        elif o == "equal":
            c.op(f"let a = {A}\nlet b = {B}\nprint!(\"{{}} {{}} {{}} \", a == b, a == a, a.approx_eq(b, {big * 3:.4f}))",
                 f"{str(a == b).lower()} true true")
        elif o == "cross":
            put("a.cross(b)", cross(a, b), big * big)
        elif o == "perp":
            put("a.perp()", [-a[1], a[0]], 0)
            put("a.perp_dot(b)", a[0] * b[1] - a[1] * b[0], big * big)
        elif o == "turned":
            angle, axis = some_angle(r), some_axis(r)
            put(f"a.rotated({vec(axis)}, {angle})", apply(turn(axis, angle), a), 2 * big)
        elif o == "turned2":
            angle = some_angle(r)
            co, si = math.cos(angle), math.sin(angle)
            put(f"a.rotated({angle})", [a[0] * co - a[1] * si, a[0] * si + a[1] * co], 2 * big)
        elif o in ("angle", "angle2", "signed") and size(a) > 1e-3 and size(b) > 1e-3:
            u, v = unit(a), unit(b)
            if o == "angle2":
                put("a.angle()", math.atan2(a[1], a[0]), 1 if abs(a[1]) > 1e-3 or a[0] > 0 else 0.5)
                turned = math.atan2(u[0] * v[1] - u[1] * v[0], dot(u, v))
                if abs(turned) < 3.14:
                    put("a.angle_to(b)", turned, 2)
            else:
                angle = math.atan2(size(cross(u, v)), dot(u, v))
                put("a.angle_to(b)", angle, 4)
                axis = some_axis(r)
                side = dot(cross(u, v), unit(axis))
                if o == "signed" and abs(side) > 1e-3:
                    put(f"a.signed_angle_to(b, {vec(axis)})", math.copysign(angle, side), 4)
        elif o == "slerp" and size(a) > 1e-2 and size(b) > 1e-2:
            u, v = unit(a), unit(b)
            d = max(-1, min(1, dot(u, v)))
            angle = math.atan2(size(cross(u, v)), d)
            if angle < 3.1 and 0 <= t <= 1:
                across = unit(plus(v, u, -d)) if angle > 1e-6 else [0, 0, 0]
                long = size(a) + (size(b) - size(a)) * t
                want = [(x * math.cos(angle * t) + y * math.sin(angle * t)) * long for x, y in zip(u, across)]
                put(f"a.slerp(b, {t})", want, 8 * big)
        elif o in ("reflect", "refract") and size(b) > 1e-2:
            m = [f32(x) for x in unit(b)]
            if o == "reflect":
                put(f"a.reflect({vec(m)})", plus(a, m, -2 * dot(a, m)), 4 * big)
            elif size(a) > 1e-2:
                v, eta = [f32(x) for x in unit(a)], f32(r.choice([0.66, 1.0, 1.5]))
                d = dot(v, m)
                k = 1 - eta * eta * (1 - d * d)
                if d < 0 and abs(k) > 0.01:
                    want = plus(scaled(v, eta), m, -(eta * d + math.sqrt(k))) if k > 0 else [0.0] * n
                    put(f"{vec(v)}.refract({vec(m)}, {eta})", want, 30)
    return c


def quat_lit(q):
    return "Quat{ " + ", ".join(f"{k}: {plain(repr(x))}" for k, x in zip("xyzw", q)) + " }"


def some_quat(r):
    return [f32(x) for x in quat_turn(some_axis(r), some_angle(r))]


def quats_case(r):
    c = Case(r, "quats")
    for _ in range(r.randrange(8, 18)):
        q, p, v = some_quat(r), some_quat(r), some_vec(r, 3)
        if r.random() < 0.3:
            # A small step from the first, as a game turning a little each frame has.
            p = [f32(x) for x in quat_times(q, quat_turn(some_axis(r), 10 ** r.uniform(-6, -1)))]
        axis, angle, t = some_axis(r), some_angle(r), f32(round(r.uniform(0, 1), 3))
        big = max(map(abs, v + [1e-3]))
        head = f"let q = {quat_lit(q)}\nlet p = {quat_lit(p)}\nlet v = {vec(v)}\n"

        def rotation(code, want, k=4):
            if sure(want):
                c.op(f"{head}say_q({code})", Near(quat_told(want), TOLERANCE * k))

        o = r.choice(["axis", "times", "rotate", "matrix", "from_matrix", "euler", "to_euler", "to_axis", "inverse", "angle", "slerp",
                      "slerp", "towards", "lerp", "arc", "unit"])
        if o == "axis":
            rotation(f"Quat::from_axis_angle({vec(axis)}, {angle})", quat_turn(axis, angle))
        elif o == "times":
            rotation("q * p", quat_times(q, p))
            c.op(f"{head}say_v3((q * p) * v)", Near(apply(quat_matrix(quat_times(q, p)), v), TOLERANCE * 8 * big))
        elif o == "rotate":
            c.op(f"{head}say_v3(q.rotate(v))\nsay_v3(q * v)", Near(apply(quat_matrix(q), v) * 2, TOLERANCE * 4 * big))
        elif o == "matrix":
            c.op(f"{head}say_m(q.to_mat4())", Near(columns(four(quat_matrix(q))), TOLERANCE * 2))
        elif o == "from_matrix":
            rotation("Quat::from_mat4(q.to_mat4())", q, 8)
        elif o == "euler":
            x, y, z = some_angle(r), some_angle(r), some_angle(r)
            m = times(times(turn([0, 1, 0], y), turn([1, 0, 0], x)), turn([0, 0, 1], z))
            c.op(f"say_m(Quat::from_euler({x}, {y}, {z}).to_mat4())", Near(columns(four(m)), TOLERANCE * 4))
        elif o == "to_euler":
            # Not the angles, which are not the only ones, but the rotation they make.
            c.op(f"{head}let (x, y, z) = q.to_euler()\nsay_m(Quat::from_euler(x, y, z).to_mat4())\n"
                 "print!(\"{} \", x.abs() <= 1.5708)",
                 Mixed(columns(four(quat_matrix(q))), TOLERANCE * 200, ["true"]))
        elif o == "to_axis":
            rotation("Quat::from_axis_angle(q.to_axis_angle().0, q.to_axis_angle().1)", q, 8)
            c.op(f"{head}let a = q.to_axis_angle().1\nprint!(\"{{}} \", a >= 0 && a < 6.2832)", "true")
        elif o == "inverse":
            k = f32(r.choice([1.0, 0.5, 3.0]))
            scaled_q = [f32(x * k) for x in q]
            c.op(f"let q = {quat_lit(scaled_q)}\nlet i = q.inverse() * q\nprint!(\"{{}} {{}} {{}} {{}} \", i.x, i.y, i.z, i.w)",
                 Near([0, 0, 0, 1], TOLERANCE))
            rotation("q.conjugate()", [-q[0], -q[1], -q[2], q[3]])
        elif o == "angle":
            c.op(f"{head}print!(\"{{}} \", q.angle_to(p))", Near([between(q, p)], TOLERANCE * 2))
        elif o in ("slerp", "towards"):
            whole = between(q, p)
            if whole > math.pi - 0.02:
                continue
            if o == "slerp":
                rotation(f"q.slerp(p, {t})", part_way(q, p, t), 20)
            else:
                step = f32(r.choice([round(r.uniform(0, 3), 3), whole / 2, whole / 4]))
                rotation(f"q.rotate_towards(p, {step})", p if step >= whole else part_way(q, p, step / whole), 20)
        elif o == "lerp":
            k = -t if dot(q, p) < 0 else t
            if abs(dot(q, p)) > 0.05:
                rotation(f"q.lerp(p, {t})", unit(plus(scaled(q, 1 - t), scaled(p, k))), 20)
        elif o == "arc":
            a, b = [f32(x) for x in unit(some_axis(r))], [f32(x) for x in unit(some_axis(r))]
            b = r.choice([b, b, a, scaled(a, -1), [f32(x) for x in unit(plus(a, b, 0.001))], [f32(x) for x in unit(plus(scaled(a, -1), b, 0.001))],
                          [f32(x) for x in unit(plus(scaled(a, -1), b, 0.01))]])
            c.op(f"say_v3(Quat::from_rotation_arc({vec(a)}, {vec(b)}).rotate({vec(a)}))", Near(b, TOLERANCE * 20))
        elif o == "unit":
            z = [f32(x * 3) for x in q]
            c.op(f"let q = {quat_lit(z)}\nprint!(\"{{}} \", q.length())\nsay_q(q.normalized())" if sure(q) else "print!(\"3 0 0 0 0\")",
                 Near([size(z)] + quat_told(unit(z)), TOLERANCE * 3) if sure(q) else Near([3, 0, 0, 0, 0], 0))
    return c


class Mixed(Near):
    """Numbers within a tolerance, then words."""

    def __init__(self, values, tolerance, words):
        super().__init__(values, tolerance)
        self.words = words

    def meets(self, said):
        n = len(self.values)
        said = said.split()
        return said[n:] == self.words and super().meets(" ".join(said[:n]))


def between(q, p):
    """The angle between two rotations: by its sine too, which is exact where its cosine is not."""
    q, p = unit(q), unit(p)
    d = quat_times([-q[0], -q[1], -q[2], q[3]], p)
    return 2 * math.atan2(size(d[:3]), abs(d[3]))


def part_way(q, p, t):
    q, p = unit(q), unit(p)
    d = quat_times([-q[0], -q[1], -q[2], q[3]], p)
    if d[3] < 0:
        d = scaled(d, -1)
    angle = 2 * math.atan2(size(d[:3]), d[3])
    return q if angle < 1e-12 else quat_times(q, quat_turn(d[:3], angle * t))


def matrix_lit(m):
    return "Mat4{ cols: [" + ", ".join(vec([m[i][j] for i in range(4)]) for j in range(4)) + "] }"


def matrices_case(r):
    c = Case(r, "matrices")

    def some_matrix():
        """Of a kind a game has: placed, turned and scaled; a projection; or anything at all."""
        how = r.random()
        if how < 0.6:
            s = [round(r.uniform(0.3, 3), 2) * r.choice([1, 1, 1, -1]) for _ in range(3)]
            m = turn(some_axis(r), some_angle(r))
            m = four([[m[i][j] * s[j] for j in range(3)] for i in range(3)], [round(r.uniform(-20, 20), 2) for _ in range(3)])
        else:
            m = [[round(r.uniform(-4, 4), 2) for _ in range(4)] for _ in range(4)]
        return [[f32(x) for x in row] for row in m]

    for _ in range(r.randrange(6, 14)):
        a, b, v = some_matrix(), some_matrix(), some_vec(r, 3)
        big, wide = max(abs(x) for row in a for x in row), max(abs(x) for row in b for x in row)
        reach = max(map(abs, v + [1]))
        head = f"let a = {matrix_lit(a)}\nlet b = {matrix_lit(b)}\nlet v = {vec(v)}\n"
        o = r.choice(["times", "apply", "inverse", "inverse", "inverse", "none", "det", "transpose", "sum", "compose", "decompose", "look",
                      "look", "persp", "persp", "ortho", "ortho", "turns", "place"])
        if o == "times":
            c.op(f"{head}say_m(a * b)", Near(columns(times(a, b)), TOLERANCE * 4 * big * wide))
        elif o == "apply":
            c.op(f"{head}say_v3(a.transform_point(v))\nsay_v3(a.transform_vector(v))\nsay_v4(a * v.extend(1))",
                 Near(apply(a, v + [1])[:3] + apply(a, v + [0])[:3] + apply(a, v + [1]), TOLERANCE * 4 * big * reach))
        elif o == "inverse":
            i, det = inverse(a)
            if i is None:
                continue
            large = max(abs(x) for row in i for x in row)
            # What an `f32` inverse can be: the error grows with both matrices' sizes.
            near = TOLERANCE * 4 * large * max(1, big * large)
            c.op(f"{head}if let i = a.inverse() {{ say_m(i) }} else {{ print!(\"none \") }}", Near(columns(i), near))
        elif o == "none":
            k = r.randrange(4)
            a = [[0.0 if i == k else x for i, x in enumerate(row)] for row in a] if r.random() < 0.5 else \
                [[0.0] * 4 if i == k else row for i, row in enumerate(a)]
            c.op(f"let a = {matrix_lit(a)}\nprint!(\"{{}} {{}} \", a.inverse() == none, a.determinant() == 0)", "true true")
        elif o == "det":
            c.op(f"{head}print!(\"{{}} \", a.determinant())", Near([inverse(a)[1]], TOLERANCE * 24 * big ** 4))
        elif o == "transpose":
            c.op(f"{head}say_m(a.transpose())\nsay_v4(a.row(2))\nsay_v4(a.col(1))",
                 Near([x for row in a for x in row] + a[2] + [row[1] for row in a], 0))
        elif o == "sum":
            c.op(f"{head}say_m(a + b)\nsay_m(a - b)\nsay_m(a * 2.5)\nprint!(\"{{}} \", a == a)",
                 Mixed(columns([plus(x, y) for x, y in zip(a, b)]) + columns([plus(x, y, -1) for x, y in zip(a, b)])
                       + [2.5 * x for x in columns(a)], TOLERANCE * (big + wide), ["true"]))
        elif o in ("compose", "decompose"):
            q, s = some_quat(r), [f32(round(r.uniform(0.2, 4), 2)) for _ in range(3)]
            if o == "decompose" and r.random() < 0.3:
                s[0] = -s[0]
            at = [f32(round(r.uniform(-50, 50), 2)) for _ in range(3)]
            turned = quat_matrix(q)
            m = four([[turned[i][j] * s[j] for j in range(3)] for i in range(3)], at)
            made = f"Mat4::compose({vec(at)}, {quat_lit(q)}, {vec(s)})"
            if o == "compose":
                c.op(f"say_m({made})", Near(columns(m), TOLERANCE * 50))
            elif sure(q):
                c.op(f"let (at, q, s) = {made}.decompose()\nsay_v3(at)\nsay_v3(s)\nsay_q(q)",
                     Near(at + s + quat_told(q), TOLERANCE * 50))
        elif o == "look":
            eye, up = [f32(round(r.uniform(-20, 20), 2)) for _ in range(3)], r.choice([[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], some_axis(r)])
            to = plus(eye, [f32(round(r.uniform(-9, 9), 2)) for _ in range(3)])
            to = [f32(x) for x in to]
            f = plus(to, eye, -1)
            if size(f) < 0.5 or size(cross(unit(f), unit(up))) < 0.05:
                continue
            f = unit(f)
            s = unit(cross(f, up))
            u = cross(s, f)
            m = [s + [-dot(s, eye)], u + [-dot(u, eye)], scaled(f, -1) + [dot(f, eye)], [0, 0, 0, 1]]
            c.op(f"say_m(Mat4::look_at({vec(eye)}, {vec(to)}, {vec(up)}))", Near(columns(m), TOLERANCE * 600))
        elif o in ("persp", "ortho"):
            zero = r.random() < 0.5
            near, far = f32(r.choice([0.1, 0.5, 1.0])), f32(r.choice([10.0, 100.0, 1000.0]))
            range_ = f"DepthRange::{'ZeroToOne' if zero else 'MinusOneToOne'}"
            lo = 0.0 if zero else -1.0
            if o == "persp":
                fov, aspect = f32(round(r.uniform(0.3, 2.5), 3)), f32(round(r.uniform(0.5, 2.5), 3))
                y = math.tan(fov / 2)
                made, w, h = f"Mat4::perspective({fov}, {aspect}, {near}, {far}, {range_})", y * aspect, y
                # The corners of what the camera sees go to the corners of the depth range.
                points = [([w * near, h * near, -near], [1, 1, lo]), ([-w * far, -h * far, -far], [-1, -1, 1.0])]
                k = 40
            else:
                x0, y0 = f32(round(r.uniform(-9, 0), 2)), f32(round(r.uniform(-9, 0), 2))
                x1, y1 = f32(round(r.uniform(1, 9), 2)), f32(round(r.uniform(1, 9), 2))
                made = f"Mat4::orthographic({x0}, {x1}, {y0}, {y1}, {near}, {far}, {range_})"
                points = [([x0, y0, -near], [-1, -1, lo]), ([x1, y1, -far], [1, 1, 1.0]),
                          ([(x0 + x1) / 2, (y0 + y1) / 2, -(near + far) / 2], [0, 0, (lo + 1) / 2])]
                k = 20
            code = "\n".join(f"say_v3(m.project_point({vec([f32(x) for x in p])}))" for p, _ in points)
            c.op(f"let m = {made}\n{code}", Near([x for _, want in points for x in want], TOLERANCE * k))
        elif o == "turns":
            angle, which = some_angle(r), r.randrange(4)
            axis = [[1, 0, 0], [0, 1, 0], [0, 0, 1], some_axis(r)][which]
            code = f"Mat4::rotation_{'xyz'[which]}({angle})" if which < 3 else f"Mat4::rotation({vec(axis)}, {angle})"
            c.op(f"say_m({code})", Near(columns(four(turn(axis, angle))), TOLERANCE * 2))
        elif o == "place":
            c.op(f"{head}say_m(Mat4::translation(v) * Mat4::scaling({vec([2.0, 3.0, 0.5])}))",
                 Near(columns(four([[2, 0, 0], [0, 3, 0], [0, 0, 0.5]], v)), 0))
    if r.random() < 0.05:
        c.panic(r.choice(["say_v4(Mat4::identity().row(4))", "say_v4(Mat4::identity().col(4))"]))
    return c


# --- shared ownership, channels, time, paths and files ---

class Shared:
    """Values owned by counted handles: `[value, handles]` each, gone when none is left."""

    def __init__(self):
        self.all = []

    def __iter__(self):
        return iter([v for v, n in self.all if n])

    def make(self, v):
        self.all.append([v, 1])
        return len(self.all) - 1

    def more(self, o):
        if o is not None:
            self.all[o][1] += 1
        return o

    def less(self, o):
        if o is not None:
            self.all[o][1] -= 1

    def there(self, o):
        return o is not None and self.all[o][1] > 0


def rcs_case(r):
    """`Rc`s and `Weak`s of a few values, made, copied, written, put for one another and let go."""
    c = Case(r, "rcs")
    kind = r.choice(KINDS)
    t = kind.name
    m = c.held(kind, Shared())
    rs, ws = [], []
    c.head = [f"let mut rs = List<Rc<{t}>>()", f"let mut ws = List<Weak<{t}>>()"]
    said = lambda o: str(m.all[o][0]) if m.there(o) else "none"
    for _ in range(r.randrange(12, 34)):
        o = r.choice(["make"] * 4 + ["copy"] * 3 + ["put", "put", "null", "pop", "pop", "take", "swap", "moved", "write", "write",
                     "weak", "weak", "weak", "wcopy", "wput", "wpop", "guard", "guard", "wwrite", "clear", "insert", "same"])
        i, j = (r.randrange(len(rs)) if rs else 0 for _ in range(2))
        k, q = (r.randrange(len(ws)) if ws else 0 for _ in range(2))
        v = some_n(r, kind, 9999)
        if o == "make":
            rs.append(m.make(v))
            c.op(f"rs.push(Rc<{t}>({kind.mk(v)}))")
        elif o == "clear":
            if r.random() < 0.3:
                for x in rs:
                    m.less(x)
                rs = []
                c.op("rs.clear()")
        elif o in ("wcopy", "wput", "wpop", "guard", "wwrite"):
            if not ws:
                continue
            if o == "wcopy":
                ws.append(ws[k])
                c.op(f"ws.push(ws[{k}].clone())")
            elif o == "wput":
                ws[k] = ws[q]
                c.op(f"ws[{k}] = ws[{q}].clone()")
            elif o == "wpop":
                ws.pop(k)
                c.op(f"let _ = ws.remove_at({k})")
            elif o == "guard":
                rs.append(m.more(ws[k]) if m.there(ws[k]) else None)
                c.op(f"rs.push(ws[{k}].guard())\nprint!(\"{{}} \", ws[{k}] == null)", str(rs[-1] is None).lower())
            else:
                if m.there(ws[k]):
                    m.all[ws[k]][0] = v
                c.op(f"if let &mut x = ws[{k}] {{ x = {kind.mk(v)} }} else {{ print!(\"none \") }}",
                     "" if m.there(ws[k]) else "none")
        elif not rs:
            continue
        elif o == "copy":
            rs.append(m.more(rs[i]))
            c.op(f"rs.push(rs[{i}].clone())")
        elif o == "insert":
            rs.insert(j, m.more(rs[i]))
            c.op(f"let one = rs[{i}].clone()\nrs.insert_at({j}, one)")
        elif o == "put":
            m.more(rs[j])
            m.less(rs[i])
            rs[i] = rs[j]
            c.op(f"rs[{i}] = rs[{j}].clone()")
        elif o == "null":
            m.less(rs[i])
            rs[i] = None
            c.op(f"rs[{i}] = null")
        elif o == "pop":
            was = rs.pop(i)
            n = m.all[was][1] if was is not None else 0
            m.less(was)
            c.op(f"let one = rs.remove_at({i})\nprint!(\"{{}} \", one.count())", str(n))
        elif o == "take":
            was, rs[i] = rs[i], None
            n = said(was)
            m.less(was)
            c.op(f"let one = take(&mut rs[{i}])\nif let &x = one {{ print!(\"{{}} \", x.n()) }} else {{ print!(\"none \") }}\n"
                 f"print!(\"{{}} \", rs[{i}] == null)", f"{n} true")
        elif o == "swap":
            if len(rs) > 1:
                rs[i], rs[j] = rs[j], rs[i]
                c.op(f"rs.swap({i}, {j})")
        elif o == "moved":
            was = rs.pop()
            rs.append(was)
            c.op(f"let one = rs.pop() or return\nlet two = one\nrs.push(two)")
        elif o == "write":
            if m.there(rs[i]):
                m.all[rs[i]][0] = v
            c.op(f"if let &mut x = rs[{i}] {{ x = {kind.mk(v)} }} else {{ print!(\"none \") }}", "" if m.there(rs[i]) else "none")
        elif o == "weak":
            ws.append(rs[i])
            c.op(f"ws.push(Weak(&rs[{i}]))")
        elif o == "same":
            c.op(f"if let &x = rs[{i}] {{\n    let y = rs[{j}] or return\n    print!(\"{{}} {{}} \", x.n(), y.n())\n}}"
                 if rs[j] is not None else f"print!(\"{{}} \", rs[{j}] == null)",
                 ("" if rs[i] is None else f"{said(rs[i])} {said(rs[j])}") if rs[j] is not None else "true")
        what = r.randrange(3)
        if what == 0:
            c.op("for &one in rs { if let &x = one { print!(\"{} \", x.n()) } else { print!(\"none \") } }", shown(map(said, rs)))
        elif what == 1:
            c.op("for &one in ws { if let &x = one { print!(\"{} \", x.n()) } else { print!(\"none \") } }", shown(map(said, ws)))
        elif rs:
            i = r.randrange(len(rs))
            strong, weak = (m.all[rs[i]][1], ws.count(rs[i])) if rs[i] is not None else (0, 0)
            c.op(f"print!(\"{{}} {{}} \", rs[{i}].count(), rs[{i}].weak_count())", f"{strong} {weak}")
    return c


class Tree(Shared):
    """Nodes that own others: letting go of the last handle to one lets go of its own."""

    def __init__(self):
        super().__init__()
        self.kids, self.up = {}, {}

    def grow(self, v):
        o = self.make(v)
        self.kids[o], self.up[o] = [], None
        return o

    def less(self, o):
        todo = [o]
        while todo:
            o = todo.pop()
            if o is None:
                continue
            self.all[o][1] -= 1
            if not self.all[o][1]:
                todo += self.kids[o]
                self.kids[o] = []

    def total(self, o):
        return self.all[o][0] + sum(map(self.total, self.kids[o]))


def trees_case(r):
    """Nodes that own their children by `Rc` and know their parent by `Weak`, never in a ring."""
    c = Case(r, "trees")
    loud = next(k for k in KINDS if k.name == "Loud")
    m = c.held(loud, Tree())
    ns = []
    c.head = ["let mut ns = List<Rc<Node>>()"]
    for _ in range(r.randrange(12, 34)):
        o = r.choice(["make"] * 4 + ["adopt"] * 5 + ["let go"] * 3 + ["orphan", "orphan", "up", "sum", "sum", "first", "deep"])
        i, j = (r.randrange(len(ns)) if ns else 0 for _ in range(2))
        v = r.randrange(100)
        if o == "make":
            ns.append(m.grow(v))
            c.op(f"ns.push(Rc(Node{{ v: mk<Loud>({v}) }}))")
        elif o == "deep":
            n = r.choice([2, 5, 300])
            top = below = None
            for d in range(n):
                top = m.grow(d % 100)
                if below is not None:
                    m.kids[top].append(below)
                    m.up[below] = top
                below = top
            ns.append(top)
            c.op(f"let mut top = Rc(Node{{ v: mk<Loud>(0) }})\nfor d in 1..{n} {{\n    let mut over = Rc(Node{{ v: mk<Loud>(d % 100) }})\n"
                 "    if let &mut x = top { x.up = Weak(&over) }\n    if let &mut x = over { x.kids.push(top) }\n    top = over\n}\nns.push(top)")
        elif not ns:
            continue
        elif o == "adopt":
            # One made later owns one made earlier, so that no ring is made.
            i, j = (i, j) if ns[i] > ns[j] else (j, i)
            if ns[i] == ns[j]:
                continue
            m.kids[ns[i]].append(m.more(ns[j]))
            m.up[ns[j]] = ns[i]
            c.op(f"let kid = ns[{j}].clone()\nlet over = Weak(&ns[{i}])\nif let &mut x = ns[{i}] {{ x.kids.push(kid) }}\n"
                 f"if let &mut x = ns[{j}] {{ x.up = over }}")
        elif o == "let go":
            m.less(ns.pop(i))
            c.op(f"let _ = ns.remove_at({i})")
        elif o == "orphan":
            kids = m.kids[ns[i]]
            if r.random() < 0.5 and kids:
                m.less(kids.pop())
                c.op(f"if let &mut x = ns[{i}] {{ let _ = x.kids.pop() }}")
            else:
                m.kids[ns[i]] = []
                for k in kids:
                    m.less(k)
                c.op(f"if let &mut x = ns[{i}] {{ x.kids.clear() }}")
        elif o == "up":
            up = m.up[ns[i]]
            c.op(f"if let &x = ns[{i}] {{\n    if let &u = x.up {{ print!(\"{{}} \", u.v.n()) }} else {{ print!(\"none \") }}\n}}",
                 str(m.all[up][0]) if m.there(up) else "none")
        elif o == "sum":
            c.op(f"if let &x = ns[{i}] {{ print!(\"{{}} \", sum_of(&x)) }}", str(m.total(ns[i])))
        elif o == "first":
            # The first child takes its parent's place, which may drop the parent under it.
            kids = m.kids[ns[i]]
            if not kids:
                continue
            was, ns[i] = ns[i], m.more(kids[0])
            m.less(was)
            c.op(f"let mut one: Rc<Node> = null\nif let &x = ns[{i}] {{ one = x.kids[0].clone() }}\nns[{i}] = one")
        if ns:
            i = r.randrange(len(ns))
            c.op(f"print!(\"{{}} \", ns[{i}].count())", str(m.all[ns[i]][1]))
    return c


def channels_case(r):
    """One thread at both ends of a channel: what is sent is received, in order, or dropped with it."""
    c = Case(r, "channels")
    kind = r.choice(KINDS)
    t = kind.name
    q = c.held(kind, [])
    senders, open_ = 1, True
    c.head = [f"let (tx, end_of_it) = channel<{t}>()", f"let mut rx: Receiver<{t}>? = end_of_it",
              f"let mut txs = List<Sender<{t}>>()", "txs.push(tx)"]
    for _ in range(r.randrange(8, 30)):
        o = r.choice(["send"] * 6 + ["try"] * 4 + ["recv"] * 4 + ["copy", "copy", "gone", "gone", "many", "close"])
        i = r.randrange(senders) if senders else 0
        v = some_n(r, kind, 9999)
        if o in ("send", "many", "copy", "gone") and not senders:
            continue
        if o == "send":
            if open_:
                q.append(v)
            c.op(f"print!(\"{{}} \", txs[{i}].send({kind.mk(v)}))", str(open_).lower())
        elif o == "many":
            n = few(r)
            if open_:
                q += range(n)
            c.op(f"let mut n = 0\nfor i in 0..{n} {{ if txs[i as usize % txs.len()].send(mk<{t}>(i)) {{ n += 1 }} }}\nprint!(\"{{}} \", n)",
                 str(n if open_ else 0))
        elif o == "copy":
            senders += 1
            c.op(f"txs.push(txs[{i}].clone())")
        elif o == "gone":
            if r.random() < 0.6 or senders > 1:
                senders -= 1
                c.op(f"let _ = txs.remove_at({i})")
        elif o == "close":
            if r.random() < 0.4:
                q.clear()
                open_ = False
                c.op("rx = none")
        elif open_ and (o == "try" or q or not senders):
            got = str(q.pop(0)) if q else "none"
            c.op(f"if let &e = rx {{ say(e.{'try_recv' if o == 'try' else 'recv'}()) }}", got)
    return c


LONGEST = 2 ** 64 - 1


def durations_case(r):
    """A `Duration` is a count of nanoseconds that stops at its two ends."""
    c = Case(r, "durations")

    def some():
        n = r.choice([0, 1, 999, 1000, 10 ** 9 - 1, 10 ** 9, LONGEST, LONGEST - 1, r.getrandbits(64) >> r.randrange(64), r.randrange(10 ** 10)])
        how = r.randrange(6)
        if how < 4:
            name, each = [("nanos", 1), ("micros", 10 ** 3), ("millis", 10 ** 6), ("secs", 10 ** 9)][how]
            return f"Duration::from_{name}(({n} as u64))", min(n * each, LONGEST)
        single = how == 5
        x = r.choice([some_float(r, single), abs(some_float(r, single)), r.randrange(10 ** 6) / r.choice([1, 60, 1000])])
        x = f32(x) if single else x
        code = f"Duration::from_secs_f{32 if single else 64}({lit_float(x, single)})"
        if not x > 0:
            return code, 0
        n = x * 1e9
        if math.isinf(n) or n >= 2 ** 64:
            return code, LONGEST
        low = math.floor(n)
        return code, int(low + (n - low >= 0.5))
    c.head = ["let mut d = Duration{}"]
    d = 0
    for _ in range(r.randrange(8, 24)):
        code, n = some()
        o = r.choice(["new", "add", "sub", "from", "compare", "whole", "floats", "zero"])
        if o == "new":
            d = n
            c.op(f"d = {code}\nprint!(\"{{}} \", d.as_nanos())", str(d))
        elif o == "add":
            d = min(d + n, LONGEST)
            c.op(f"d = d + {code}\nprint!(\"{{}} \", d.as_nanos())", str(d))
        elif o == "sub":
            d = max(d - n, 0)
            c.op(f"d = d - {code}\nprint!(\"{{}} \", d.as_nanos())", str(d))
        elif o == "from":
            d = max(n - d, 0)
            c.op(f"d = {code} - d\nprint!(\"{{}} \", d.as_nanos())", str(d))
        elif o == "compare":
            c.op(f"let e = {code}\nprint!(\"{{}} {{}} {{}} {{}} {{}} \", d < e, d <= e, d == e, d != e, d > e)",
                 shown(str(x).lower() for x in (d < n, d <= n, d == n, d != n, d > n)))
        elif o == "whole":
            c.op("print!(\"{} {} {} \", d.as_micros(), d.as_millis(), d.as_secs())", f"{d // 10**3} {d // 10**6} {d // 10**9}")
        elif o == "floats":
            x = float(d) / 1e9
            c.op("print!(\"{} {} \", d.as_secs_f64(), d.as_secs_f32())", f"{shortest(x, False)} {shortest(f32(x), True)}")
        else:
            c.op("print!(\"{} \", d.is_zero())", str(d == 0).lower())
    return c


PARTS = ["a", "b.png", "c.tar.gz", ".git", "..", ".", "...", "..rc", "é.é", "x y", "end.", ".a.b", "C:", "c:", "a:b", "€", "z" * 40,
         "1:", "A.B", "€:"]


def plain_path(b):
    """The text of `Path(b)`, in bytes."""
    end = len(b)
    while end > 1 and b[end - 1] in b"/\\" and not (end == 3 and b[1:2] == b":"):
        end -= 1
    return b[:end].replace(b"\\", b"/")


def paths_case(r):
    """A path's parts, against the same rules on Python's bytes."""
    c = Case(r, "paths")

    def some():
        s = r.choice(["", "", "", "/", "\\", "C:/", "c:\\", "//", "1:/"])
        for _ in range(r.choice([0, 1, 1, 2, 3])):
            s += r.choice(PARTS) + r.choice(["/", "/", "\\", "//", ""])
        return s + (r.choice(PARTS) if r.random() < 0.4 else "")
    absolute = lambda b: b[:1] == b"/" or len(b) >= 2 and b[:1].isalpha() and b[1:2] == b":" and b[2:3] in (b"", b"/")

    def name(b):
        if b"/" in b:
            return b[b.rindex(b"/") + 1:]
        return b"" if len(b) == 2 and b[1:] == b":" else b

    def dot(n):
        """Where the extension's `.` is: the last one after something that is no dot."""
        start = len(n) - len(n.lstrip(b"."))
        at = n.rfind(b".", start)
        return at if at >= 0 else None

    def parent(b):
        if b"/" not in b:
            return b""
        at = b.rindex(b"/")
        if at == 0:
            return b"/"
        return b[:3] if at == 2 and b[1:2] == b":" else plain_path(b[:at])

    def join(b, part):
        part = plain_path(part)
        if not b or absolute(part):
            return part
        if not part:
            return b
        return b + (b"" if b.endswith(b"/") else b"/") + part
    text = lambda b: told(b.decode())
    s = some()
    p = plain_path(s.encode())
    c.head = [f"let mut p = Path({lit(s)})"]
    for _ in range(r.randrange(8, 24)):
        o = r.choice(["new", "new", "join", "join", "parts", "parts", "parent", "extension", "compare", "asks", "back"])
        s = some()
        b = s.encode()
        if o == "new":
            p = plain_path(b)
            c.op(f"p = Path({lit(s)})")
        elif o == "join":
            p = join(p, b)
            c.op(f"p = {r.choice(['p.join({})', 'p / {}']).format(lit(s))}")
        elif o == "parts":
            n = name(p)
            at = dot(n)
            c.op("say_text(p.file_name())\nsay_text(p.stem())\nsay_text(p.extension())",
                 " ".join([text(n), text(n if at is None else n[:at]), text(b"" if at is None else n[at + 1:])]))
        elif o == "parent":
            p = parent(p)
            c.op("p = p.parent()")
        elif o == "extension":
            e = r.choice(["", "png", "tar.gz", "é", "a/b", "x\\", "."])
            n = name(p)
            if n not in (b"", b".", b".."):
                at = dot(n)
                base = p if at is None else p[:len(p) - len(n) + at]
                p = plain_path(base + (b"." + plain_path(e.encode()) if e else b""))
            c.op(f"p = p.with_extension({lit(e)})")
        elif o == "compare":
            q = plain_path(b) if r.random() < 0.7 else p
            code = f"let q = Path({lit(s)})" if q is not p else "let q = p.clone()"
            c.op(f"{code}\nprint!(\"{{}} {{}} {{}} {{}} \", p == q, p < q, p > q, p.hash() == q.hash())",
                 shown(str(x).lower() for x in (p == q, p < q, p > q, p == q)))
        elif o == "asks":
            c.op("print!(\"{} {} \", p.is_absolute(), p.is_empty())", f"{str(absolute(p)).lower()} {str(not p).lower()}")
        else:
            # Its parent and its name are the path again.
            n = name(p)
            if n and parent(p):
                c.op("print!(\"{} \", p.parent() / p.file_name() == p)", str(join(parent(p), n) == p).lower())
        c.op("say_text(p.as_str())\nsay_text(format!(\"{}\", p).as_str())", " ".join([text(p)] * 2))
    return c


def file_bytes(n, k):
    return bytes((i * k + i // 7) & 255 for i in range(n))


def sum_of_bytes(b):
    h = 0
    for x in b:
        h = (h * 31 + x) & 0xffffffff
    return f"{len(b)}:{h}"


def files_case(r):
    """A folder of its own, held to a `dict` of names; and one open file, to a `bytearray` and a place."""
    c = Case(r, "files")
    m, folders = {}, set()
    names = ["one", "two.txt", "three é", "sub/four"]
    c.head = [f"let here = Path(Process::args()[0]).parent() / \"files_{r.getrandbits(40)}\"",
              "clean(&here)", "Directory::create(&here) or { ignore; return }"]

    def some():
        n = r.choice([0, 1, 2, 511, 512, 513, 4095, 4096, 4097, r.randrange(3000), r.randrange(20000)])
        k = r.randrange(1, 256)
        return n, k, file_bytes(n, k)
    there = lambda a: "/" not in a or a.split("/")[0] in folders
    for _ in range(r.randrange(8, 22)):
        o = r.choice(["write"] * 3 + ["text", "text", "append", "read", "read", "copy", "rename", "remove", "list", "ask", "folder", "unfolder",
                      "handle", "handle", "handle"])
        a, b = r.sample(names, 2)
        n, k, data = some()
        if o == "write":
            if there(a):
                m[a] = data
            c.op(f"let xs = bytes_of({n}, {k})\nlet mut ok = true\nFile::write_bytes(&(here / {lit(a)}), xs.as_slice()) or {{ ok = false\n    ignore }}\n"
                 "print!(\"{} \", ok)", str(there(a)).lower())
        elif o == "text":
            s = some_text(r, long=r.random() < 0.2)
            if there(a):
                m[a] = s.encode()
            c.op(f"let mut ok = true\nFile::write_text(&(here / {lit(a)}), {lit(s)}) or {{ ok = false\n    ignore }}\nprint!(\"{{}} \", ok)",
                 str(there(a)).lower())
        elif o == "append":
            if there(a):
                m[a] = m.get(a, b"") + data
            c.op(f"print!(\"{{}} \", append(&(here / {lit(a)}), {n}, {k}))\nsay_bytes_of(&(here / {lit(a)}))",
                 f"{str(there(a)).lower()} {sum_of_bytes(m[a]) if a in m else 'none'}")
        elif o == "read":
            got = m.get(a)
            as_text = "none"
            if got is not None:
                try:
                    got.decode()
                    as_text = str(len(got))
                except UnicodeDecodeError:
                    as_text = "bad"
            c.op(f"say_file(&(here / {lit(a)}))", f"{sum_of_bytes(got) if got is not None else 'none'} {as_text}")
        elif o in ("copy", "rename"):
            ok = a in m and there(b)
            if ok:
                m[b] = m[a]
                if o == "rename":
                    del m[a]
            c.op(f"let mut ok = true\nFile::{o}(&(here / {lit(a)}), &(here / {lit(b)})) or {{ ok = false\n    ignore }}\nprint!(\"{{}} \", ok)",
                 str(ok).lower())
        elif o == "remove":
            ok = m.pop(a, None) is not None
            c.op(f"let mut ok = true\nFile::remove(&(here / {lit(a)})) or {{ ok = false\n    ignore }}\nprint!(\"{{}} \", ok)", str(ok).lower())
        elif o == "folder":
            folders.add("sub")
            c.op("let mut ok = true\nDirectory::create(&(here / \"sub\")) or { ok = false\n    ignore }\nprint!(\"{} \", ok)", "true")
        elif o == "unfolder":
            ok = "sub" in folders and "sub/four" not in m
            if ok:
                folders.discard("sub")
            c.op("let mut ok = true\nDirectory::remove(&(here / \"sub\")) or { ok = false\n    ignore }\nprint!(\"{} \", ok)", str(ok).lower())
        elif o == "list":
            all_ = sorted([x for x in m if "/" not in x] + list(folders), key=str.encode)
            c.op("for &e in Directory::list(&here) or { ignore; return } { say_text(e.file_name()) }", " ".join(told(x) for x in all_))
        elif o == "ask":
            c.op(f"let p = here / {lit(a)}\nprint!(\"{{}} {{}} {{}} \", p.exists(), p.is_file(), p.is_dir())",
                 f"{str(a in m).lower()} {str(a in m).lower()} false")
        elif a in m:
            mode = r.choice(["ReadWrite", "ReadWrite", "Append", "Write"])
            x, at = bytearray(b"" if mode == "Write" else m[a]), 0
            code, want = [f"let mut f = File::open(&(here / {lit(a)}), .{mode}) or {{ ignore; return }}"], []
            # Where one opened to append starts is the C library's to say.
            placed = mode != "Append"
            for _ in range(r.randrange(2, 9)):
                h = r.choice(["read", "read", "write", "write", "seek", "seek", "size", "at", "flush"])
                if h == "read" and mode != "ReadWrite" or h == "at" and not placed:
                    continue
                n, k, data = some()
                if h == "read":
                    got = bytes(x[at:at + n])
                    at += len(got)
                    code.append(f"read_some(&mut f, {n}) or {{ ignore; return }}")
                    want.append(sum_of_bytes(got))
                elif h == "write":
                    if not n:
                        continue
                    placed = True
                    if mode == "Append":
                        at = len(x)
                    if at > len(x):
                        x += bytes(at - len(x))
                    x[at:at + n] = data
                    at += n
                    code.append(f"write_some(&mut f, {n}, {k}) or {{ ignore; return }}")
                elif h == "seek":
                    placed = True
                    at = r.choice([0, len(x), r.randrange(len(x) + 1), r.randrange(len(x) + 600)])
                    code.append(f"f.seek({at}) or {{ ignore; return }}")
                elif h == "size":
                    # Where the file is stays as it was.
                    code.append("print!(\"{} \", f.size() or 999999)")
                    want.append(str(len(x)))
                elif h == "at":
                    code.append("print!(\"{} \", f.position() or 999999)")
                    want.append(str(at))
                else:
                    code.append("f.flush() or { ignore; return }")
            m[a] = bytes(x)
            c.op("\n".join(code), " ".join(want))
            c.op(f"say_bytes_of(&(here / {lit(a)}))", sum_of_bytes(m[a]))
    c.op("clean(&here)\nprint!(\"{} \", here.exists())", "false")
    return c


def random_case(r):
    """The generator is SplitMix64, and what it is made into stays in its bounds."""
    c = Case(r, "random")
    state = r.getrandbits(64)
    c.head = [f"Random::seed(({state} as u64))"]

    def draw():
        nonlocal state
        state = (state + 0x9E3779B97F4A7C15) & LONGEST
        z = state
        z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9 & LONGEST
        z = (z ^ (z >> 27)) * 0x94D049BB133111EB & LONGEST
        return z ^ (z >> 31)
    for _ in range(r.randrange(6, 16)):
        o = r.choice(["u64", "u32", "f32", "f64", "chance", "range", "range", "range", "floats", "all", "vector", "seed"])
        if o == "u64":
            c.op("print!(\"{} \", Random::next_u64())", str(draw()))
        elif o == "u32":
            c.op("print!(\"{} \", Random::next_u32())", str(draw() >> 32))
        elif o == "f32":
            c.op("print!(\"{} \", Random::next_f32())", shortest((draw() >> 40) / 2 ** 24, True))
        elif o == "f64":
            c.op("print!(\"{} \", Random::next_f64())", shortest((draw() >> 11) / 2 ** 53, False))
        elif o == "chance":
            p = f32(r.choice([0.0, 1.0, 0.5, r.random()]))
            c.op(f"print!(\"{{}} \", Random::chance({lit_float(p, True)}))", str((draw() >> 40) / 2 ** 24 < p).lower())
        elif o == "seed":
            state = r.choice([0, LONGEST, r.getrandbits(64)])
            c.op(f"Random::seed(({state} as u64))")
        elif o == "range":
            t = r.choice(["i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64", "usize", "isize"])
            fixed = {"usize": "u64", "isize": "i64"}.get(t, t)
            lo, hi = some_int(r, fixed), some_int(r, fixed)
            if r.random() < 0.7:
                lo, hi = min(lo, hi), max(lo, hi)
            if t != fixed:
                lo, hi = (min(max(x, -2 ** 31), 2 ** 31 - 1) for x in (lo, hi))
            for _ in range(20):
                draw()
            c.op(f"let lo = {lit_int(lo, t)}\nlet hi = {lit_int(hi, t)}\nlet mut ok = true\nfor _ in 0..20 {{\n"
                 "    let x = Random::range(lo, hi)\n    if !(if lo < hi { x >= lo && x < hi } else { x == lo }) { ok = false }\n}\n"
                 "print!(\"{} \", ok)", "true")
        elif o == "floats":
            single = r.random() < 0.5
            lo, hi = sorted(x if math.isfinite(x) else 1.0 for x in (some_float(r, single), some_float(r, single)))
            for _ in range(20):
                draw()
            c.op(f"let lo = {lit_float(lo, single)}\nlet hi = {lit_float(hi, single)}\nlet mut ok = true\nfor _ in 0..20 {{\n"
                 "    let x = Random::range(lo, hi)\n    if !(if lo < hi { x >= lo && x < hi } else { x == lo }) {\n        ok = false\n"
                 "        print!(\"{} \", x)\n    }\n}\nprint!(\"{} \", ok)", "true")
        elif o == "all":
            n = r.randrange(1, 9)
            for _ in range(400):
                draw()
            c.op(f"let mut seen: [{n}]i32\nfor _ in 0..400 {{ seen[Random::range<usize>(0, {n})] += 1 }}\nlet mut ok = true\n"
                 "for x in seen { if x == 0 { ok = false } }\nprint!(\"{} \", ok)", "true")
        else:
            for _ in range(3):
                draw()
            c.op("print!(\"{} {} \", (Random::unit_vec2().length() - 1.0).abs() < 0.0001, (Random::unit_vec3().length() - 1.0).abs() < 0.0001)",
                 "true true")
    return c


FAMILIES = {"list": (list_case, 5), "deque": (deque_case, 2), "map": (map_case, 4), "set": (set_case, 1), "heap": (heap_case, 1),
            "bits": (bits_case, 1), "slots": (slots_case, 2), "types": (types_case, 1), "text": (text_case, 5), "bytes": (bytes_case, 1),
            "format": (format_case, 3), "parse": (parse_case, 2), "ints": (ints_case, 2), "floats": (floats_case, 2),
            "curves": (curves_case, 1), "vectors": (vectors_case, 2), "quats": (quats_case, 2), "matrices": (matrices_case, 2),
            "rcs": (rcs_case, 3), "trees": (trees_case, 2), "channels": (channels_case, 2), "durations": (durations_case, 1),
            "paths": (paths_case, 2), "files": (files_case, 2), "random": (random_case, 1)}


def cases(seed, n, only):
    r = random.Random(seed)
    names = [f for f in FAMILIES if not only or f in only]
    # Every kind in turn, from a different one each seed, so that few programs reach them all.
    many = [f for f in names for _ in range(FAMILIES[f][1])]
    r.shuffle(many)
    return [FAMILIES[many[i % len(many)]][0](random.Random(r.getrandbits(64))) for i in range(n)]


def program(cs):
    """The program, and for each case the first and last line of each of its operations."""
    out, lines = [PRELUDE], []
    at = PRELUDE.count("\n") + 1

    def put(s):
        nonlocal at
        out.append(s)
        at += s.count("\n")

    for i, c in enumerate(cs):
        put("".join(c.fns).replace("CASE", str(i)))
        put(f"fn case_{i}() {{\n" + "".join(f"    {h}\n" for h in c.head))
        where = []
        for code, _, _ in c.ops:
            first = at
            put("    {\n" + "".join(f"        {x}\n" for x in code.replace("CASE", str(i)).split("\n")) + "    }\n    end()\n")
            where.append((first, at - 1))
        put("}\n\n")
        lines.append(where)
    calls = "".join(f"            case_{i}()\n            end()\n" for i, c in enumerate(cs) if not c.panics)
    switch = "".join(f"        case {i} {{ case_{i}() }}\n" for i, c in enumerate(cs) if c.panics)
    put("on start() {\n    let args = Process::args()\n    let which = if args.len() > 1 { args[1].parse_i64() or 0 } else { -1 }\n"
        f"    switch which {{\n        case -1 {{\n{calls}        }}\n{switch}        default {{}}\n    }}\n}}\n")
    return "".join(out), lines


# How a program that ends in `abort` ends: 3 with the C library of a DLL, a fast failure with a C
# library linked in, as the sanitizer has it, and a signal elsewhere.
ABORTED = (3, 0xC0000409, -6)


def compare(cs, which, said, code, err, text, lines):
    """What is wrong with what a run printed: `(case, text)`, the first of them."""
    said = said.split("\n")
    at = 0
    shown_lines = text.split("\n")
    for i in which:
        c = cs[i]
        ops = c.ops if c.panics else c.ops + [("}", "", 0)]
        for k, (stmt, want, alive) in enumerate(ops):
            first, last = lines[i][k] if k < len(c.ops) else (0, 0)
            what = "\n".join(shown_lines[first - 1:last]) if first else "    the end of the case"
            if want is None:
                m = re.search(r"^panic: (.*)\n(?:.*\n)*?\s+at \S*main\.dz:(\d+)", err, re.M)
                if code not in ABORTED or not m or not first <= int(m[2]) <= last:
                    return i, f"should panic here\n{what}\ncode {code}: {err.strip()[:600]}"
                return None
            got = said[at] if at < len(said) else None
            at += 1
            text_, _, n = (got or "").rpartition("|")
            text_ = text_.strip()
            fits = want.meets(text_) if isinstance(want, Near) else text_ == str(want)
            if got is None or not got.endswith(f"|{alive}") or not fits:
                ran = f"\ncode {code}: {err.strip()[-1500:]}" if at >= len(said) - 1 else ""
                return i, f"line {first}\n{what}\nsaid: {got}\nnot:  {want} |{alive}{ran}"
    if code or "Sanitizer" in err or "leak" in err:
        return which[-1] if which else 0, f"code {code}: {err.strip()[-1500:]}"
    return None


def verdict(dz, folder, cs, env, configs, release):
    text, lines = program(cs)
    wrong = []
    for name in configs:
        to = folder.parent / f"{folder.name}_{name}"
        shutil.rmtree(to, ignore_errors=True)
        (to / "src").mkdir(parents=True)
        (to / "dazzle.toml").write_bytes(MANIFEST.encode())
        (to / "src/main.dz").write_bytes(text.encode())
        args, extra = CONFIGS["tcc" if name == "track" else name]
        args = [*args, "--track-memory"] if name == "track" else [x for x in args if release or x != "--release"]
        env_ = {**env, **extra}
        if name == "gcc":
            # What it says of a constant index past 2^63, though the bound is asked first.
            env_["DZ_CFLAGS"] += " -Wno-error=array-bounds -Wno-error=aggressive-loop-optimizations"
        code, out, err = run([dz, "build", to, *args], env_)
        built = [p for p in to.glob(f"build/**/bin/fuzz{EXE}")]
        if code or not built:
            wrong.append((name, "build", re.sub(r"^warning\[DZ.*?(?=^\S|\Z)", "", out + err, flags=re.M | re.S).strip()[:3000]))
        else:
            all_ = [i for i, c in enumerate(cs) if not c.panics]
            for which, more in [(all_, [])] + [([i], [str(i)]) for i, c in enumerate(cs) if c.panics]:
                code, out, err = run([built[0], *more], env_, 60)
                if err == "TIMEOUT":
                    # A machine with too much to do holds a program up for as long, once.
                    code, out, err = run([built[0], *more], env_, 300)
                bad = compare(cs, which, out, code, err, text, lines)
                if bad:
                    wrong.append((name, f"case_{bad[0]} ({cs[bad[0]].family})", bad[1]))
        shutil.rmtree(to, ignore_errors=True)
    return wrong


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--count", type=int, default=1)
    p.add_argument("--cases", type=int, default=34, help="cases in a program")
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--only", default="", help="which of " + ",".join(FAMILIES))
    p.add_argument("--on", default="", help="which of track," + ",".join(CONFIGS))
    p.add_argument("--all", action="store_true", help="every program on every compiler")
    p.add_argument("--release", action="store_true", help="gcc and cl optimising, half a minute a program")
    p.add_argument("--work", type=os.path.abspath, default=str(ROOT / "target/fuzz_std"))
    p.add_argument("--print", action="store_true")
    a = p.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    only = [x for x in a.only.split(",") if x]
    if a.print:
        print(program(cases(a.seed, a.cases, only))[0])
        return
    work = Path(a.work)
    at = [os.environ.get("DZ"), ROOT / f"target/release/dz{EXE}", ROOT / f"target/debug/dz{EXE}"]
    dz = next((Path(x).resolve() for x in at if x and Path(x).exists()), None)
    if dz is None:
        sys.exit("no `dz`: build one with `cargo build --release -p dz`, or name it in DZ")
    env = environment(work)
    if os.name == "nt":
        # A panic ends in `abort`, which Windows would write a report of, for seconds, each time.
        ctypes.windll.kernel32.SetErrorMode(2)
    # TCC takes one second, the others four or more: each program is on it, and on one of them in turn.
    turns = ["asan", "heap"] if shutil.which("clang") else []
    if shutil.which("gcc"):
        turns.append("gcc")
    if os.name == "nt":
        turns.append("cl")

    def one(seed):
        cs = cases(seed, a.cases, only)
        configs = a.on.split(",") if a.on else ["track"] + (turns if a.all else turns[seed % max(len(turns), 1):][:1])
        return seed, cs, verdict(dz, work / f"s{seed}", cs, env, configs, a.release), configs

    ran, ops, failed, used = 0, 0, 0, {}
    with ThreadPoolExecutor(a.jobs) as ex:
        for seed, cs, wrong, configs in ex.map(one, range(a.seed, a.seed + a.count)):
            ran += len(cs)
            ops += sum(len(c.ops) for c in cs)
            for x in configs:
                used[x] = used.get(x, 0) + 1
            if not wrong:
                continue
            failed += 1
            to = work / "findings" / str(seed)
            shutil.rmtree(to, ignore_errors=True)
            (to / "src").mkdir(parents=True)
            (to / "dazzle.toml").write_bytes(MANIFEST.encode())
            (to / "src/main.dz").write_bytes(program(cs)[0].encode())
            (to / "found.txt").write_text("\n\n".join(f"## {c} on {n}\n{w}" for n, c, w in wrong), encoding="utf-8")
            print(f"seed {seed}: {len(wrong)} wrong, {to}")
            name, case, what = wrong[0]
            print(f"  {case} on {name}:\n" + "\n".join("    " + x[:230] for x in what.split("\n")[:24]))
            sys.stdout.flush()
    print(f"{a.count} programs, {ran} cases and {ops} operations, on "
          + ", ".join(f"{k} ({n})" for k, n in used.items()) + f"; {failed} programs wrong")
    sys.exit(failed > 0)


if __name__ == "__main__":
    main()
