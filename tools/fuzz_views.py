#!/usr/bin/env python3
"""Programs that keep a view somewhere, free what it is of, and use it: every one must be refused.

`fuzz_ties.py` ends memory in many ways and keeps the views of it in locals. Here the ways to end it are
few, and the view is kept in everything that can hold one: a tuple, an array, an optional, a view struct,
a closure, each container, and these in each other. It then goes through a call, a loop, a copy, a
reference, a field or a method before it is used (T-1357). The programs are of four families:

- `holder`: each thing that holds a view, reached directly, by reference, by a copy or in a function,
  over five ways to end the memory;
- `across`: each, given to a function or got from one, kept in a container, looped over, captured;
- `stored`: each, stored where it outlives the memory, returned, in a field, in a method;
- `reach`: each way to reach a `&i32`, with each thing done with it.

A program that is accepted is built with AddressSanitizer, with every value on the heap, and run. Those in
`VALID` are right: they copy the numbers and not the view. Any other that is accepted is a hole, whether
or not the sanitizer sees it, and so is a valid one that is refused.

    cargo build --release -p dz
    python3 tools/fuzz_views.py --count=300 --seed=7      # as many at random, a minute
    python3 tools/fuzz_views.py --count=0                 # all of them, after a change to the ties check
    python3 tools/fuzz_views.py --only=across --count=0   # those of one family, or by name: `lr_cap,tp_id`
    python3 tools/fuzz_views.py --only=lr_cap --print     # one program, as it is checked

What is wrong is written to `target/fuzz_views/findings/<name>/`, to be cut down and added to
`tests/errors`. A refusal by a code that is not one of the ownership check's says that the program itself is
wrong, as after a change to the language, and is counted as wrong too.
"""
import argparse
import os
import random
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ".exe" if os.name == "nt" else ""
MANIFEST = '[module]\nname    = "fuzz"\nsources = ["src/**/*.dz"]\n\n[dependencies]\nstd = { open = true }\n'

# The rules of ownership and of ties (spec §6.4, §6.7), and of who may be given what (§22).
RULES = set(
    "DZ0401 DZ0407 DZ0412 DZ0413 DZ0414 DZ0415 DZ0420 DZ0421 DZ0422 DZ0424 DZ0428 DZ0430 DZ0436 DZ0438".split()
)

# A closure that reads a number out of `l` when it is called holds no view of the storage, but `l`.
VALID = {f"cl_{r}_{k}" for r in ("direct", "byref", "copy", "bymut") for k in ("push", "assign", "viaref", "loop")}
VALID.add("cl_ingen_loop")

PRELUDE = '''fn nums(n: i32) -> List<i32> {
    let mut l = List<i32>()
    for i in 0..n { l.push(i) }
    return l
}
fn add(l: &mut List<i32>) -> i32 kills l { for _ in 0..999 { l.push(5) }
return 1 }
fn eat(l: List<i32>) { let _ = l }
view struct P { pub v: &i32
pub k: i32 = 0
pub fn at(&self) -> &i32 in self { return v } }
view struct S { pub v: &[]i32
pub fn at(&self) -> &i32 in self { return &v[0] } }
view struct Q { pub p: P
pub fn at(&self) -> &i32 in self { return p.v } }
'''

ACROSS = '''fn id<view T>(x: T) -> T in x@home { return x }
view struct W<view T> { pub v: T }
'''

STORED = '''fn first<view T>(a: T, b: T) -> T in (a, b) { return a }
fn put<view T>(o: &mut List<T>, a: T) kills o sends a to o { o.push(a) }
view struct W<view T> { pub v: T }
fn wrap<view T>(a: T) -> W<T> in a@home { return W<T>{ v: a } }
'''

REACH = '''fn nums(n: i32) -> List<i32> {
    let mut l = List<i32>()
    for i in 0..n { l.push(i) }
    return l
}
fn add(l: &mut List<i32>) -> i32 kills l { for _ in 0..999 { l.push(5) }
return 1 }
fn id<view T>(x: T) -> T in x@home { return x }
fn same(a: &i32) -> &i32 in a { return a }
fn both(a: &i32, l: &mut List<i32>) kills l { let _ = add(l)
 println!("{}", a) }
view struct P { pub v: &i32
pub k: i32 = 0
pub fn at(&self) -> &i32 in self.v { return v }
pub fn sl(&self) -> &i32 in self { return v } }
view struct M { pub m: &mut List<i32>
pub fn f(&self) -> &i32 in self.m@items { return &m[0] } }
struct O { pub l: List<i32>
pub fn f(&self) -> &i32 in self.l@items { return &l[0] }
pub fn all(&self) -> &[]i32 in self.l@items { return l[..] } }
union U { A { l: List<i32> } B {} }
static ZERO: i32 = 0
'''

# What holds a view of `l`: its type, how it is made, and the `&i32` in it, `{h}` being its name.
HOLDERS = {
 "ref": ("&i32", "&l[0]", "{h}"),
 "slice": ("&[]i32", "l[..]", "{h}[0]"),
 "tuple": ("(&i32, i32)", "(&l[0], 1)", "{h}.0"),
 "tupsl": ("(i32, &[]i32)", "(1, l[..])", "{h}.1[0]"),
 "arr": ("[2]&i32", "[&l[0], &l[1]]", "{h}[0]"),
 "arrs": ("[2]&[]i32", "[l[..], l[..]]", "{h}[1][0]"),
 "p": ("P", "P{ v: &l[0] }", "{h}.v"),
 "q": ("Q", "Q{ p: P{ v: &l[0] } }", "{h}.p.v"),
 "s": ("S", "S{ v: l[..] }", "{h}.v[0]"),
 "pm": ("P", "P{ v: &l[0] }", "{h}.at()"),
 "qm": ("Q", "Q{ p: P{ v: &l[0] } }", "{h}.at()"),
 "tp": ("(P, i32)", "(P{ v: &l[0] }, 1)", "{h}.0.v"),
 "ap": ("[1]P", "[P{ v: &l[0] }]", "{h}[0].v"),
 "lp": ("List<P>", "{ let mut t = List<P>()\n t.push(P{ v: &l[0] })\n t }", "{h}[0].v"),
 "lr": ("List<&i32>", "{ let mut t = List<&i32>()\n t.push(&l[0])\n t }", "{h}[0]"),
 "ls": ("List<&[]i32>", "{ let mut t = List<&[]i32>()\n t.push(l[..])\n t }", "{h}[0][0]"),
 "lt": ("List<(&i32, i32)>", "{ let mut t = List<(&i32, i32)>()\n t.push((&l[0], 1))\n t }", "{h}[0].0"),
 "ll": ("List<List<&i32>>", "{ let mut t = List<List<&i32>>()\n t.push(List<&i32>())\n t[0].push(&l[0])\n t }", "{h}[0][0]"),
 "hm": ("HashMap<i32, &i32>", "{ let mut t = HashMap<i32, &i32>()\n t.insert(1, &l[0])\n t }", "({h}.get(&1) or return)"),
 "hs": ("HashMap<i32, &[]i32>", "{ let mut t = HashMap<i32, &[]i32>()\n t.insert(1, l[..])\n t }", "({h}.get(&1) or return)[0]"),
 "dq": ("Deque<&[]i32>", "{ let mut t = Deque<&[]i32>()\n t.push_back(l[..])\n t }", "({h}.front() or return)[0]"),
 "op": ("(&i32)?", "&l[0]", "({h} or return)"),
 "os": ("(&[]i32)?", "l[..]", "({h} or return)[0]"),
 "ovs": ("P?", "P{ v: &l[0] }", "({h} or return).v"),
 "clv": ("view fn() -> i32", "fn() -> i32 { return v[0] }", "{h}()"),
 "cl": ("view fn() -> i32", "fn() -> i32 { return l[0] }", "{h}()"),
}

# How it is reached, and the name it then has.
ROUTE = {
 "direct": ("", "h"),
 "byref": ("let r = &h", "r"),
 "copy": ("let c = h", "c"),
 "bymut": ("let r = &mut h", "r"),
 "ingen": ("", None),
}

# How the memory ends.
KILL = {
 "push": "let _ = add(&mut l)",
 "assign": "l = nums(500)",
 "arm": "if k > 1 { eat(l) }",
 "viaref": "let m = &mut l\n m.reserve(1000)",
 "loop": None,
}


# How a `&i32` into `l` is reached: what goes before, and the expression.
SOURCES = {
 "arr": ("let h = [&l[0]]", "h[0]"),
 "arrf": ("let h = [&l[0]]", "h[l.len() - 5]"),
 "tup": ("let h = (&l[0], 1)", "h.0"),
 "tup2": ("let h = ((&l[0], 1), 1)", "h.0.0"),
 "p": ("let h = P{ v: &l[0] }", "h.v"),
 "pat": ("let h = P{ v: &l[0] }", "h.at()"),
 "psl": ("let h = P{ v: &l[0] }", "h.sl()"),
 "parr": ("let h = [P{ v: &l[0] }]", "h[0].v"),
 "parrat": ("let h = [P{ v: &l[0] }]", "h[0].at()"),
 "plist": ("let mut h = List<P>()\n h.push(P{ v: &l[0] })", "h[0].v"),
 "plistat": ("let mut h = List<P>()\n h.push(P{ v: &l[0] })", "h[0].at()"),
 "ref2": ("let q = [&l[0]]\n let h = &q", "h[0]"),
 "reft": ("let q = (&l[0], 1)\n let h = &q", "h.0"),
 "refp": ("let q = P{ v: &l[0] }\n let h = &q", "h.v"),
 "slarr": ("let q = [&l[0], &l[1]]\n let h = q[..]", "h[1]"),
 "list": ("let mut h = List<&i32>()\n h.push(&l[0])", "h[0]"),
 "listsl": ("let mut q = List<&i32>()\n q.push(&l[0])\n let h = q[..]", "h[0]"),
 "map": ("let mut h = HashMap<i32, &i32>()\n h.insert(1, &l[0])", "(h.get(&1) or return)"),
 "opt": ("let h: (&i32)? = &l[0]", "(h or return)"),
 "ptup": ("let mut h = List<(i32, &i32)>()\n h.push((1, &l[0]))", "h[0].1"),
 "arrl": ("let mut q = List<&i32>()\n q.push(&l[0])\n let h = [q]", "h[0][0]"),
 "strb": ("let h = l[..]", "&h[1..][0]"),
 "fld": ("let h = &l", "&h[0]"),
 "slof": ("let h = [l[..]]", "&h[0][0]"),
 "sltup": ("let h = (l[..], 1)", "&h.0[0]"),
 "if": ("let k = l.len()", "if k > 1 { &l[0] } else { &l[1] }"),
 "blk": ("let k = l.len()", "{ let z = &l[0]\n z }"),
 "id": ("let h = &l[0]", "id(h)"),
 "same": ("let h = &l[0]", "same(h)"),
 "clo": ("let v = l[..]\n let h = fn() -> &i32 { return &v[0] }", "h()"),
 "nest": ("let mut h = List<List<&i32>>()\n h.push(List<&i32>())\n h[0].push(&l[0])", "h[0][0]"),
 "first": ("let k = 1", "(l.first() or return)"),
}

# What is done with it, before and after the memory ends.
SINKS = {
 "let": "let x = SRC\n KILL\n println!(\"{}\", x)",
 "mut": "let x: &i32 = if l.len() > 1 { SRC } else { &ZERO }\n KILL\n println!(\"{}\", x)",
 "push": "let mut o = List<&i32>()\n o.push(SRC)\n KILL\n println!(\"{}\", o[0])",
 "ins": "let mut o = HashMap<i32, &i32>()\n o.insert(1, SRC)\n KILL\n println!(\"{}\", o.get(&1) or return)",
 "tup": "let o = (SRC, 1)\n KILL\n println!(\"{}\", o.0)",
 "arr": "let o = [SRC]\n KILL\n println!(\"{}\", o[0])",
 "vs": "let o = P{ v: SRC }\n KILL\n println!(\"{}\", o.v)",
 "opt": "let o: (&i32)? = SRC\n KILL\n println!(\"{}\", o or return)",
 "same": "let o = same(SRC)\n KILL\n println!(\"{}\", o)",
 "id": "let o = id(SRC)\n KILL\n println!(\"{}\", o)",
 "call": "both(SRC, &mut l)",
 "cap": "let x = SRC\n let f = fn() { println!(\"{}\", x) }\n KILL\n f()",
 "pv": "let o = P{ v: SRC }\n let y = o.at()\n KILL\n println!(\"{}\", y)",
}


OPT = {"op", "os", "ovs"}
M0 = "on start() {\n let mut l = nums(3)\n "


def show(path, v):
    return f"println!(\"{{}}\", {path.format(h=v)})"


# There is no reference to a reference (spec §5.2), and a `&i32` cannot be pointed at another number, so `ref` is
# left out of what writes to its holder through a `&mut`.


def holder():
    for hn, (ty, build, path) in HOLDERS.items():
        V = "\n let v = l[..]" if hn == "clv" else ""
        for rn, (route, var) in ROUTE.items():
            if hn == 'ref' and rn in ('bymut', 'ingen'): continue
            for kn, kill in KILL.items():
                if rn == "ingen":
                    if kn not in ("push", "loop"): continue
                    gen = f"fn gen(h: &{ty}, l: &mut List<i32>) kills l {{\n let _ = l\n use1(h)\n let _ = add(l)\n use1(h) }}\nfn use1(h: &{ty}) {{ println!(\"{{}}\", {path.format(h='h')}) }}\n"
                    body = gen + f"on start() {{\n let mut l = nums(3)\n let k = l.len(){V}\n let mut h: {ty} = {build}\n " + ("gen(&h, &mut l)" if kn == "push" else "for _ in 0..2 { use1(&h)\n let _ = add(&mut l) }") + "\n}\n"
                else:
                    use = f"println!(\"{{}}\", {path.format(h=var)})"
                    if kn == "loop":
                        inner = f"{route}\n for _ in 0..2 {{ {use}\n l.reserve(1000) }}"
                    else:
                        inner = f"{route}\n {kill}\n {use}"
                    body = f"on start() {{\n let mut l = nums(3)\n let k = l.len(){V}\n let mut h: {ty} = {build}\n {inner}\n}}\n"
                yield f"{hn}_{rn}_{kn}", body


def across():
    SKIP = {"cl", "clv"}
    for hn, (ty, build, path) in HOLDERS.items():
        if hn in SKIP: continue
        c = {}
        p = lambda v: show(path, v)
        c["param"] = f"fn go(h: {ty}, l: &mut List<i32>) kills l {{ let _ = add(l)\n {p('h')} }}\n{M0}let h: {ty} = {build}\n go(h, &mut l)\n}}"
        c["ret"] = f"fn mk(l: &List<i32>) -> {ty} in l@items {{ let h: {ty} = {build}\n return h }}\n{M0}let h = mk(&l)\n let _ = add(&mut l)\n {p('h')}\n}}"
        c["outl"] = f"fn mk(h: &mut {ty}) kills h {{ let l = nums(3)\n h = {build} }}\n{M0}let m = nums(4)\n let mut h: {ty} = {build}\n mk(&mut h)\n {p('h')}\n}}"
        c["outn"] = f"fn mk(h: &mut {ty}, l: &List<i32>) kills h {{ h = {build} }}\n{M0}let mut h: {ty} = {build}\n {{ let k = nums(5)\n mk(&mut h, &k) }}\n {p('h')}\n}}"
        c["outs"] = f"fn mk(h: &mut {ty}, l: &List<i32>) kills h sends l to h {{ h = {build} }}\n{M0}let mut h: {ty} = {build}\n {{ let k = nums(5)\n mk(&mut h, &k) }}\n {p('h')}\n}}"
        c["id"] = f"{M0}let h: {ty} = {build}\n let g = id(h)\n let _ = add(&mut l)\n {p('g')}\n}}"
        c["w"] = f"{M0}let h: {ty} = {build}\n let g = W<{ty}>{{ v: h }}\n let _ = add(&mut l)\n {p('g.v')}\n}}"
        c["wout"] = f"{M0}let h: {ty} = {build}\n let g = W<{ty}>{{ v: h }}\n let k = g.v\n let _ = add(&mut l)\n {p('k')}\n}}"
        c["for"] = f"{M0}for x in [{build}, {build}] {{ {p('x')}\n let _ = add(&mut l) }}\n}}"
        c["forr"] = f"{M0}let a: [2]{ty} = [{build}, {build}]\n for &x in a {{ {p('x')}\n let _ = add(&mut l) }}\n}}"
        c["forl"] = f"{M0}let mut a = List<{ty}>()\n a.push({build})\n a.push({build})\n for &x in a {{ {p('x')}\n let _ = add(&mut l) }}\n}}"
        c["pop"] = f"{M0}let mut a = List<{ty}>()\n a.push({build})\n let x = a.pop() or return\n let _ = add(&mut l)\n {p('x')}\n}}"
        c["hm"] = f"{M0}let mut a = HashMap<i32, {ty}>()\n a.insert(1, {build})\n let x = a.get(&1) or return\n let _ = add(&mut l)\n {p('x')}\n}}"
        c["hmv"] = f"{M0}let mut a = HashMap<i32, {ty}>()\n a.insert(1, {build})\n a.insert(2, {build})\n for &x in a.values() {{ {p('x')}\n let _ = add(&mut l) }}\n}}"
        c["cap"] = f"{M0}let h: {ty} = {build}\n let f = fn() {{ {p('h')} }}\n let _ = add(&mut l)\n f()\n}}"
        c["blk"] = f"{M0}let h: {ty} = {{ let l = nums(3)\n {build} }}\n {p('h')}\n}}"
        c["arm"] = f"{M0}let k = l.len() == 3\n let mut h: {ty} = {build}\n if k {{ let l = nums(4)\n h = {build} }}\n {p('h')}\n}}"
        if hn not in OPT:
            c["opt"] = f"{M0}let o: ({ty})? = {build}\n let _ = add(&mut l)\n if let x = o {{ {p('x')} }}\n}}"
            c["optp"] = f"fn go(o: ({ty})?, l: &mut List<i32>) kills l {{ let _ = add(l)\n if let x = o {{ {p('x')} }} }}\n{M0}let h: {ty} = {build}\n go(h, &mut l)\n}}"
        if hn in OPT or ty.startswith(('List', 'HashMap', 'Deque')): del c['for']
        if hn == 'ref':
            for k in ('outl', 'outn', 'outs', 'arm'): del c[k]
        for k, body in c.items(): yield f"{hn}_{k}", body


def stored():
    PLACE = {"slice", "tupsl", "arrs", "s", "ls", "hs", "dq", "os"}
    for hn, (ty, build, path) in HOLDERS.items():
        if hn in ("cl", "clv"): continue
        c = {}
        piece = lambda v: ("&" if hn in PLACE else "") + path.format(h=v)
        p = lambda v: show(path, v)
        use = f"{M0}let mut o = List<&i32>()\n {{ let l = nums(5)\n let h: {ty} = {build}\n CALL }}\n println!(\"{{}}\", o[0])\n}}"
        c["sto"] = f"fn go(h: {ty}, o: &mut List<&i32>) kills o {{ o.push({piece('h')}) }}\n" + use.replace("CALL", "go(h, &mut o)")
        c["stor"] = f"fn go(h: &{ty}, o: &mut List<&i32>) kills o {{ o.push({piece('h')}) }}\n" + use.replace("CALL", "go(&h, &mut o)")
        c["stos"] = f"fn go(h: {ty}, o: &mut List<&i32>) kills o sends h to o {{ o.push({piece('h')}) }}\n" + use.replace("CALL", "go(h, &mut o)")
        c["retz"] = f"fn go(h: {ty}, z: &i32) -> &i32 in z {{ return {'(' + piece('h') + ')'} }}\n{M0}let z = 1\n let mut r = &z\n let q = {{ let l = nums(5)\n let h: {ty} = {build}\n go(h, &z) }}\n println!(\"{{}}\", q)\n}}"
        c["push"] = f"{M0}let mut o = List<&i32>()\n {{ let l = nums(5)\n let h: {ty} = {build}\n o.push({piece('h')}) }}\n println!(\"{{}}\", o[0])\n}}"
        c["put"] = f"{M0}let mut o = List<{ty}>()\n {{ let l = nums(5)\n put(&mut o, {build}) }}\n {p('o[0]')}\n}}"
        c["first"] = f"{M0}let m = nums(4)\n let a: {ty} = {build}\n let b: {ty} = {build.replace('l[', 'm[')}\n let g = first(a, b)\n let _ = add(&mut l)\n {p('g')}\n}}"
        c["wrap"] = f"{M0}let a: {ty} = {build}\n let g = wrap(a)\n let _ = add(&mut l)\n {p('g.v')}\n}}"
        X = f"view struct X {{ pub h: {ty}\n pub fn go(&self, l: &mut List<i32>) kills l {{ let _ = add(l)\n {p('h')} }}\n pub fn get(&self) -> &{ty} in self {{ return &h }}\n pub fn show(&self) {{ {p('h')} }}\n}}\n"
        c["xgo"] = f"{X}{M0}let x = X{{ h: {build} }}\n x.go(&mut l)\n}}"
        c["xget"] = f"{X}{M0}let x = X{{ h: {build} }}\n let g = x.get()\n let _ = add(&mut l)\n {p('g')}\n}}"
        c["xshow"] = f"{X}{M0}let x = X{{ h: {build} }}\n let _ = add(&mut l)\n x.show()\n}}"
        c["xfld"] = f"{X}{M0}let x = X{{ h: {build} }}\n let y = x\n let _ = add(&mut l)\n {p('y.h')}\n}}"
        c["xset"] = f"view struct X {{ pub h: {ty}\n pub fn set(&mut self, h: {ty}) kills self {{ self.h = h }} }}\n{M0}let mut x = X{{ h: {build} }}\n {{ let l = nums(5)\n x.set({build}) }}\n {p('x.h')}\n}}"
        c["xmut"] = f"view struct X {{ pub h: {ty} }}\n{M0}let mut x = X{{ h: {build} }}\n {{ let l = nums(5)\n x.h = {build} }}\n {p('x.h')}\n}}"
        c["defer"] = f"{M0}let h: {ty} = {build}\n defer {{ {p('h')} }}\n let _ = add(&mut l)\n}}"
        c["clo"] = f"{M0}let mut k: view fn() = fn() {{ }}\n {{ let l = nums(5)\n let h: {ty} = {build}\n k = fn() {{ {p('h')} }} }}\n k()\n}}"
        c["clop"] = f"fn run(f: view fn(), l: &mut List<i32>) kills l {{ let _ = add(l)\n f() }}\n{M0}let h: {ty} = {build}\n run(fn() {{ {p('h')} }}, &mut l)\n}}"
        c["cloa"] = f"fn run(f: view fn({ty}), h: {ty}) {{ f(h) }}\n{M0}let h: {ty} = {build}\n run(fn(x: {ty}) {{ let _ = add(&mut l)\n {p('x')} }}, h)\n}}"
        c["tup"] = f"{M0}let t = ({build}, 7)\n let _ = add(&mut l)\n {p('t.0')}\n}}"
        c["tupd"] = f"{M0}let t = ({build}, 7)\n let (a, b) = t\n let _ = add(&mut l)\n {p('a')}\n}}"
        c["ifx"] = f"{M0}let k = l.len()\n let h: {ty} = if k > 1 {{ {build} }} else {{ {build} }}\n let _ = add(&mut l)\n {p('h')}\n}}"
        c["sw"] = f"{M0}let k = l.len()\n let h: {ty} = switch k {{ case 3 {{ {build} }}\n default {{ {build} }} }}\n let _ = add(&mut l)\n {p('h')}\n}}"
        # What is wrong with these has nothing to do with the memory: `or return` is no way out of a `defer` or of a function that
        # gives a `&i32`, and a tuple of an optional takes its type from what is written.
        if hn == 'ref':
            for k in ('stor', 'xgo', 'xget', 'xshow', 'xfld', 'xset', 'xmut'): del c[k]
        if 'or return' in path:
            for k in ('retz', 'defer') + (('tup', 'tupd') if hn in OPT else ()): del c[k]
        for k, body in c.items(): yield f"{hn}_{k}", body


def reach():
    for s, (setup, e) in SOURCES.items():
        for d, sink in SINKS.items():
            body = sink.replace("SRC", e).replace("KILL", "let _ = add(&mut l)")
            yield f"at_{s}_{d}", f"on start() {{\n let mut l = nums(5)\n {setup}\n {body}\n}}\n"


FAMILIES = {
    "holder": (PRELUDE, holder),
    "across": (PRELUDE + ACROSS, across),
    "stored": (PRELUDE + STORED, stored),
    "reach": (REACH, reach),
}


def programs(only):
    """Every program, as its name and its text, those of `only` alone if it says some."""
    for family, (prelude, make) in FAMILIES.items():
        for name, body in make():
            if not only or family in only or name in only:
                yield name, prelude + body


def environment(work):
    """AddressSanitizer with every value on the heap: a region would hide what is freed."""
    env = dict(os.environ)
    for k in ("DZ_CC", "DZ_CXX"):
        env.pop(k, None)
    env.update(
        ASAN_OPTIONS="detect_leaks=0:detect_stack_use_after_return=1",
        DZ_REGIONS="0",
        DZ_CACHE_DIR=str(work / "cache"),
        DZ_CFLAGS="-g -fsanitize=address,undefined -fno-sanitize-recover=undefined",
    )
    clang = shutil.which("clang")
    if os.name == "nt" and clang:
        r = subprocess.run([clang, "--print-resource-dir"], capture_output=True, text=True)
        env["PATH"] = str(Path(r.stdout.strip()) / "lib/windows") + os.pathsep + env["PATH"]
    return env


def verdict(dz, at, name, text, env, build):
    """What is wrong with how a program was taken, or None."""
    (at / "src").mkdir(parents=True, exist_ok=True)
    (at / "dazzle.toml").write_bytes(MANIFEST.encode())
    (at / "src/main.dz").write_bytes(text.encode())
    run = dict(capture_output=True, text=True, encoding="utf-8", errors="replace", env=env)
    r = subprocess.run([dz, "check", at], timeout=120, **run)
    codes = re.findall(r"^error\[(DZ\d+)\]", r.stderr, re.M)
    if r.returncode:
        if name in VALID:
            return "valid, and refused\n" + r.stderr
        if not codes or set(codes) - RULES:
            return "refused for another reason than the ties\n" + r.stderr
        return None
    if not build:
        return None if name in VALID else "accepted"
    r = subprocess.run([dz, "run", at, "--cc", "clang"], timeout=300, **run)
    found = re.findall(r"AddressSanitizer: \S+|runtime error: .*", r.stderr)
    if found:
        return "accepted, and " + found[0] + "\n" + r.stderr
    if name in VALID:
        return None if r.returncode == 0 else "valid, and it fails\n" + r.stderr
    return f"accepted; it ran and printed {r.stdout!r}, and the sanitizer saw nothing"


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--count", type=int, default=100, help="how many, at random; 0 for all")
    p.add_argument("--only", default="", help="which of " + ",".join(FAMILIES) + ", or names of programs")
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--work", type=os.path.abspath, default=str(ROOT / "target/fuzz_views"))
    p.add_argument("--print", action="store_true")
    a = p.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    chosen = list(programs(set(a.only.split(",")) - {""}))
    if not chosen:
        sys.exit(f"no program is named {a.only}")
    if a.count and a.count < len(chosen):
        chosen = random.Random(a.seed).sample(chosen, a.count)
    if a.print:
        for name, text in chosen:
            print(f"// {name}\n{text}")
        return
    work = Path(a.work).resolve()
    at = [os.environ.get("DZ"), ROOT / f"target/release/dz{EXE}", ROOT / f"target/debug/dz{EXE}"]
    dz = next((Path(x).resolve() for x in at if x and Path(x).exists()), None)
    if dz is None:
        sys.exit("no `dz`: build one with `cargo build --release -p dz`, or name it in DZ")
    env = environment(work)
    build = shutil.which("clang") is not None
    if not build:
        print("no clang: what is accepted is not run")

    def one(program):
        name, text = program
        at = work / "programs" / name
        try:
            wrong = verdict(dz, at, name, text, env, build)
        except subprocess.TimeoutExpired as e:
            wrong = f"stopped after {e.timeout} s: {' '.join(map(str, e.cmd))}"
        shutil.rmtree(at, ignore_errors=True)
        return name, text, wrong

    failed = 0
    with ThreadPoolExecutor(a.jobs) as ex:
        for name, text, wrong in ex.map(one, chosen):
            if wrong is None:
                continue
            failed += 1
            to = work / "findings" / name
            shutil.rmtree(to, ignore_errors=True)
            (to / "src").mkdir(parents=True)
            (to / "dazzle.toml").write_bytes(MANIFEST.encode())
            (to / "src/main.dz").write_bytes(text.encode())
            (to / "found.txt").write_text(wrong, encoding="utf-8")
            print(f"{name}: {wrong.splitlines()[0]}, {to}", flush=True)
    print(f"{len(chosen)} programs, {failed} wrong")
    sys.exit(failed > 0)


if __name__ == "__main__":
    main()
