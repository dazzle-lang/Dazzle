#!/usr/bin/env python3
"""Random programs that mix the language's features, run on every C compiler and compared.

Two audits by hand found their bugs where two or three ordinary features meet: a `for` over an
array of tuples, a `defer` beside a bare `return`, a default beside a named argument. This writes
such meetings at random. Every value it makes says so when made and when dropped, so what a
program prints is the order everything ran in, and three things are checked:

- **every compiler prints the same.** C leaves the order of a call's arguments open; Dazzle does not.
- **each value made is dropped once.** Never twice, never never, and never a value a move left
  behind, which is 777.
- **AddressSanitizer finds nothing**, with regions and with everything on the heap.

It is loose on purpose: a function the checker refuses is taken out and the rest are run, so a
function that should have been refused and was not is run too. `--refused` counts what was refused by
code, to look for valid programs among them.

    cargo build --release -p dz
    python3 tools/fuzz_mix.py --count=50                    # what is installed of the four compilers
    python3 tools/fuzz_mix.py --seed=41 --print             # one program, as it is run
    python3 tools/fuzz_mix.py --seed=41 --cut               # one that fails, cut down
    python3 tools/fuzz_mix.py --count=50 --on=tcc,clif      # the Cranelift backend against C

A failure is written to `target/fuzz_mix/findings/<seed>/`, with what each compiler printed.
"""
import argparse
import collections
import json
import os
import random
import re
import shutil
import signal
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

EXE = ".exe" if os.name == "nt" else ""
ROOT = Path(__file__).resolve().parent.parent
MANIFEST = '[module]\nname    = "mix"\nsources = ["src/**/*.dz"]\n\n[dependencies]\nstd = { open = true }\n'

PRELUDE = """static NEXT: Atomic<i32> = Atomic<i32>(1)

/// A value that is seen: made with a number of its own, on the heap, and dropped. What a move left
/// behind is at its default, 777, and is never dropped.
struct Loud {
    pub id:   i32 = 777
    pub text: String

    pub fn seen(&self) -> i32 {
        print!("s{} ", id)
        return id
    }
}

impl Drop for Loud {
    fn drop(&mut self) {
        print!("~{} ", id)
    }
}

impl Clone for Loud {
    fn clone(&mut self, other: &Self) {
        id = next()
        text = other.text.clone()
        print!("+{} ", id)
    }
}

/// Said of both, so what an array's `==` asks, and in what order, is seen.
impl Eq for Loud {
    fn eq(&self, rhs: &Self) -> bool {
        return self.seen() % 2 == rhs.seen() % 2
    }
}

fn one_if(b: bool) -> i32 {
    return if b { 1 } else { 0 }
}

struct Pair {
    pub a: Loud
    pub n: i32 = 5
    pub b: Loud?
}

struct Held {
    pub t: (Loud, i32)
    pub x: [2]Loud
}

union Some3 {
    One { a: Loud }
    Num { n: i32 }
    Two { a: Loud, n: i32 }
}

/// Everything runs on one thread.
fn next() -> i32 {
    let n = NEXT.load()
    NEXT.store(n + 1)
    return n
}

fn mk() -> Loud {
    let id = next()
    print!("+{} ", id)
    return Loud{ id: id, text: format!("the text of number {}, long enough for the heap", id) }
}

fn mk_opt(n: i32) -> Loud? {
    if n % 2 == 0 {
        return none
    }
    return mk()
}

fn mk_try(n: i32) !-> Loud {
    if n % 2 == 0 {
        return error("no value for {}", n)
    }
    return mk()
}

fn tap(n: i32) -> i32 {
    print!("t{} ", n)
    return n
}

fn bump(n: &mut i32, by: i32) -> i32 {
    n += by
    print!("b{} ", n)
    return n
}

fn num_try(n: i32) !-> i32 {
    if n % 3 == 0 {
        return error("three")
    }
    return n
}

fn same(a: Loud) -> Loud in a@home {
    return a
}

fn eat(a: Loud) -> i32 {
    return a.id
}

fn first(a: Loud, b: Loud) -> Loud in a@home {
    return a
}

fn second(a: Loud, b: Loud) -> Loud in b@home {
    return b
}

fn with_num(a: Loud, n: i32) -> Loud in a@home {
    print!("w{} ", n)
    return a
}

fn defaults(a: i32, b: Loud = mk(), c: i32 = tap(90), d: Loud = mk()) -> Loud in d@home {
    print!("d{},{},{},{} ", a, b.id, c, d.id)
    return d
}

fn three(a: i32, b: i32, c: i32) -> i32 {
    print!("h{},{},{} ", a, b, c)
    return a - b + c
}

fn apply(f: view fn(i32) -> Loud, n: i32) -> Loud {
    return f(n)
}

fn numbered(n: i32) -> Loud {
    tap(n)
    return mk()
}

fn see(a: &Loud) -> i32 {
    print!("s{} ", a.id)
    return a.id
}

fn see_all(xs: &[]Loud) -> i32 {
    let mut n = 0
    for &x in xs {
        n += see(x)
    }
    return n
}

fn set(to: &mut Loud, a: Loud) kills to sends a to to {
    to = a
}

/// A base whose method a derived type writes again, called through a `Box` of the base.
struct Keeper {
    pub held: Loud

    pub virtual fn swap(&mut self, a: Loud) -> Loud in self@home kills self sends a to self {
        tap(1)
        return replace(&mut held, a)
    }
}

struct Vault : Keeper {
    pub spare: Loud?

    pub override fn swap(&mut self, a: Loud) -> Loud in self@home kills self sends a to self {
        tap(2)
        let old = replace(&mut held, a)
        if let was = std::take(&mut spare) {
            spare = old
            return was
        }
        return old
    }
}

fn keeper(n: i32, a: Loud) -> Box<Keeper> in a@home {
    if n % 2 == 0 {
        return Box<Keeper>(Keeper{ held: a })
    }
    return Box<Vault>(Vault{ held: a, spare: mk_opt(n / 2) })
}

fn swap_in(k: &mut Box<Keeper>, a: Loud) -> Loud in k@home kills k sends a to k {
    if let &mut inner = k {
        return inner.swap(a)
    }
    return mk()
}

fn see_rc(x: &Rc<Loud>) -> i32 {
    if let &inner = x {
        return see(inner) * (x.count() as i32)
    }
    return 0
}

trait Holds {
    fn main_one(&self) -> &Loud in self@*

    fn both(&self, times: i32 = tap(2)) -> i32 {
        return see(self.main_one()) * times
    }
}

impl Holds for Pair {
    fn main_one(&self) -> &Loud {
        return &a
    }
}

impl Holds for Held {
    fn main_one(&self) -> &Loud {
        return &t.0
    }

    fn both(&self, times: i32) -> i32 {
        return see(&x[1]) - times
    }
}

fn total<T: Holds>(x: &T, n: i32) -> i32 {
    return x.both() + x.both(n)
}

fn total_dyn(x: &Holds, n: i32) -> i32 {
    return x.both(n) - x.both()
}

fn pick<T>(a: T, b: T, n: i32) -> T in (a@home, b@home) {
    if n % 2 == 0 {
        return a
    }
    return b
}

fn call(f: view fn(i32) -> i32, n: i32) -> i32 {
    return f(n) + f(n + 1)
}

/// An iterator that owns something and hands out numbers.
struct Count {
    pub held: Loud
    pub at:   i32
    pub end:  i32
}

impl Iterate for Count {
    type Item = i32
    fn valid(&self) -> bool {
        return at < end
    }
    fn get(&mut self) -> i32 {
        return at
    }
    fn advance(&mut self) {
        at += 1
    }
}

/// One that hands out references into what it owns.
struct Walk {
    pub xs: List<Loud>
    pub at: usize
}

impl Iterate for Walk {
    type Item = &Loud
    fn valid(&self) -> bool {
        return at < xs.len()
    }
    fn get(&mut self) -> &Loud {
        return &xs[at]
    }
    fn advance(&mut self) {
        at += 1
    }
}

/// One that hands out values, each its own.
struct Makes {
    pub like: Loud
    pub left: i32
}

impl Iterate for Makes {
    type Item = Loud
    fn valid(&self) -> bool {
        return left > 0
    }
    fn get(&mut self) -> Loud {
        return like.clone()
    }
    fn advance(&mut self) {
        left -= 1
    }
}

/// What a loop walks by an iterator made for it.
struct Bag {
    pub n: i32
}

impl Iterable for Bag {
    type Iter = Count
    fn iter(&self) -> Count {
        return Count{ held: mk(), at: 0, end: n }
    }
}

struct Wrap<T> {
    pub v: T
    pub n: i32 = 6

    pub fn of(v: T, n: i32) -> Wrap<T> in v@home {
        return Wrap<T>{ n: n, v: v }
    }
}

fn unwrap<T>(w: Wrap<T>) -> T in w@home {
    return w.v
}

fn passed(n: i32) !-> Loud {
    let a = mk_try(n) or return
    tap(num_try(n + 1) or return)
    return a
}

/// Fails over something it was lent.
fn check(a: &Loud, n: i32) !-> void {
    if n % 3 == 0 {
        return error("{} is refused {}", see(a), n)
    }
    see(a)
}

/// Fails with what it was given in its hands.
fn hand_in(a: Loud, n: i32) !-> void {
    if n % 2 == 0 {
        return error("{} is not taken", a.id)
    }
    shelve(a)
}

fn is_even(a: &Loud) -> bool {
    return see(a) % 2 == 0
}

fn is_odd(a: &Loud) -> bool {
    return see(a) % 2 == 1
}

/// How much an iterator gives.
fn sum_of<I: Iterate>(it: I) -> i32 {
    let mut n = 0
    for _ in it {
        n += 1
    }
    return n
}

macro either_of -> expr {
    pattern { ( $a: expr , $b: expr ) }
    expand {
        let a = $a
        let b = $b
        if see(&a) % 2 == 0 { a } else { b }
    }
}

macro lend -> expr {
    pattern { ( $a: expr ) }
    expand { see(&$a) }
}

macro sum_all -> expr {
    pattern { ( $xs: [,]expr ) }
    expand { 0 #for x in $xs { + $x } }
}

/// What a thread does with a value it is given. Each is joined before anything else runs, so
/// what is printed is in one order.
fn on_its_own(a: Loud, n: i32) {
    see(&a)
    if n % 2 == 0 {
        let b = mk()
        see(&b)
    }
}

fn apart(a: Loud, n: i32) -> i32 {
    let mut t = spawn(on_its_own, a, n)
    t.join()
    return n + 1
}

fn send_back(a: Loud, out: Sender<Loud>) {
    see(&a)
    out.send(a)
}

fn there_and_back(a: Loud) -> Loud {
    let (out, back) = channel<Loud>()
    let mut t = spawn(send_back, a, out)
    let got = back.recv() or mk()
    t.join()
    return got
}

static SHELF: Mutex<List<Loud>> = Mutex<List<Loud>>(List<Loud>())

fn shelve(a: Loud) {
    let mut held = SHELF.lock()
    let xs = held.get_mut()
    xs.push(a)
}

fn off_the_shelf(n: i32) -> Loud {
    let mut held = SHELF.lock()
    let xs = held.get_mut()
    if xs.len() as i32 > n % 3 {
        if let a = xs.pop() {
            return a
        }
    }
    return mk()
}

fn all_at_once(xs: &mut List<Loud>, n: i32) -> i32 lends xs kills xs[*].text {
    parallel for &mut x in xs {
        x.text = format!("{} and {}", x.id, n)
    }
    let mut len = 0
    for &x in xs {
        len += x.text.len() as i32
    }
    return len
}

fn some_counts(n: i32) -> HashMap<i32, i32> {
    let mut m: HashMap<i32, i32> = HashMap()
    for i in 0..n {
        m.insert(i, i * 3)
    }
    return m
}

/// An operand that moves what its neighbours may refer to: `at` is an index of every list here.
fn grown(xs: &mut List<Loud>, at: usize) -> usize kills xs {
    for _ in 0..9 {
        xs.push(mk())
    }
    return at
}

fn grown_lists(xs: &mut List<List<Loud>>, at: usize) -> usize kills xs {
    for _ in 0..9 {
        xs.push(List<Loud>())
    }
    return at
}

fn replaced(xs: &mut List<Loud>, at: usize) -> usize kills xs {
    xs = some_list(3)
    return at
}

fn part_of(xs: &[]Loud, at: usize) -> i32 {
    return see(&xs[at])
}

fn row_of(xs: &[]Loud) -> &[]Loud in xs {
    return xs
}

fn some_lists(n: i32) -> List<List<Loud>> {
    let mut xs = List<List<Loud>>()
    for i in 0..n {
        xs.push(some_list(i))
    }
    return xs
}

fn text_of(a: &Loud, n: i32) -> String {
    return format!("{} with {:4} in it", a.text, n)
}

fn some_map(n: i32) -> HashMap<i32, Loud> {
    let mut m = HashMap<i32, Loud>()
    for i in 0..n {
        m.insert(i, mk())
    }
    return m
}

"""

D, DN, DD, AD, ADN, OD, LD, BD, P, H, U, I, M, R, K, C, W, G, LN, LL, S = (
    "Loud", "(Loud, i32)", "(Loud, Loud)", "[2]Loud", "[2](Loud, i32)", "Loud?", "List<Loud>",
    "Box<Loud>", "Pair", "Held", "Some3", "i32", "HashMap<i32, Loud>", "Rc<Loud>", "Box<Keeper>",
    "Count", "Walk", "Wrap<Loud>", "List<(Loud, i32)>", "List<List<Loud>>", "String")
OWNING = [D, DN, DD, AD, ADN, OD, LD, BD, P, H, U, M, R, K, C, W, G, LN, LL, S]


class Var:
    def __init__(self, name, t, loop, mut=True):
        self.name, self.t, self.loop, self.mut, self.dead = name, t, loop, mut, False


class Gen:
    def __init__(self, rng):
        self.r, self.n = rng, 0
        self.ret, self.fails = None, False

    def fresh(self, p):
        self.n += 1
        return f"{p}{self.n}"

    def vars(self, t=None):
        # Now and then one that is gone: the checker should say so, and if not it is run.
        loose = self.r.random() < 0.03
        return [v for s in self.scopes for v in s if (loose or not v.dead) and t in (None, v.t)]

    def places(self, t):
        """Places holding a `t` in a live variable, as text."""
        out = []
        for v in self.vars():
            for text, pt in self.parts(v.name, v.t):
                if pt == t:
                    out.append((v, text))
        return out

    def parts(self, x, t):
        yield x, t
        inner = {
            DN: [(".0", D), (".1", I)],
            DD: [(".0", D), (".1", D)],
            AD: [("[0]", D), ("[1]", D)],
            ADN: [("[1]", DN)],
            P: [(".a", D), (".n", I), (".b", OD)],
            H: [(".t", DN), (".x", AD)],
            G: [(".v", D), (".n", I)],
            C: [(".held", D), (".at", I)],
            # A union's payload, whose type has no name.
            "One": [(".a", D)],
            "Num": [(".n", I)],
            "Two": [(".a", D), (".n", I)],
        }.get(t, [])
        for suffix, pt in inner:
            yield from self.parts(x + suffix, pt)

    def one(self, *choices):
        """One of `(weight, function)`."""
        total = sum(w for w, _ in choices)
        k = self.r.random() * total
        for w, f in choices:
            k -= w
            if k < 0:
                return f()
        return choices[-1][1]()

    # --- expressions -----------------------------------------------------------------

    def moved(self, t):
        """A place moved out of, or `None`."""
        ps = self.places(t)
        # An element, and a payload seen through a reference, cannot be moved out of.
        fits = lambda v, x: v.loop == self.loops and "[" not in x and v.t not in ("One", "Two")
        ps = [(v, x) for v, x in ps if fits(v, x) or self.r.random() < 0.03]
        if not ps:
            return None
        v, text = self.r.choice(ps)
        v.dead = True
        return text

    def num(self, d=0):
        r = self.r
        if d > 3 or r.random() < 0.3:
            return str(r.randrange(0, 9))

        def of_var():
            ps = self.places(I)
            return r.choice(ps)[1] if ps else str(r.randrange(0, 9))

        def bump():
            vs = [v for v in self.vars(I) if v.mut]
            return f"bump(&mut {r.choice(vs).name}, {r.randrange(1, 9)})" if vs else self.tapped(d)

        def seen():
            ps = self.places(D)
            return f"see(&{r.choice(ps)[1]})" if ps else self.tapped(d)

        def method():
            ps = self.places(D)
            return f"{r.choice(ps)[1]}.seen()" if ps else self.tapped(d)

        def held():
            t = r.choice([P, H])
            ps = self.places(t)
            what = f"&{r.choice(ps)[1]}" if ps else f"&{self.value(t, d + 1)}"
            return f"{r.choice(['total', 'total_dyn'])}({what}, {self.num(d + 1)})"

        def counted():
            ps = self.places(R)
            if not ps:
                return self.tapped(d)
            return f"see_rc(&{r.choice(ps)[1]})"

        def closure():
            """A closure that keeps what is around it."""
            vs, ps = [v for v in self.vars(I) if v.mut], self.places(D)
            q = self.fresh("q")
            does = f"bump(&mut {r.choice(vs).name}, {q})" if vs else f"tap({q})"
            also = f"see(&{r.choice(ps)[1]})" if ps else "1"
            return f"call(fn({q}) {{ return {does} + {also} }}, {self.num(d + 1)})"

        def lengths():
            ps = self.places(r.choice([S, LD, LL]))
            return f"({r.choice(ps)[1]}.len() as i32)" if ps else self.tapped(d)

        def lent_twice():
            ps = self.places(D)
            return f"lend!({r.choice(ps)[1]})" if ps else f"lend!({self.value(D, d + 1)})"

        def at_once():
            ps = [(w, x) for w, x in self.places(LD) if w.mut]
            return f"all_at_once(&mut {r.choice(ps)[1]}, {self.num(d + 1)})" if ps else self.tapped(d)

        def compared():
            """Two arrays, each a place or made here."""
            t = r.choice([AD, AD, "numbers"])

            def side():
                if t == "numbers":
                    return f"[{self.num(d + 1)}, {self.num(d + 1)}]"
                ps = self.places(AD)
                return r.choice(ps)[1] if ps and r.random() < 0.6 else self.value(AD, d + 1)

            return f"one_if({side()} {r.choice(['==', '!='])} {side()})"

        return self.one(
            (4, of_var),
            (2, compared),
            (2, lengths),
            (1, lent_twice),
            (1, at_once),
            (1, lambda: f"apart({self.value(D, d + 1)}, {self.num(d + 1)})"),
            (1, lambda: f"sum_all!({', '.join(self.num(d + 1) for _ in range(r.randrange(1, 4)))})"),
            (2, held),
            (2, counted),
            (2, closure),
            (4, bump),
            (2, seen),
            (2, method),
            (3, lambda: self.tapped(d)),
            (2, lambda: f"three({self.num(d + 1)}, {self.num(d + 1)}, {self.num(d + 1)})"),
            (1, lambda: f"three(c: {self.num(d + 1)}, a: {self.num(d + 1)}, b: {self.num(d + 1)})"),
            (2, lambda: f"eat({self.value(D, d + 1)})"),
            (1, lambda: f"{self.value(D, d + 1)}.seen()"),
            (2, lambda: f"(num_try({self.num(d + 1)}) or {self.num(d + 1)})"),
            (1, lambda: f"[{self.num(d + 1)}, {self.num(d + 1)}][{r.randrange(2)}]"),
            (2, lambda: f"(some_counts({r.randrange(4)}).get(&{r.randrange(4)}) or {self.num(d + 1)})"),
            (2, lambda: f"({self.num(d + 1)} {r.choice('+-*')} {self.num(d + 1)})"),
            (1, lambda: self.branch(I, d)),
            (1, lambda: f"sum_of({self.value(C, d + 1)})"),
            (1, lambda: f"({self.value(D, d + 1)}.text.len() as i32)"),
        )

    def tapped(self, d):
        return f"tap({self.num(d + 1)})"

    def cond(self, d=0):
        one = f"({self.num(d + 1)} % 2 {self.r.choice(['==', '!='])} 0)"
        if d < 2 and self.r.random() < 0.25:
            return f"({one} {self.r.choice(['&&', '||'])} {self.cond(d + 1)})"
        return one

    def branch(self, t, d):
        """`if`, `switch` and blocks as values; what one arm moves is gone after either."""
        c, live = self.cond(d), [v for v in self.vars()]

        def arm():
            for v in live:
                v.dead = False
            text = self.value(t, d + 1)
            gone.update(v for v in live if v.dead)
            return text

        gone = set()
        k = self.r.random()
        if k < 0.5:
            text = f"(if {c} {{ {arm()} }} else {{ {arm()} }})"
        elif k < 0.8:
            on, one = self.num(d + 1), f"case 1 {{ {arm()} }}"
            if self.r.random() < 0.3:
                one = f"#if SHIPPING {{\n case 1 {{ nothing_here() }}\n }} #else {{\n {one}\n }}"
            text = f"(switch ({on} % 3) {{\n case 0 {{ {arm()} }}\n {one}\n default {{ {arm()} }}\n }})"
        else:
            x = self.fresh("z")
            text = f"({{\n let {x} = {arm()}\n tap({self.r.randrange(9)})\n {x}\n }})"
        for v in live:
            v.dead = v in gone
        return text

    def value(self, t, d=0):
        """An expression of type `t`, that owns what it gives."""
        if t == I:
            return self.num(d)
        r = self.r
        if r.random() < 0.35:
            text = self.moved(t)
            if text:
                return text
        if d <= 3 and r.random() < 0.08:
            return self.branch(t, d)
        if t == D:
            return self.loud(d)
        v = lambda t: self.value(t, d + 1)
        if t == DN:
            return f"({v(D)}, {self.num(d + 1)})"
        if t == DD:
            return f"({v(D)}, {v(D)})"
        if t == AD:
            return f"[{v(D)}, {v(D)}]"
        if t == ADN:
            return f"[({v(D)}, {self.num(d + 1)}), {v(DN)}]"
        if t == OD:
            return self.one(
                (3, lambda: f"mk_opt({self.num(d + 1)})"),
                (1, lambda: "none"),
                (1, lambda: f"({v(OD)} or {v(OD)})"),
            )
        if t == LD:
            copied = ".clone()" if r.random() < 0.1 else ""
            return "List()" if r.random() < 0.15 else f"some_list({r.randrange(0, 4)}){copied}"
        if t == BD:
            ps = self.places(BD)
            if ps and r.random() < 0.3:
                return f"{r.choice(ps)[1]}.clone()"
            # A copy of a box made for it, which the statement drops (T-1127).
            copied = ".clone()" if r.random() < 0.4 else ""
            return f"Box({v(D)}){copied}"
        if t == M:
            return "HashMap()" if r.random() < 0.15 else f"some_map({r.randrange(0, 4)})"
        if t == R:
            ps = self.places(R)
            if ps and r.random() < 0.6:
                return f"{r.choice(ps)[1]}.clone()"
            return f"{r.choice(['Rc<Loud>', 'Rc'])}({v(D)})"
        if t == C:
            return f"Count{{ held: {v(D)}, at: {r.randrange(2)}, end: {r.randrange(4)} }}"
        if t == W:
            return f"Walk{{ xs: {v(LD)}, at: 0 }}"
        if t == G:
            return self.one(
                (1, lambda: f"Wrap<Loud>::of({v(D)}, {self.num(d + 1)})"),
                (1, lambda: f"Wrap<Loud>{{ v: {v(D)} }}"),
                (1, lambda: f"Wrap<Loud>{{ n: {self.num(d + 1)}, v: {v(D)} }}"),
            )
        if t == LN:
            return f"some_pairs({r.randrange(0, 4)})"
        if t == LL:
            return f"some_lists({r.randrange(0, 4)})"
        if t == S:
            ps = self.places(D)
            lent = f"&{r.choice(ps)[1]}" if ps and r.random() < 0.7 else f"&{v(D)}"
            return self.one(
                (2, lambda: f"text_of({lent}, {self.num(d + 1)})"),
                (2, lambda: f'format!("{{}} of {{}}", {self.num(d + 1)}, {v(S) if d < 3 else self.num(d + 1)})'),
                (1, lambda: f'String("{r.choice(["short", "long enough to be on the heap by itself"])}")'),
                (1, lambda: f"{v(D)}.text"),
            )
        if t == K:
            return f"keeper({self.num(d + 1)}, {v(D)})"
        if t == P:
            parts = [f"a: {v(D)}"]
            if r.random() < 0.5:
                parts.append(f"n: {self.num(d + 1)}")
            if r.random() < 0.6:
                parts.append(f"b: {v(D) if r.random() < 0.5 else v(OD)}")
            r.shuffle(parts)
            return "Pair{ " + ", ".join(parts) + " }"
        if t == H:
            parts = [f"t: {v(DN)}", f"x: {v(AD)}"]
            r.shuffle(parts)
            return "Held{ " + ", ".join(parts) + " }"
        if t == U:
            return self.one(
                (2, lambda: f"Some3::One{{ a: {v(D)} }}"),
                (1, lambda: f"Some3::Num{{ n: {self.num(d + 1)} }}"),
                (2, lambda: f"Some3::Two{{ a: {v(D)}, n: {self.num(d + 1)} }}"),
            )
        raise AssertionError(t)

    def loud(self, d):
        r = self.r
        if d > 3:
            return "mk()"
        v = lambda t: self.value(t, d + 1)

        def named():
            parts = [f"a: {self.num(d + 1)}"]
            for n, t in (("b", D), ("c", I), ("d", D)):
                if r.random() < 0.5:
                    parts.append(f"{n}: {v(t)}")
            r.shuffle(parts)
            return f"defaults({', '.join(parts)})"

        def positional():
            parts = [self.num(d + 1)]
            for t in (D, I, D):
                if r.random() < 0.5:
                    break
                parts.append(v(t))
            return f"defaults({', '.join(parts)})"

        def popped():
            ps = [(w, x) for w, x in self.places(LD) if w.mut]
            return f"({r.choice(ps)[1]}.pop() or {v(D)})" if ps else "mk()"

        def cloned():
            ps = self.places(D)
            return f"{r.choice(ps)[1]}.clone()" if ps else "mk()"

        def swapped():
            ps = [(w, x) for w, x in self.places(D) if w.mut]
            return f"replace(&mut {r.choice(ps)[1]}, {v(D)})" if ps else "mk()"

        def swapped_in():
            ps = [(w, x) for w, x in self.places(K) if w.mut]
            return f"swap_in(&mut {r.choice(ps)[1]}, {v(D)})" if ps else "mk()"

        def of_map():
            ps = [(w, x) for w, x in self.places(M) if w.mut]
            if not ps:
                return "mk()"
            m = r.choice(ps)[1]
            if r.random() < 0.5:
                return f"({m}.remove(&{r.randrange(4)}) or {v(D)})"
            return f"({m}.replace({self.num(d + 1)}, {v(D)}) or {v(D)})"

        return self.one(
            (5, lambda: "mk()"),
            (2, swapped_in),
            (2, of_map),
            (1, lambda: f"either_of!({v(D)}, {v(D)})"),
            (1, lambda: f"there_and_back({v(D)})"),
            (1, lambda: f"off_the_shelf({self.num(d + 1)})"),
            (1, lambda: f"pick({v(D)}, {v(D)}, {self.num(d + 1)})"),
            (1, lambda: f"pick({v(DN)}, {v(DN)}, {self.num(d + 1)}).0"),
            (2, lambda: f"same({v(D)})"),
            (2, lambda: f"first({v(D)}, {v(D)})"),
            (2, lambda: f"second({v(D)}, {v(D)})"),
            (2, lambda: f"second(b: {v(D)}, a: {v(D)})"),
            (2, lambda: f"with_num({v(D)}, {self.num(d + 1)})"),
            (2, lambda: f"(mk_opt({self.num(d + 1)}) or {v(D)})"),
            (2, lambda: f"(mk_try({self.num(d + 1)}) or {v(D)})"),
            (2, lambda: f"({v(OD)} or {v(OD)} or {v(D)})"),
            (2, lambda: f"(passed({self.num(d + 1)}) or {v(D)})"),
            (2, lambda: f"unwrap({v(G)})"),
            (1, lambda: f"unwrap(Wrap<(Loud, i32)>::of({v(DN)}, {self.num(d + 1)})).0"),
            (1, lambda: f"(mk_try({self.num(d + 1)}) or return {self.result()})"),
            (2, lambda: f"{v(DD)}.{r.randrange(2)}"),
            (1, lambda: f"{v(P)}.a"),
            (1, lambda: f"{v(H)}.t.0"),
            (2, named),
            (1, positional),
            (1, popped),
            (1, cloned),
            (1, swapped),
            (1, lambda: f"apply(fn(q) {{ return with_num(mk(), q) }}, {self.num(d + 1)})"),
            (1, lambda: f"apply(numbered, {self.num(d + 1)})"),
        )

    def result(self):
        """What a `return` part way gives: made there, so nothing live is gone after it."""
        if self.fails and self.r.random() < 0.3:
            return self.error()
        if self.ret is None:
            return ""
        live = [(v, v.dead) for s in self.scopes for v in s]
        text = self.value(self.ret, 3)
        for v, dead in live:
            v.dead = dead
        return text

    # --- statements ------------------------------------------------------------------

    def let(self, t=None):
        t = t or self.r.choice(OWNING + [D, D, I, I])
        text = self.value(t)
        name = self.fresh("v")
        mut = self.r.random() < 0.7
        self.scopes[-1].append(Var(name, t, self.loops, mut))
        return [f"let {'mut ' if mut else ''}{name}: {t} = {text}"]

    def assign(self):
        ps = [(t, x) for t in OWNING + [I] for v, x in self.places(t) if v.mut]
        if not ps:
            return self.let()
        t, place = self.r.choice(ps)
        value = self.value(t)
        return [f"{place} = {value}"] if value != place else self.show()

    def insert(self):
        ps = [(v, x) for v, x in self.places(M) if v.mut]
        if not ps:
            return self.let(M)
        return [f"{self.r.choice(ps)[1]}.insert({self.num()}, {self.value(D)})"]

    def closure(self):
        """A closure kept in a local and called twice, with something between."""
        f, q = self.fresh("f"), self.fresh("q")
        vs, ps = [v for v in self.vars(I) if v.mut], self.places(D)
        does = f"{self.r.choice(vs).name} += {q}" if vs else f"tap({q})"
        gives = f"see(&{self.r.choice(ps)[1]})" if ps else q
        out = [f"let {f} = fn({q}: i32) -> i32 {{", f"    {does}", f"    return {gives}", "}",
               f"tap({f}({self.num()}))"]
        if self.r.random() < 0.5:
            out += self.stmt()
        return out + [f"tap(call({f}, {self.num()}))"]

    def retain(self):
        ps = [(v, x) for v, x in self.places(LD) if v.mut]
        if not ps:
            return self.let(LD)
        # A plain function: `retain` takes no closure (spec §7.8).
        return [f"{self.r.choice(ps)[1]}.retain({self.r.choice(['is_even', 'is_odd'])})"]

    def push(self):
        ps = [(v, x) for v, x in self.places(LD) if v.mut]
        if not ps:
            return self.let(LD)
        return [f"{self.r.choice(ps)[1]}.push({self.value(D)})"]

    def lists(self):
        """A list of lists: one put in, one taken out, or one written where it is."""
        ps = [(v, x) for v, x in self.places(LL) if v.mut]
        if not ps:
            return self.let(LL)
        place, x = self.r.choice(ps)[1], self.fresh("e")
        return self.one(
            (2, lambda: [f"{place}.push({self.value(LD)})"]),
            (1, lambda: [f"{place}.pop() or ignore"]),
            (2, lambda: [f"for &mut {x} in {place} {{", f"    {x}.push(mk())"] + self.body(1, loop=True) + ["}"]),
            (1, lambda: [f"for &{x} in {place} {{", f"    see_all({x})"] + self.body(1, loop=True) + ["}"]),
        )

    def text(self):
        ps = [(v, x) for v, x in self.places(S) if v.mut]
        if not ps:
            return self.let(S)
        place = self.r.choice(ps)[1]
        return self.one(
            (1, lambda: [f"{place}.push_str(&{self.value(S)})"]),
            (1, lambda: [f"{place} = {self.value(S)}"]),
            (1, lambda: [f'print!("{{}} ", {place})']),
        )

    def ignored(self):
        return self.one(
            (2, lambda: [f"mk_try({self.num()}) or ignore"]),
            (2, lambda: [f"mk_opt({self.num()}) or ignore"]),
            (2, lambda: [f"let _ = {self.value(self.r.choice(OWNING))}"]),
            (2, lambda: [f"{self.value(D)}.seen()"]),
        )

    def show(self):
        return self.one(
            (3, lambda: [f"print!(\"p{{}},{{}} \", {self.num()}, {self.num()})"]),
            (1, lambda: [f"tap({self.num()})"]),
        )

    def body(self, n, new=(), loop=False):
        """Statements of a block; `new` are the names it starts with."""
        self.scopes.append(list(new))
        self.loops += loop
        for v in new:
            v.loop = self.loops
        out = []
        for _ in range(n):
            out += self.stmt()
        self.loops -= loop
        self.scopes.pop()
        return ["    " + line for line in out]

    def few(self):
        return self.r.randrange(1, 4)

    def either(self, *bodies):
        """The bodies of branches: what one moves the others still have, and none has after."""
        live = [v for s in self.scopes for v in s if not v.dead]
        gone, out = set(), []
        for make in bodies:
            for v in live:
                v.dead = False
            out.append(make())
            gone.update(v for v in live if v.dead)
        for v in live:
            v.dead = v in gone
        return out

    def if_(self):
        c = self.cond()
        a, b = self.either(lambda: self.body(self.few()), lambda: self.body(self.few()))
        if self.r.random() < 0.4:
            return [f"if {c} {{"] + a + ["}"]
        return [f"if {c} {{"] + a + ["} else {"] + b + ["}"]

    def if_let(self):
        x, y = self.fresh("o"), self.fresh("o")
        subject = f"({self.value(OD)})" if self.r.random() < 0.5 else f"mk_opt({self.num()})"
        if subject == "(none)":
            subject = "mk_opt(2)"
        if self.r.random() < 0.3:
            ps = self.places(OD)
            if ps:
                place = self.r.choice(ps)[1]
                return [f"if let &{x} = {place} {{", f"    see({x})"] + self.body(1) + ["}"]
        a, b = self.either(
            lambda: self.body(self.few(), [Var(x, D, 0, False)]), lambda: self.body(self.few()))
        return [f"if let {x} = {subject} {{"] + a + ["} else {"] + b + ["}"]

    def switch(self):
        x, m, y = (self.fresh("c") for _ in range(3))
        subject = self.value(U)
        a, b, c = self.either(
            lambda: self.body(self.few(), [Var(x, "One", 0, False)]),
            lambda: self.body(self.few(), [Var(m, "Num", 0, False)]),
            lambda: self.body(self.few(), [Var(y, "Two", 0, False)]))
        return ([f"switch ({subject}) {{", f"    case One(&{x}) {{"] + a + ["    }", f"    case Num({m}) {{"]
                + b + ["    }", f"    case Two(&{y}) {{"] + c + ["    }", "}"])

    def for_(self):
        r = self.r
        x, n = self.fresh("e"), self.fresh("e")

        def of(t, head, new):
            ps = [(v, p) for v, p in self.places(t) if v.loop == self.loops]
            if not ps:
                return self.let(t)
            v, place = r.choice(ps)
            v.dead = True
            return [head(place) + " {"] + self.body(self.few(), new, True) + ["}"]

        def lent(t):
            ps = self.places(t)
            if not ps:
                return self.let(t)
            place = r.choice(ps)[1]
            return [f"for &{x} in {place} {{", f"    see({x})"] + self.body(1, loop=True) + ["}"]

        def of_map():
            ps = self.places(M)
            if not ps:
                return self.let(M)
            place = r.choice(ps)[1]
            return [f"for {n}, &{x} in {place} {{", f"    three({n}, see({x}), 1)"] + self.body(1, loop=True) + ["}"]

        def counted():
            return ([f"for {n} in 0..{r.randrange(1, 4)} {{"]
                    + self.body(self.few(), [Var(n, I, 0, False)], True) + ["}"])

        def while_():
            head = [f"let mut {n} = 0", f"while {n} < {r.randrange(1, 4)} {{", f"    {n} += 1"]
            return head + self.body(self.few(), loop=True) + ["}"]

        def own():
            """An iterator, moved in, or made for the loop."""
            k = r.randrange(5)
            new, does = [], []
            if k == 0:
                new, head, it = [Var(n, I, 0, False)], n, self.value(C)
            elif k == 1:
                head, does, it = f"&{x}", [f"    see({x})"], self.value(W)
            elif k == 2:
                new, head = [Var(x, D, 0, False)], x
                it = f"Makes{{ like: {self.value(D)}, left: {r.randrange(4)} }}"
            elif k == 3:
                new, head, it = [Var(n, I, 0, False)], n, f"Bag{{ n: {self.num()} % 4 }}"
            else:
                head, does = f"{n}, &{x}", [f"    three(see({x}), {n} as i32, 1)"]
                it = f"some_list({r.randrange(4)}).indexed()"
            return [f"for {head} in ({it}) {{"] + does + self.body(self.few(), new, True) + ["}"]

        def pairs():
            ps = self.places(LN)
            if not ps:
                return self.let(LN)
            head = f"for &{x}, {n} in {r.choice(ps)[1]} {{"
            return [head, f"    three(see({x}), {n}, 1)"] + self.body(1, loop=True) + ["}"]

        def nested():
            """A loop left from inside another by its name."""
            out = self.fresh("out")
            self.loops += 1
            xs, subject = self.fresh("v"), self.value(AD)
            self.loops -= 1
            inner = self.body(self.few(), [Var(x, D, 0, False)], True)
            leave = [f"    if {self.cond()} {{", f"        {r.choice(['break', 'continue'])} {out}", "    }"]
            inner = [f"tap({n})", f"let {xs}: {AD} = {subject}", f"for {x} in {xs} {{"] + inner + leave + ["}"]
            return [f"{out}: for {n} in 0..2 {{"] + ["    " + line for line in inner] + ["}"]

        return self.one(
            (4, own),
            (1, pairs),
            (2, nested),
            (3, lambda: of(AD, lambda p: f"for {x} in {p}", [Var(x, D, 0, False)])),
            (3, lambda: of(ADN, lambda p: f"for {x}, {n} in {p}", [Var(x, D, 0, False), Var(n, I, 0, False)])),
            (1, lambda: of(ADN, lambda p: f"for {x} in {p}", [Var(x, DN, 0, False)])),
            (1, lambda: lent(AD)),
            (1, lambda: lent(LD)),
            (1, of_map),
            (3, counted),
            (1, while_),
        )

    def error(self):
        """A failure, whose message may read what the function is about to drop."""
        ps = self.places(D)
        what = f"{self.r.choice(ps)[1]}.id" if ps and self.r.random() < 0.5 else self.num(2)
        return f'error("wrong by {{}}", {what})'

    def failing(self):
        """A call that may fail, and what is done about it."""
        ps = self.places(D)
        lent = f"&{self.r.choice(ps)[1]}" if ps and self.r.random() < 0.5 else f"&{self.value(D, 2)}"
        call = self.one(
            (3, lambda: f"check({lent}, {self.num(2)})"),
            (2, lambda: f"hand_in({self.value(D, 2)}, {self.num(2)})"),
        )
        e = self.fresh("e")
        # `or return` hands the failure on where the function may fail, and is refused elsewhere.
        return self.one(
            (4 if self.fails else 0.1, lambda: [f"{call} or return"]),
            (2 if self.fails else 0.1, lambda: self.let_try()),
            (1, lambda: [f"{call} or ignore"]),
            (1, lambda: [f"{call} or return {self.result()}".rstrip()]),
            (2, lambda: [f"{call} or {{ {e} ->", f'    print!("e{{}} ", {e}.message.len())', "}"]),
        )

    def let_try(self):
        made = self.r.choice(["mk_try", "passed"])
        text, name = f"{made}({self.num(2)}) or return", self.fresh("v")
        self.scopes[-1].append(Var(name, D, self.loops, True))
        return [f"let mut {name} = {text}"]

    def endless(self):
        """A `loop` that only a `return` or a failure leaves, which it does on its third turn."""
        turn = self.fresh("turn")
        head = [f"let mut {turn} = 0", "loop {", f"    {turn} += 1", f"    if {turn} > 2 {{"]
        self.loops += 1
        head += [f"        return {self.result()}".rstrip(), "    }"]
        self.loops -= 1
        return head + self.body(self.few(), loop=True) + ["}"]

    def ending(self):
        """How the function ends. Without a value to give, in any statement at all: what the last one
        made is dropped where the function is left, and a branch's end is the function's (T-1090)."""
        if self.r.random() < 0.12:
            return self.endless()
        if self.ret is None:
            return self.one(
                (4, self.if_let),
                (3, self.switch),
                (2, self.if_),
                (2, self.for_),
                (3, self.failing),
                (2, self.ignored),
                (1, lambda: ["{"] + self.body(self.few()) + self.nested_end() + ["}"]),
                (3, self.stmt),
                (1, lambda: [f"return {self.result()}".rstrip()]),
            )
        if self.fails and self.r.random() < 0.3:
            # The call's own failure is the function's.
            if self.ret == D:
                return [f"return {self.r.choice(['mk_try', 'passed'])}({self.num()})"]
            if self.ret == I:
                return [f"return num_try({self.num()})"]
            return [f"return {self.error()}"]
        if self.r.random() < 0.15:
            c = self.cond()
            a, b = self.either(self.last_value, self.last_value)
            return [f"if {c} {{"] + a + ["} else {"] + b + ["}"]
        # A bare local, which is handed over in place, half of the time there is one.
        vs = [v for v in self.scopes[1] if v.t == self.ret and not v.dead]
        back = self.r.choice(vs).name if vs and self.r.random() < 0.6 else self.value(self.ret)
        return [f"return {back}"]

    def last_value(self):
        """A branch that ends the function."""
        return self.body(1) + [f"    return {self.result()}"]

    def nested_end(self):
        return ["    " + line for line in self.one((2, self.if_let), (1, self.switch), (1, self.failing))]

    def leave(self):
        if self.loops and self.r.random() < 0.7:
            return [f"if {self.cond()} {{", f"    {self.r.choice(['break', 'continue'])}", "}"]
        return [f"if {self.cond()} {{", f"    return {self.result()}".rstrip(), "}"]

    def defer(self):
        # What it reads is read at the end of the scope, so nothing may move it meanwhile: the
        # checker's business, and the reason this one is often refused.
        k = self.r.random()
        ps = [(v, x) for v, x in self.places(D)]
        if ps and k < 0.35:
            return [f"defer see(&{self.r.choice(ps)[1]})"]
        ps = [(v, x) for v, x in ps if v.mut]
        if ps and k < 0.55:
            return [f"defer set(&mut {self.r.choice(ps)[1]}, mk())"]
        ns = [v.name for v in self.vars(I) if v.mut]
        if ns and k < 0.8:
            return [f"defer {self.r.choice(ns)} += 10"]
        if k < 0.9:
            x = self.fresh("v")
            return ["defer {", f"    let {x} = mk()", f"    see(&{x})", "}"]
        return [f"defer tap({self.r.randrange(9)})"]

    def view(self):
        """A view kept over what comes next, which may end what it looks at."""
        ps = self.places(D)
        if not ps:
            return self.let()
        r = self.fresh("r")
        out = [f"let {r} = &{self.r.choice(ps)[1]}"]
        if self.r.random() < 0.6:
            out += self.stmt()
        return out + [f"see({r})"]

    def stored(self):
        """A view stored where a reference refers, often of what ends first, and read after (T-1136)."""
        r = self.r
        xs, ys, q, p = (self.fresh(x) for x in "xyqp")
        kind = r.randrange(4)
        view = lambda of: f"&mut {of}[..]" if kind == 0 else f"{of}[..]"
        head, at, reads = [
            # The reference is to a slice with no name.
            ([f"let mut {p} = &mut {xs}[..]"], p, [p]),
            ([f"let mut {q}: &[]Loud = {xs}[..]", f"let {p} = &mut {q}"], p, [p, q]),
            ([f"let mut {q} = ({xs}[..], 1)", f"let {p} = &mut {q}"], f"{p}.0", [f"{p}.0", f"{q}.0"]),
            ([f"let mut {q} = Slot{{ at: {xs}[..] }}", f"let {p} = &mut {q}"], f"{p}.at", [f"{p}.at", f"{q}.at"]),
        ][kind]
        store = f"{at} = {view(ys)}"
        if kind and r.random() < 0.3:
            store = f"put_view(&mut {at if kind > 1 else q}, {ys}[..])"
        make, inside = f"let mut {ys} = some_list({r.randrange(1, 4)})", r.random() < 0.5
        out = [f"let mut {xs} = some_list(2)"] + ([] if inside else [make]) + head
        out += ["{"] + ([f"    {make}"] if inside else []) + [f"    {store}"] + self.body(1) + ["}"]
        after = r.random()
        if after < 0.3:
            out.append(f"{at} = {view(xs)}")
        elif after < 0.6 and not inside:
            out.append(r.choice([f"{ys}.push({self.value(D)})", f"{ys} = some_list(1)", f"{ys}.clear()"]))
        read = r.choice(reads)
        return out + [f"if {read}.len > 0 {{", f"    see(&{read}[0])", "}"]

    def one_expression(self):
        """What a part of an expression refers to, and another part that may free it (T-1302)."""
        r = self.r
        xs, v = self.fresh("x"), self.fresh("v")
        of_lists = r.random() < 0.3
        make = "some_lists(3)" if of_lists else "some_list(3)"
        head = [f"let mut {xs} = {make}"]
        i = r.randrange(2)
        if r.random() < 0.2:
            at = f"(tap({i}) as usize)"
        elif of_lists:
            at = f"grown_lists(&mut {xs}, {i})"
        else:
            at = f"{r.choice(['grown', 'grown', 'replaced'])}(&mut {xs}, {i})"
        kind = r.randrange(5)
        if of_lists:
            # An element's elements, which are not where the list's are.
            view = r.choice([f"{xs}[2]", f"{xs}[2][..]", f"row_of({xs}[2][..])"])
        elif kind == 0:
            view = xs
        elif kind == 1:
            view = f"row_of({xs}[..])"
        elif kind == 2:
            head.append(f"let {v} = &mut {xs}[..]")
            view = v
        elif kind == 3:
            head.append(f"let {v} = ({xs}[..], 1)")
            view = f"{v}.0"
        else:
            head.append(f"let {v} = {xs}[..]")
            view = v
        w = self.fresh("w")
        slice = view if "[..]" in view or view.startswith(v) else f"{view}[..]"
        return head + r.choice([
            lambda: [f"see(&{view}[{at}])"],
            lambda: [f"{view}[{at}].seen()"],
            lambda: [f"tap({view}[{at}].id)"],
            lambda: [f"see_all({view}[{at}..])"],
            lambda: [f"see_all({view}[0..{at}])"],
            lambda: [f"let {w} = {view}[{at}..]", f"see(&{w}[0])"],
            lambda: [f"let {w} = &{view}[{at}]", f"see({w})"],
            lambda: [f"part_of({slice}, {at})"],
            lambda: [f"tap({view}[0].id + ({at} as i32) + {view}[1].id)"],
            lambda: [f"three({view}[0].id, {at} as i32, {view}[1].id)"],
            lambda: [f"let {w} = ({slice}, {at})", f"see(&{w}.0[{w}.1])"],
            lambda: [f"let {w} = [{slice}, {view}[{at}..]]", f"see(&{w}[0][0])"],
            lambda: [f"for {w} in {at}..{view}.len {{", f"    see(&{view}[{w}])", "}"] if view == v else
                    [f"for {w} in {at}..2 {{", f"    see(&{view}[{w}])", "}"],
            lambda: [f"if {view}[{at}].id % 2 == {view}[0].id % 2 {{", "    tap(1)", "}"],
            lambda: [f"let {w} = Slot{{ at: {view}[{at}..] }}", f"see(&{w}.at[0])"],
            # Run as written, and held in the order declared: `first`, then `second` (T-1303).
            lambda: [f"let {w} = Both{{ second: {at} as i32, first: {view}[0].id }}", f"tap({w}.first + {w}.second)"],
            lambda: [f"let {w} = Both{{ second: {view}[0].id, first: {at} as i32 }}", f"tap({w}.first + {w}.second)"],
        ])()

    def kept(self):
        """A reference kept in something, and read by one of several ways after what it refers to may have
        been freed, by its own name, through a list of `&mut` or in the same expression (T-1343)."""
        r = self.r
        xs, ys, h, o, x = (self.fresh(n) for n in "xyhox")
        i, j = r.randrange(3), r.randrange(3)
        of = f"&{xs}[{i}]"
        other = f"&{r.choice([xs, ys])}[{j}]"
        make, one, uses, beside = r.choice([
            ([f"let {h} = [{of}, {other}]"], f"{h}[0]", [f"first_of({h})"], "grown_beside_two"),
            ([f"let {h} = ({of}, {j})"], f"{h}.0", [f"see(same_view({h}).0)"], "grown_beside_pair"),
            ([f"let mut {h} = List<&Loud>()", f"{h}.push({of})", f"{h}.push({other})"], f"{h}[0]",
             [f"see({h}[{h}.len() - 1])"], None),
            ([f"let {h}: (&Loud)? = {of}"], None, [f"maybe_of({h})"], "grown_beside_maybe"),
            ([f"let {h} = Kept{{ at: {of} }}"], f"{h}.at", [f"{h}.seen()", f"see({h}.it())"], None),
            ([f"let {h} = [Kept{{ at: {of} }}, Kept{{ at: {other} }}]"], f"{h}[0].at",
             [f"{h}[0].seen()", f"see({h}[0].it())"], None),
            ([f"let {h} = (Kept{{ at: {of} }}, {j})"], f"{h}.0.at", [f"{h}.0.seen()"], None),
            ([f"let mut {h} = List<Kept>()", f"{h}.push(Kept{{ at: {of} }})"], f"{h}[0].at",
             [f"{h}[0].seen()"], None),
        ])
        head = [f"let mut {xs} = some_list(3)", f"let mut {ys} = some_list(3)"]
        ends = [f"{xs}.push(mk())", f"{xs}.clear()", f"{xs} = some_list(1)", f"grown(&mut {xs}, 0)",
                f"{ys}.push(mk())", f"{xs}[{j}] = mk()"]
        if r.random() < 0.5:
            # The list is reached through references kept in another.
            head += r.choice([[f"let mut {o} = List<&mut List<Loud>>()", f"{o}.push(&mut {xs})"],
                              [f"let {o} = [&mut {xs}]"]])
            w = self.fresh("w")
            ends += [f"{o}[0].push(mk())", f"{o}[0].clear()", f"{o}[0] = some_list(1)",
                     f"grown({o}[0], 0)", f"for {w} in {o} {{\n    {w}.push(mk())\n    {w}.push(mk())\n}}"]
        out = head + make
        if one and r.random() < 0.5:
            out.append(f"let {x} = {one}")
            uses = [f"see({x})"]
        elif one:
            uses.append(f"see({one})")
        use, end = r.choice(uses), r.choice(ends)
        if beside and r.random() < 0.2:
            return out + [f"{beside}(&mut {r.choice([xs, ys])}, {h})"]
        if r.random() < 0.2:
            return out + [f"tap({use} + (grown(&mut {xs}, 0) as i32) + {use})"]
        if r.random() < 0.2:
            return out + ["for _ in 0..2 {", f"    {use}", *("    " + l for l in end.split("\n")), "}"]
        # Often with the end after the use, which is right: such a program must run.
        both = [end, use] if r.random() < 0.35 else [use, end]
        return out + both
    def over_references(self):
        """A loop over references, whose body may free what they refer to (T-1304)."""
        r = self.r
        xs, ys, o, w = self.fresh("x"), self.fresh("x"), self.fresh("o"), self.fresh("w")
        head = [f"let mut {xs} = some_list(3)", f"let mut {ys} = some_list(3)"]
        names, seen, whole = w, f"see({w})", False
        kind = r.randrange(9)
        if kind == 0:
            over = f"[&{xs}[0], &{ys}[1], &{xs}[2]]"
        elif kind == 1:
            head.append(f"let {o} = [&{xs}[0], &{ys}[1]]")
            over = r.choice([o, f"{o}[..]"])
        elif kind == 2:
            head += [f"let mut {o} = List<&Loud>()", f"{o}.push(&{xs}[0])", f"{o}.push(&{ys}[1])"]
            over = o
        elif kind == 3:
            head += [f"let mut {o} = List<&[]Loud>()", f"{o}.push({xs}[..])", f"{o}.push({ys}[1..])"]
            over, seen = r.choice([o, f"{o}.iter()"]), f"see_all({w})"
        elif kind == 4:
            names, over, seen = f"&{w}, _", f"[({xs}[..], 1), ({ys}[..], 2)]", f"see(&{w}[0])"
        elif kind == 5:
            over, whole = f"[&mut {xs}, &mut {ys}]", True
        elif kind == 6:
            head += [f"let mut {o} = List<&mut List<Loud>>()", f"{o}.push(&mut {xs})", f"{o}.push(&mut {ys})"]
            over, whole = o, True
        elif kind == 7:
            head.append(f"let {o} = {ys}[..]")
            over, seen = f"[1, 2, 3][..].filter(fn(e) {{ return e > 1 || see(&{o}[0]) > 0 }})", f"tap({w})"
        else:
            over, seen = f"[Slot{{ at: {xs}[..] }}, Slot{{ at: {ys}[1..] }}]", f"see(&{w}.at[0])"
        frees = r.choice([f"let _ = grown(&mut {xs}, 0)", f"let _ = replaced(&mut {ys}, 0)", "tap(0)"])
        if whole:
            frees = r.choice([f"let _ = grown({w}, 0)", f"{w}.push(mk())", f"see(&{w}[0])"])
            seen = f"tap({w}.len() as i32)"
        body = [seen, frees] + r.choice([[], [], ["break"], [f"see(&{ys}[0])"]])
        kept = r.random() < 0.3
        if kept:
            head.append(f"let {w}_0 = &{r.choice([xs, ys])}[0]")
        return head + [f"for {names} in {over} {{"] + [f"    {line}" for line in body] + ["}"] + \
            [f"see({w}_0)" if kept else f"see(&{xs}[0])"]

    def moved_about(self):
        """A view into one element, kept while the elements change places and one is replaced (T-1138)."""
        r = self.r
        xs, v = self.fresh("x"), self.fresh("v")
        a, b, c = r.randrange(3), r.randrange(3), r.randrange(3)
        turn = r.choice([f"{xs}.swap({a}, {b})", f"{xs}.swap({a}, {b})", f"{xs}.reverse()",
                         f"{xs}.insert_at({b}, some_list(1))", f"{xs}.push(some_list(1))"])
        return [f"let mut {xs} = some_lists(3)", f"let {v} = {xs}[{a}][..]", turn, f"{xs}[{c}] = some_list(1)",
                f"if {v}.len > 0 {{", f"    see(&{v}[0])", "}"]

    def apart(self):
        a, b = self.fresh("v"), self.fresh("v")
        t = self.r.choice([DN, DD])
        text = self.value(t)
        self.scopes[-1] += [Var(a, D, self.loops, False), Var(b, I if t == DN else D, self.loops, False)]
        return [f"let ({a}, {b}) = {text}"]

    def set_call(self):
        ps = [(v, x) for v, x in self.places(D) if v.mut]
        if not ps:
            return self.let(D)
        return [f"set(&mut {self.r.choice(ps)[1]}, {self.value(D)})"]

    def stmt(self):
        self.budget -= 1
        if self.budget < 0:
            return self.show()
        return self.one(
            (8, self.let),
            (4, self.assign),
            (2, self.push),
            (2, self.insert),
            (2, self.closure),
            (1, self.retain),
            (1, self.lists),
            (1, self.text),
            (1, lambda: [f"shelve({self.value(D)})"]),
            (2, self.ignored),
            (2, self.failing),
            (2, self.show),
            (3, self.if_),
            (2, self.if_let),
            (2, self.switch),
            (4, self.for_),
            (2, self.leave),
            (2, self.defer),
            (2, self.view),
            (1, self.stored),
            (0.5, self.moved_about),
            (1.5, self.one_expression),
            (1, self.kept),
            (1, self.over_references),
            (1, self.apart),
            (1, self.set_call),
            (1, lambda: ["{"] + self.body(self.few()) + ["}"]),
        )

    def function(self, name, size):
        self.n, self.loops, self.budget = 0, 0, size * 2
        self.ret = None if self.r.random() < 0.35 else self.r.choice(OWNING + [D, D, I])
        self.fails = self.r.random() < 0.45
        self.scopes = [[Var("n", I, 0, False), Var("p", D, 0, False)]]
        lines = [f"let mut k = n"]
        self.scopes.append([Var("k", I, 0, True)])
        for _ in range(size):
            lines += self.stmt()
        lines += self.ending()
        body = "\n".join("    " + line for text in lines for line in text.split("\n"))
        gives = "" if self.ret is None and not self.fails else \
            f" {'!->' if self.fails else '->'} {self.ret or 'void'}"
        return f"fn {name}(n: i32, p: Loud){gives} {{\n{body}\n}}\n"


def functions(seed, cases, size):
    g = Gen(random.Random(seed))
    return [g.function(f"case_{i}", size) for i in range(cases)]


LISTS = """view struct Slot {
    pub at: &[]Loud
}

view struct Kept {
    pub at: &Loud

    pub fn seen(&self) -> i32 {
        return see(self.at)
    }

    pub fn it(&self) -> &Loud in self.at {
        return self.at
    }
}

fn first_of(h: [2]&Loud) -> i32 {
    return see(h[0])
}

fn maybe_of(h: (&Loud)?) -> i32 {
    if let x = h {
        return see(x)
    }
    return 0
}

fn same_view<view T>(v: T) -> T in v {
    return v
}

/// What is kept in `h` must not be of `xs`, which only the caller can see.
fn grown_beside_pair(xs: &mut List<Loud>, h: (&Loud, i32)) -> i32 kills xs {
    xs.push(mk())
    xs.reserve(100)
    return see(h.0)
}

fn grown_beside_two(xs: &mut List<Loud>, h: [2]&Loud) -> i32 kills xs {
    xs.clear()
    return see(h[1])
}

fn grown_beside_maybe(xs: &mut List<Loud>, h: (&Loud)?) -> i32 kills xs {
    xs = some_list(1)
    return maybe_of(h)
}

struct Both {
    pub first: i32
    pub second: i32
}

fn put_view(to: &mut &[]Loud, v: &[]Loud) sends v to to {
    to = v
}

fn some_pairs(n: i32) -> List<(Loud, i32)> {
    let mut xs = List<(Loud, i32)>()
    for i in 0..n {
        xs.push((mk(), i))
    }
    return xs
}

fn some_list(n: i32) -> List<Loud> {
    let mut xs = List<Loud>()
    for _ in 0..n {
        xs.push(mk())
    }
    return xs
}

"""


def program(fns):
    """The program, and the first line of each function."""
    text, at = PRELUDE + LISTS, {}
    for name, f in fns:
        at[text.count("\n") + 1] = name
        text += f + "\n"
    text += "on start() {\n"
    for name, f in fns:
        fails, ret = head_of(f)
        for n in (1, 2):
            call = ("" if ret == "void" else "let _back = ") + f"{name}({n}, mk())"
            if fails:
                left = "" if ret == "void" else "            continue\n"
                call += f' or {{ e ->\n            print!("E{{}} ", e.message)\n{left}        }}'
            # A loop of one turn, which a failure that leaves no value goes on from.
            text += f'    print!("\\n{name} {n}: ")\n    for _ in 0..1 {{\n        {call}\n        print!("| ")\n    }}\n'
    return text + '    println!("")\n}\n', at


# --- running ---------------------------------------------------------------------------


def run(args, env=None, timeout=300):
    """The exit code, output and errors of a command, whose own children end with it: a program that
    loops for ever is one of `dz`'s, and outlived it."""
    own = {} if os.name == "nt" else {"start_new_session": True}
    p = subprocess.Popen([str(a) for a in args], stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env, **own)
    try:
        out, err = p.communicate(timeout=timeout)
    except subprocess.TimeoutExpired:
        if os.name == "nt":
            subprocess.run(["taskkill", "/T", "/F", "/PID", str(p.pid)], capture_output=True)
        else:
            os.killpg(p.pid, signal.SIGKILL)
        p.communicate()
        return -999, "", "TIMEOUT"
    text = lambda b: b.decode("utf8", "replace").replace("\r\n", "\n")
    return p.returncode, text(out), text(err)


def write(folder, text):
    (folder / "src").mkdir(parents=True, exist_ok=True)
    (folder / "dazzle.toml").write_bytes(MANIFEST.encode())
    (folder / "src/main.dz").write_bytes(text.encode())


def refused_at(dz, folder, env):
    """The codes and lines of the errors `dz check` gives."""
    code, out, err = run([dz, "check", folder, "--format=json"], env)
    found = []
    text = out + err
    try:
        said = json.loads(out)
        said = said.get("diagnostics", said) if isinstance(said, dict) else said
    except ValueError:
        said = [json.loads(line) for line in text.split("\n") if line.startswith("{")]
    for d in said:
        if d.get("severity") != "error":
            continue
        where = d.get("primary") or d.get("span") or (d.get("labels") or [{}])[0]
        start = where.get("start", where)
        line = start.get("line") if isinstance(start, dict) else where.get("line")
        found.append((d.get("code"), line or 0))
    return code, found, text


def head_of(f):
    """Whether a function may fail, and the type it gives."""
    m = re.match(r"fn \w+\(n: i32, p: Loud\)(?: (!?)-> (.*?)(?: in p@home)?)? \{\n", f)
    return bool(m[1]), m[2] or "void"


def accepted(dz, folder, fns, env, refused):
    """`fns` without those the checker refuses."""
    homes = set()
    for _ in range(12):
        changed = False
        if not fns:
            return fns, None
        text, at = program(fns)
        write(folder, text)
        code, errors, said = refused_at(dz, folder, env)
        if code == 0:
            return fns, None
        out = set()
        for c, line in errors:
            owner = max((l for l in at if l <= line), default=None)
            if owner is None:
                return [], f"the prelude is refused: {c} at line {line}\n{said[:1500]}"
            # A result that may be `p` says so, and one that never is does not: `dz check` knows.
            head = f"-> {head_of(dict(fns)[at[owner]])[1]}"
            if c in ("DZ0421", "DZ0422"):
                with_home = {"DZ0421": (f"{head} {{", f"{head} in p@home {{"),
                             "DZ0422": (f"{head} in p@home {{", f"{head} {{")}[c]
                if at[owner] not in homes:
                    homes.add(at[owner])
                    fns = [(n, f.replace(*with_home, 1) if n == at[owner] else f) for n, f in fns]
                    changed = True
                    continue
            out.add(at[owner])
            refused[c] += 1
        if not out and not changed:
            return [], f"`dz check` failed and named no line:\n{said[:1500]}"
        fns = [(n, f) for n, f in fns if n not in out]
    return [], "still refused after twelve rounds"


WARN = "-Werror"
SAN = "-g -fsanitize=address,undefined -fno-sanitize-recover=undefined"
CONFIGS = {
    "asan": (["--cc", "clang"], {"DZ_CFLAGS": f"{WARN} {SAN}"}),
    "heap": (["--cc", "clang"], {"DZ_CFLAGS": f"{WARN} {SAN}", "DZ_REGIONS": "0"}),
    "tcc": ([], {}),
    "gcc": (["--cc", "gcc", "--release"], {"DZ_CFLAGS": WARN}),
    "cl": (["--cc", "cl", "--release"], {"DZ_CFLAGS": "/WX"}),
    # A `dz` built with the feature `cranelift` alone has it (T-1060): only where `--on` names it.
    "clif": (["--backend", "cranelift"], {}),
    "clif2": (["--backend", "cranelift", "--release"], {}),
}
NAMED = ("clif", "clif2")


def environment(work):
    env = dict(os.environ)
    env["DZ_CACHE_DIR"] = str(work / "cache")
    if os.name == "nt":
        env["ASAN_OPTIONS"] = "detect_leaks=0"
        for d in Path(r"C:\Program Files\LLVM\lib\clang").glob("*/lib/windows"):
            env["PATH"] = f"{d};{env['PATH']}"
    env.pop("DZ_CC", None)
    return env


def ledger(out):
    """What is wrong with the values made and dropped, by the case it happened in."""
    made, gone, wrong = {}, {}, []
    case = "?"
    for word in re.split(r"[ \n]+", out):
        if word.startswith("case_"):
            case = word
        m = re.fullmatch(r"([+~])(-?\d+)", word)
        if not m:
            continue
        sign, i = m[1], int(m[2])
        if sign == "+":
            made[i] = case
        elif i not in made:
            wrong.append((case, f"~{i} was never made"))
        elif i in gone:
            wrong.append((case, f"~{i} is dropped twice"))
        else:
            gone[i] = case
    wrong += [(c, f"{i} is never dropped") for i, c in made.items() if i not in gone]
    return wrong


def verdict(dz, folder, fns, env, configs):
    """What is wrong with a program: `(kind, case, text)`, one of each kind and case."""
    text, _ = program(fns)
    outs, wrong = {}, []
    for c in configs:
        args, extra = CONFIGS[c]
        to = folder.parent / f"{folder.name}_{c}"
        shutil.rmtree(to, ignore_errors=True)
        write(to, text)
        code, out, err = run([dz, "run", to, *args], {**env, **extra})
        if code != 0:
            case = (re.findall(r"^(case_\d+)", out, re.M) or ["build"])[-1]
            said = re.sub(r"^warning\[DZ.*?(?=\n\n)", "", err, flags=re.M | re.S).strip()
            # What the cut keeps: a program that stops building is not one that crashes.
            kind = "does not build" if " failed on " in err else f"fails ({code})"
            if "AddressSanitizer" in err:
                kind = (re.findall(r"AddressSanitizer: ([\w-]+)", err) or ["sanitizer error"])[0]
                said = "\n".join(re.findall(
                    r"^.*(?:ERROR: Addr|#\d+ .*main\.dz:\d|freed by|allocated by).*$", err, re.M))[:1800]
            wrong.append((f"{c}: {kind}", case, said[-1800:]))
        else:
            outs[c] = out
        shutil.rmtree(to, ignore_errors=True)
    for c, out in list(outs.items())[:1]:
        wrong += [("ledger", case, what) for case, what in ledger(out)]
    if outs:
        (first, want), *rest = outs.items()
        for c, out in rest:
            for a, b in zip(want.split("\n"), out.split("\n")):
                if a != b:
                    wrong.append((f"{c} is not {first}", a.split(" ")[0], f"{first}: {a}\n{c}: {b}"))
    seen, out = set(), []
    for kind, case, what in wrong:
        if (kind, case) not in seen:
            seen.add((kind, case))
            out.append((kind, case, what))
    return out


def one(seed, a, dz, work, env, configs):
    refused = collections.Counter()
    folder = work / f"s{seed}"
    fns = [(f"case_{i}", f) for i, f in enumerate(functions(seed, a.cases, a.size))]
    fns, bad = accepted(dz, folder, fns, env, refused)
    found = [("refused", "", bad)] if bad else []
    if fns:
        found = verdict(dz, folder, fns, env, configs)
    shutil.rmtree(folder, ignore_errors=True)
    return seed, fns, found, refused


def cut(dz, work, env, fns, found, configs):
    """The lines of the failing function that it takes to fail the same way."""
    kind, case, _ = found
    every = fns
    fns = [(n, f) for n, f in fns if n == case] or fns
    folder = work / "cut"

    def fails(fns):
        text, _ = program(fns)
        write(folder, text)
        if refused_at(dz, folder, env)[0] != 0:
            return False
        return any(k == kind for k, _, _ in verdict(dz, folder, fns, env, configs))

    if not fails(fns):
        # What a crash printed last is not always where it went wrong: find the function.
        fns = every
        if not fails(fns):
            return fns, False
        while len(fns) > 1:
            half = len(fns) // 2
            part = next((p for p in (fns[:half], fns[half:]) if fails(p)), None)
            if part is None:
                return fns, True
            fns = part
    name, f = fns[0]
    lines = f.split("\n")
    size = max(1, len(lines) // 2)
    while size:
        i = 1
        while i < len(lines) - 2:
            # A block goes whole, or its braces would not match.
            piece = lines[i:i + size]
            if sum(l.count("{") - l.count("}") for l in piece) == 0:
                less = lines[:i] + lines[i + size:]
                if fails([(name, "\n".join(less))]):
                    lines = less
                    continue
            i += 1
        size //= 2
    body = "\n".join(lines)
    # Then each expression, for a plain value or for one of its own parts.
    at = body.index("\n")
    while at < len(body):
        for end, less in shorter(body, at):
            if fails([(name, less)]):
                body = less
                break
        else:
            at += 1
    return [(name, body)], True


def shorter(body, at):
    """`body` with the call, tuple, list or literal that starts at `at` made less, least first."""
    if at and (body[at - 1].isalnum() or body[at - 1] in "_."):
        return
    m = re.match(r"[A-Za-z_][\w:]*(?:<[^()]*?>)?[({]|[(\[]", body[at:])
    if not m or m[0][:-1] in ("print!", "fn", "else", "case", "default", "mk"):
        return
    depth, i, cuts = 1, at + m.end(), [at + m.end()]
    while depth and i < len(body):
        c = body[i]
        depth += (c in "([{") - (c in ")]}")
        if c == "," and depth == 1:
            cuts.append(i + 1)
        i += 1
    if depth or "\n" in body[at:i] and m[0][-1] == "{":
        return
    cuts.append(i)
    parts = [re.sub(r"^\w+: ", "", body[a:b - 1].strip()) for a, b in zip(cuts, cuts[1:])]
    for new in ["mk()", "1"] + [p for p in parts if p]:
        if len(new) < i - at:
            yield i, body[:at] + new + body[i:]


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--count", type=int, default=1)
    p.add_argument("--cases", type=int, default=25, help="functions in a program")
    p.add_argument("--size", type=int, default=7, help="statements in a function")
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--on", default="", help="which of " + ",".join(CONFIGS))
    p.add_argument("--work", type=os.path.abspath, default=str(ROOT / "target/fuzz_mix"))
    p.add_argument("--print", action="store_true")
    p.add_argument("--refused", action="store_true")
    p.add_argument("--cut", action="store_true")
    a = p.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    work = Path(a.work)
    at = [os.environ.get("DZ"), ROOT / f"target/release/dz{EXE}", ROOT / f"target/debug/dz{EXE}"]
    dz = next((Path(x).resolve() for x in at if x and Path(x).exists()), None)
    if dz is None:
        sys.exit("no `dz`: build one with `cargo build --release -p dz`, or name it in DZ")
    env = environment(work)
    if a.print:
        fns = [(f"case_{i}", f) for i, f in enumerate(functions(a.seed, a.cases, a.size))]
        fns, bad = accepted(dz, work / "print", fns, env, collections.Counter())
        print(bad or program(fns)[0])
        return
    need = {"asan": "clang", "heap": "clang", "tcc": None, "gcc": "gcc", "cl": None}
    configs = [c for c in (a.on.split(",") if a.on else CONFIGS) if a.on or c not in NAMED]
    if not a.on:
        configs = [c for c in configs if need[c] is None or shutil.which(need[c])]
        if os.name != "nt":
            configs.remove("cl")
    refused, ran, failed = collections.Counter(), 0, 0
    with ThreadPoolExecutor(a.jobs) as ex:
        jobs = [ex.submit(one, s, a, dz, work, env, configs) for s in range(a.seed, a.seed + a.count)]
        for j in jobs:
            seed, fns, found, no = j.result()
            refused += no
            ran += len(fns)
            if not found:
                continue
            failed += 1
            to = work / "findings" / str(seed)
            shutil.rmtree(to, ignore_errors=True)
            write(to, program(fns)[0])
            report = "\n\n".join(f"## {k} in {c}\n{w}" for k, c, w in found)
            (to / "found.txt").write_text(report, encoding="utf-8")
            print(f"seed {seed}: {len(found)} wrong, {to}")
            for kind, case, what in found[:6]:
                print(f"  {kind} in {case}: " + what.strip().split("\n")[0][:230])
            if a.cut:
                less, same = cut(dz, work, env, fns, found[0], configs)
                print("\n".join(f for _, f in less) if same else "  it does not fail alone")
            sys.stdout.flush()
    print(f"{a.count} programs, {ran} functions run of {a.count * a.cases}, on {', '.join(configs)}; {failed} programs wrong")
    if a.refused:
        for c, n in refused.most_common():
            print(f"  {c}: {n}")
    sys.exit(failed > 0)


if __name__ == "__main__":
    main()
