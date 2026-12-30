#!/usr/bin/env python3
"""What a method of `std` gives a view of, read after that ended (T-1421).

The methods are read from the sources, `crates/dz_project/src/std`: each one of a container or a text whose
result holds a view, as an iterator, an element, a slice or a part of a text does. Each is crossed with

- what the container holds: `i32`, `String`, a struct with a `String`, `&i32`, `&str`, a view struct, a list of
  each of those, and an optional and a tuple of those that are views;
- what is kept of the result: all of it, what is taken out of it (an iterator's item, an optional's value, a
  slice's element), or the view that the element is, copied out of the container;
- what ends: the container (cleared, grown, given away, replaced, out of scope), or the memory that its elements view.

`bad`: ended, then read, to be refused. `good`: read, then ended. `fine`: ended, then read, where what is kept is
not of what ended, as the view that an element is after its container is gone.

    python tools/fuzz_std_views.py DZ [--sample N] [--seed 1] [--jobs 6] [--only List] [--work DIR] [--no-run] [--list]

Each is asked of `dz check` and of the check over simple instructions (T-1394) alone, both by `dz check --steps`,
and what each accepts of the bad is counted by itself, so a hole in the second shows where the first covers it.
`dz check` is what either check refuses since T-1434, and what the second does since T-1452, but for a few codes; with
`DZ_FIRST_CHECK=1`, what either does. In a `dz` from before both, the older check alone.

A bad program that either accepts is then run under AddressSanitizer, with every value on the heap. One that
`dz check` refuses ends the same thing through an address there, which no check follows, for no program is made
of one that is refused. One that reads no freed memory there was not a test, and is told apart. Exits 1 if either
accepts one that does.

A method that this does not know how to call is named, and so is a program that is refused for another reason:
neither is a pass. `target/fuzz_std_views/<container>_<holds>_<method>/main.dz` has the functions of a line."""
import argparse
import collections
import json
import os
import random
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))

from fuzz_mix import CONFIGS, EXE, environment, run, write  # noqa: E402

STD = ROOT / "crates/dz_project/src/std"
# What a check of references says. `home` is where memory lives, the placement's.
MINE = {"DZ0413", "DZ0414", "DZ0415", "DZ0420", "DZ0421", "DZ0436", "DZ0438"}

HEAD = """struct Named {
    pub name: String
    pub n: i32
}

view struct Look {
    pub t: &str
}

fn gone<view T>(_x: T) {}

// Where something is, as a number: what is done through it is seen by no check.
fn address<view T>(x: &mut T) -> usize {
    let p: ^mut T = x
    return unsafe { p as usize }
}

fn pointer<view T>(at: usize) -> ^mut T {
    return unsafe { at as ^mut T }
}

"""

# ---- types, as the sources write them -------------------------------------------------------------


def parts(text, by=","):
    """`text` cut at each `by` that is in no bracket."""
    out, depth, last = [], 0, 0
    for i, c in enumerate(text):
        if c in "(<[{":
            depth += 1
        elif c in ")]}" or c == ">" and text[i - 1] != "-":
            depth -= 1
        elif c == by and depth == 0:
            out.append(text[last:i].strip())
            last = i + 1
    return [p for p in out + [text[last:].strip()] if p]


def parse(t):
    """A type as a tuple: `("ref", mut, inner)`, `("slice", inner)`, `("opt", inner)`, `("tuple", ...)`,
    `("fn", params, result)` or `("name", name, args)`."""
    t = t.strip()
    if t.startswith("view fn(") or t.startswith("fn("):
        inside, result = re.match(r"(?:view )?fn\((.*)\)\s*->\s*(.*)$", t).groups()
        return ("fn", [parse(p) for p in parts(inside)], parse(result))
    if t.endswith("?"):
        return ("opt", parse(t[:-1]))
    if t.startswith("&"):
        t = t[1:]
        is_mut = t.startswith("mut ")
        t = t[4:] if is_mut else t
        if t.startswith("[]"):
            return ("ref", is_mut, ("slice", parse(t[2:])))
        return ("ref", is_mut, parse(t))
    if t.startswith("("):
        inside = parts(t[1:-1])
        return parse(inside[0]) if len(inside) == 1 else ("tuple", [parse(p) for p in inside])
    m = re.match(r"^([\w:]+)(?:<(.*)>)?$", t)
    return ("name", m[1], [parse(a) for a in parts(m[2] or "")]) if m else ("name", t, [])


def spelled(t):
    """A type as a program writes it."""
    kind = t[0]
    if kind == "elem":
        return t[1].type
    if kind == "ref":
        return ("&mut " if t[1] else "&") + spelled(t[2])
    if kind == "slice":
        return "[]" + spelled(t[1])
    if kind == "opt":
        under = spelled(t[1])
        return f"({under})?" if under.startswith("&") else under + "?"
    if kind == "tuple":
        return "(" + ", ".join(map(spelled, t[1])) + ")"
    return t[1] + (f"<{', '.join(map(spelled, t[2]))}>" if t[2] else "")


def put(t, names):
    """`t` with each name of `names` as the type it stands for."""
    kind = t[0]
    if kind == "name":
        if t[1] in names:
            return names[t[1]]
        owner, _, of = t[1].partition("::")
        if of and owner in names:
            return ("item", names[owner])
        return ("name", t[1], [put(a, names) for a in t[2]])
    if kind == "ref":
        return ("ref", t[1], put(t[2], names))
    if kind in ("slice", "opt", "item"):
        return (kind, put(t[1], names))
    if kind == "tuple":
        return ("tuple", [put(p, names) for p in t[1]])
    if kind == "fn":
        return ("fn", [put(p, names) for p in t[1]], put(t[2], names))
    return t


# ---- the methods, from the sources ----------------------------------------------------------------


class Method:
    def __init__(self, name, params, ret, is_public, of, trait):
        self.name, self.ret, self.is_public, self.of, self.trait = name, ret, is_public, of, trait
        self.params = params


class Sources:
    """The methods of every type and trait there is, and what each iterator hands out."""

    def __init__(self):
        self.of, self.traits, self.impls, self.items = collections.defaultdict(list), {}, [], {}
        self.views = set()
        for path in sorted(STD.rglob("*.dz")):
            self.read(re.sub(r"//.*", "", path.read_text(encoding="utf-8")))

    def read(self, text):
        lines, block, i = text.split("\n"), None, 0
        while i < len(lines):
            line = lines[i]
            i += 1
            if re.match(r"^(\}|(pub )?(unsafe )?fn )", line):
                block = None
            head = re.match(r"^\s*(?:pub )?(?:(view )?struct|(trait)|(impl))\b(.*?)\{\s*$", line)
            if head and not re.match(r"^\s{8}", line):
                is_view, is_trait, is_impl, rest = head.groups()
                rest = rest.strip()
                if is_impl:
                    if rest.startswith("<"):
                        rest = rest[self.closed(rest) + 1 :].strip()
                    trait, _, who = rest.rpartition(" for ")
                    block = ("impl", trait, parse(who), {})
                    self.impls.append(block)
                else:
                    name, generics = re.match(r"(\w+)(<.*>)?", rest).groups()
                    names = [re.sub(r":.*", "", g).replace("view ", "").strip() for g in parts((generics or "<>")[1:-1])]
                    who = ("name", name, [("name", n, []) for n in names])
                    if is_view:
                        self.views.add(name)
                    block = ("trait" if is_trait else "struct", name, who, {})
                    if is_trait:
                        self.traits[name] = block
                continue
            alias = re.match(r"^\s*type (\w+)\s*=\s*(.+?)\s*$", line)
            if alias and block:
                block[3][alias[1]] = parse(alias[2])
                if alias[1] == "Item" and block[1] == "Iterate" and block[2][0] == "name":
                    self.items[block[2][1]] = (block[2], parse(alias[2]))
            f = re.match(r"^\s*(pub )?(unsafe )?fn (\w+)", line)
            if not f or f[2] or not block:
                continue
            while line.count("(") > line.count(")") and i < len(lines):
                line += " " + lines[i].strip()
                i += 1
            at = line.index("(", line.index("fn "))
            end = at + self.closed(line[at:])
            ret = re.match(r"\s*->\s*(.*?)\s*(?:\b(?:in|kills|sends)\b.*)?\{?\s*$", line[end + 1 :])
            if not ret:
                continue
            params = [p for p in parts(line[at + 1 : end])]
            self.of[(block[0], block[1], str(block[2]))].append(
                Method(f[3], params, parse(ret[1]), bool(f[1]) or block[0] != "struct", block[2], block[1] if block[0] != "struct" else None)
            )

    @staticmethod
    def closed(text):
        """Where the bracket that `text` begins with ends."""
        depth = 0
        for i, c in enumerate(text):
            depth += c in "(<[{"
            depth -= c in ")]}" or c == ">" and text[i - 1] != "-"
            if depth == 0:
                return i
        raise ValueError(text)

    def methods(self, who):
        """Each method of the type `who`, with what the names in it stand for."""
        out = []
        for (kind, name, _), found in self.of.items():
            if kind == "struct" and found:
                names = matched(found[0].of, who)
                out += [(m, names) for m in found if names is not None and m.is_public]
        for block in self.impls:
            _, trait, of, types = block
            names = matched(of, who)
            if names is None or not trait:
                continue
            names = {**names, **{k: put(t, names) for k, t in types.items()}}
            own = self.of.get(("impl", trait, str(of)), [])
            out += [(m, names) for m in own]
            name = trait.partition("<")[0]
            if name in self.traits:
                had = {m.name for m in own}
                given = self.of.get(("trait", name, str(self.traits[name][2])), [])
                out += [(m, names) for m in given if m.name not in had]
        seen, only = set(), []
        for m, names in out:
            if m.name not in seen:
                seen.add(m.name)
                only.append((m, names))
        return only

    def item(self, t):
        """What the iterator `t` hands out."""
        who, item = self.items[t[1]]
        return self.settled(put(item, matched(who, t)))

    def settled(self, t):
        if t[0] == "item":
            return self.item(self.settled(t[1]))
        if t[0] in ("slice", "opt"):
            return (t[0], self.settled(t[1]))
        if t[0] == "ref":
            return ("ref", t[1], self.settled(t[2]))
        if t[0] == "tuple":
            return ("tuple", [self.settled(p) for p in t[1]])
        return t


def matched(pattern, t):
    """What the type parameters of `pattern` are where it is the type `t`, or None."""
    if pattern[0] == "name" and not pattern[2] and re.fullmatch(r"[A-Z]", pattern[1]):
        return {pattern[1]: t}
    if t[0] == "elem" and pattern[0] == "name":
        return {} if t[1].type == pattern[1] else None
    if pattern[0] != t[0]:
        return None
    if pattern[0] == "name":
        if pattern[1] != t[1] or len(pattern[2]) != len(t[2]):
            return None
        under = zip(pattern[2], t[2])
    elif pattern[0] == "ref":
        if pattern[1] != t[1]:
            return None
        under = [(pattern[2], t[2])]
    elif pattern[0] == "slice":
        under = [(pattern[1], t[1])]
    else:
        return None
    names = {}
    for p, x in under:
        more = matched(p, x)
        if more is None:
            return None
        names.update(more)
    return names


# ---- what a container holds -----------------------------------------------------------------------


class Elem:
    """What is held: its type, how one is made, how it is read, and the memory that it views, if any.

    `make(i, s)` gives the statements before the `i`th value and the value; `s` ends the names of the
    memory, where a program has two of each. `view`, for one that is no view itself but has one in it, is
    how that is got at, and `under` what that is."""

    def __init__(self, name, type, make, read, mem=None, view=None, under=None):
        self.name, self.type, self.make, self.read, self.mem = name, type, make, read, mem
        self.view, self.under = view, under
        # A `&` of a view is that view (T-0449), so it needs its container no more.
        self.is_the_view = type.startswith("&")


TEXT = "a text that is long enough to be on the heap"
MEM = {
    "text": ('let mut text{s} = String("%s")' % TEXT, 'String("another")', 'text{s}.push_str("more and more of it")'),
    "nums": ("let mut nums{s} = List<i32>()\nnums{s}.push(41)\nnums{s}.push(42)", "List<i32>()", "nums{s}.push(7)"),
}


def show(e):
    return f'println!("{{}}", {e})'


def elements():
    base = [
        Elem("i32", "i32", lambda i, s: ([], str(41 + i)), show),
        Elem("string", "String", lambda i, s: ([], f'String("element {i}, long enough to be on the heap")'), show),
        Elem("struct", "Named", lambda i, s: ([], f'Named{{ name: String("name {i}, long enough to be on the heap"), n: {i} }}'),
             lambda e: show(e + ".name")),
        Elem("ref", "&i32", lambda i, s: ([], f"&nums{s}[{i % 2}]"), show, "nums"),
        Elem("str", "&str", lambda i, s: ([], f"text{s}.as_str()"), show, "text"),
        Elem("look", "Look", lambda i, s: ([], f"Look{{ t: text{s}.as_str() }}"), lambda e: show(e + ".t"), "text", "{e}.t",
             Elem("str", "&str", None, show, "text")),
    ]
    out = list(base)
    for b in base:
        def listed(i, s, b=b):
            before, value = b.make(i, s)
            return before + [f"let mut l{i}{s} = List<{b.type}>()", f"l{i}{s}.push({value})"], f"l{i}{s}"

        out.append(Elem("list_" + b.name, f"List<{b.type}>", listed, lambda e, b=b: b.read(e + "[0]"), b.mem,
                        b.mem and "{e}[0]", b))
        if b.mem:
            t = f"({b.type})?" if b.type.startswith("&") else b.type + "?"
            out.append(Elem("opt_" + b.name, t, b.make,
                            lambda e, b=b: f"if let w = {e} {{\n    {b.read('w')}\n}}", b.mem, "({e} or unreachable)", b))
            out.append(Elem("tuple_" + b.name, f"({b.type}, i32)", lambda i, s, b=b: (b.make(i, s)[0], f"({b.make(i, s)[1]}, {i})"),
                            lambda e, b=b: b.read(e + ".0"), b.mem, "{e}.0", b))
    return out


def lines(*texts):
    return [x for t in texts for x in t.split("\n") if x]


# ---- the containers -------------------------------------------------------------------------------


class Holder:
    """A container of `elem`: how it is made, and what ends what it holds.

    `owner` is what the ends are of, `xs` what the methods are called on: the same, but for a slice and a
    text, which are views of it."""

    def __init__(self, name, who, elem, new, fill, more, owner="xs", view=None):
        self.name, self.who, self.elem, self.new, self.fill, self.more = name, who, elem, new, fill, more
        self.owner, self.view = owner, view

    def setup(self, s=""):
        out = lines(MEM[self.elem.mem][0].format(s=s)) if self.elem and self.elem.mem else []
        out.append(f"let mut {self.owner}{s} = {self.new}")
        for i in range(2):
            before, value = self.elem.make(i, s) if self.elem else ([], "")
            fill = self.fill.format(o=self.owner + s, v=value, i=i, s=s)
            out += before + lines(fill)
        if self.view:
            out.append(f"let mut xs{s} = {self.view.format(o=self.owner + s)}")
        return out

    def ends(self):
        """What ends the container, by name: each a statement of the program, and one that does as much through
        the pointer `p`."""
        o, reset = self.owner, f"p^ = {self.new}"
        out = {"gone": ([f"gone({o})"], [reset]), "replaced": ([f"{o} = {self.new}"], [reset])}
        if self.name != "Path":
            out["cleared"] = ([f"{o}.clear()", f"{o}.reserve(4096)"], ["p^.clear()", "p^.reserve(4096)"])
        if self.more:
            before, value = self.elem.make(9, "") if self.elem else ([], "")
            body = lambda at: ["for g in 0..400 {", *("    " + x for x in before),
                               "    " + self.more.format(o=at, v=value), "}"]
            out["grown"] = (body(o), body("p^"))
        elif self.name != "Path":
            out["grown"] = ([f"{o}.reserve(4096)"], ["p^.reserve(4096)"])
        return out


def memory_ends(elem):
    if not elem or not elem.mem:
        return {}
    _, empty, push = MEM[elem.mem]
    name = elem.mem
    loop = lambda at: ["for _ in 0..400 {", "    " + push.format(s="").replace(name, at, 1), "}"]
    return {
        "mem_gone": ([f"gone({name})"], [f"p^ = {empty}"]),
        "mem_replaced": ([f"{name} = {empty}"], [f"p^ = {empty}"]),
        "mem_grown": (loop(name), loop("p^")),
    }


def named(name, *args):
    return ("name", name, list(args))


def holders():
    number = Elem("i32", "i32", None, show)
    every = elements()
    I32 = ("elem", number)
    for e in every:
        t, T = ("elem", e), e.type
        yield Holder("List", named("List", t), e, f"List<{T}>()", "{o}.push({v})", "{o}.push({v})")
        yield Holder("Deque", named("Deque", t), e, f"Deque<{T}>()", "{o}.push_back({v})", "{o}.push_back({v})")
        yield Holder("HashMap", named("HashMap", I32, t), e, f"HashMap<i32, {T}>()", "{o}.insert({i}, {v})",
                     "{o}.insert(g as i32, {v})")
        yield Holder("SlotMap", named("SlotMap", t), e, f"SlotMap<{T}>()", "let k{i}{s} = {o}.insert({v})", "{o}.insert({v})")
        yield Holder("slice", ("ref", False, ("slice", t)), e, f"List<{T}>()", "{o}.push({v})", "{o}.push({v})", "base", "{o}[..]")
        yield Holder("slice_mut", ("ref", True, ("slice", t)), e, f"List<{T}>()", "{o}.push({v})", "{o}.push({v})", "base",
                     "&mut {o}[..]")
        if e.name in ("i32", "string"):
            yield Holder("BinaryHeap", named("BinaryHeap", t), e, f"BinaryHeap<{T}>()", "{o}.push({v})", "{o}.push({v})")
        if e.name in ("i32", "string", "str"):
            yield Holder("HashSet", named("HashSet", t), e, f"HashSet<{T}>()", "{o}.insert({v})", None)
            yield Holder("HashMap_keys", named("HashMap", t, I32), e, f"HashMap<{T}, i32>()", "{o}.insert({v}, {i})", None)
    text = '{o}.push_str("alpha, beta\\n gamma omega, and long enough")'
    yield Holder("String", named("String"), None, "String()", text, '{o}.push_str("more")')
    yield Holder("str", ("ref", False, named("str")), None, "String()", text, '{o}.push_str("more")', "base", "{o}.as_str()")
    yield Holder("Path", named("Path"), None, 'Path("a/folder/with/a/name/long/enough/for/the/heap.txt")', "", None)


# ---- a call, and what is read of its result -------------------------------------------------------

# The arguments, by the name of the parameter where its type does not say.
TEXTS = {"separator": '","', "prefix": '"alpha"', "suffix": '"enough"', "key": '"element 0, long enough to be on the heap"'}
# `Key<T>`'s, `f64`'s and their like hold no view.
PLAIN = {"usize", "bool", "char", "u8", "i32", "u32", "u64", "i64", "f64", "f32", "Key", "Ordering", "Duration"}
# Not called by name in a program, or a pointer for C, which is read in `unsafe`.
NOT_ASKED = {"convert": "an `as` or an argument", "as_cstr": "a pointer for C", "start": "private", "guard": "the compiler's own",
             "text": "what the other methods of a text call"}


def given(method, names, holder):
    """The arguments of a call, and the statements before it, or None and why."""
    args, before, counted = [], [], 0
    for p in method.params:
        name, _, t = p.partition(":")
        if not t or "=" in t:
            continue
        name, t = name.strip(), put(parse(t), names)
        if t == named("usize"):
            args.append(str(counted))
            counted += 1
        elif t == ("opt", named("usize")):
            args.append("1")
        elif t == ("ref", False, named("str")) and name in TEXTS:
            args.append(TEXTS[name])
        elif t[0] == "name" and t[1] == "Key":
            args.append("k0{s}")
        elif t[0] == "fn":
            args.append("fn(_x) { return true }" if t[2] == named("bool") else "fn(_x) { return 1 }")
        elif t[0] in ("elem", "ref") and (t if t[0] == "elem" else t[2])[0] == "elem":
            e = (t if t[0] == "elem" else t[2])[1]
            more, value = ([], "0") if e.make is None else e.make(4 + len(args), "{s}")
            value = value.replace("{", "{{").replace("}", "}}").replace("{{s}}", "{s}")
            own = f"arg{len(args)}{{s}}"
            before += more + [f"let {own} = {value}"]
            args.append("&" + own if t[0] == "ref" else own)
        else:
            return None, f"no argument for `{p}`"
    return (args, before), None


def call(method, args):
    xs = "xs{s}"
    if method.name == "index":
        return f"&{xs}[{args[0]}]"
    if method.name == "index_mut":
        return f"&mut {xs}[{args[0]}]"
    if method.name == "cut":
        return f"{xs}[{args[0]}..{args[1]}]"
    if method.name == "cut_mut":
        return f"&mut {xs}[{args[0]}..{args[1]}]"
    return f"{xs}.{method.name}({', '.join(args)})"


class Unknown(Exception):
    pass


def reads(src, t, e):
    """How a value `e` of type `t` is read, and what of: the `box`, the container, or the `mem` its elements view."""
    kind = t[0]
    if kind == "elem":
        return [t[1].read(e)], {"mem"} if t[1].mem else set()
    if kind == "ref":
        under = t[2]
        if under[0] == "slice":
            how, of = reads(src, under[1], e + "[0]")
            return how, of | {"box"}
        if under == named("str"):
            return [show(e)], {"box"}
        how, of = reads(src, under, e)
        return how, of if under[0] == "elem" and under[1].is_the_view and not t[1] else of | {"box"}
    if kind == "opt":
        how, of = reads(src, t[1], "v")
        return [f"if let v = {e} {{", *("    " + x for x in lines(*how)), "}"], of
    if kind == "tuple":
        both = [reads(src, p, f"{e}.{i}") for i, p in enumerate(t[1])]
        return [x for how, _ in both for x in how], set().union(*(of for _, of in both))
    if kind == "name" and t[1] in src.items:
        item = src.item(t)
        how, of = reads(src, item, "x")
        # Each step of an iterator reads what it walks.
        step = [f"while {e}.valid() {{", f"    let x = {e}.get()", *("    " + x for x in lines(*how)), f"    {e}.advance()", "}"]
        return step, of | {"box"}
    if kind == "name" and t[1] in PLAIN:
        return [] if t[1] == "Key" else [show(e)], set()
    raise Unknown(f"no way to read a `{t[1]}`")


def has_views(t):
    """Whether a value of the type `t` may have a view that its element is, or has: a signature says no more."""
    if t[0] == "elem":
        return bool(t[1].mem)
    under = t[1] if t[0] in ("tuple", "fn") else [t[2]] if t[0] == "ref" else [t[1]] if t[0] != "name" else t[2]
    return any(map(has_views, under))


def kept(src, t):
    """What is kept of a result of type `t`: a name, the statements that get it from `c`, the call, and its type."""
    out = [("all", ["let mut r = {c}"], t, "r")]
    if t[0] == "opt":
        out.append(("taken", ["let mut r = {c} or unreachable"], t[1], "r"))
    elif t[0] == "name" and t[1] in src.items:
        out.append(("item", ["let mut it{s} = {c}", "let mut r = it{s}.get()"], src.item(t), "r"))
    elif t[0] == "ref" and t[2][0] == "slice":
        e = t[2][1]
        # `&` of a view is that view (T-0449).
        of = e if e[0] == "elem" and e[1].is_the_view else ("ref", False, e)
        out.append(("element", ["let mut all{s} = {c}", "let mut r = &all{s}[0]"], of, "r"))
    for name, how, of, _ in list(out):
        # The view that an element has in it, copied out: it is not of the container.
        for i, p in enumerate(of[1] if of[0] == "tuple" else [of]):
            if p[0] == "ref" and p[2][0] == "elem" and p[2][1].view:
                e = p[2][1]
                at = "one{s}" + (f".{i}" if of[0] == "tuple" else "")
                copy = [x.replace("let mut r =", "let mut one{s} =") for x in how] + ["let mut r = " + e.view.replace("{e}", at)]
                out.append((name + "_copied", copy, ("elem", e.under), "r"))
    return out


def cases(src, holder):
    """Each method of a container, its call, and the functions made of it, by name; or why there are none."""
    for method, names in src.methods(holder.who):
        ret = src.settled(put(method.ret, {**names, "U": named("i32"), "Iter": names.get("Iter", named("?"))}))
        try:
            _, of = reads(src, ret, "r")
        except Unknown as why:
            if re.search(r"&|Guard|Iter|Unguarded", str(method.ret)) and method.name not in NOT_ASKED:
                yield method.name, None, str(why)
            continue
        if not of or method.name in NOT_ASKED:
            continue
        args, why = given(method, names, holder)
        if args is None:
            yield method.name, None, why
            continue
        yield method.name, functions(src, holder, call(method, args[0]), args[1], ret), None


def functions(src, holder, asked, before, ret):
    """Every function of one call: `{name: (its body, that body with the end through an address)}`."""
    out = {}
    of_box, of_mem = holder.ends(), memory_ends(holder.elem)

    def got(how, s):
        text = [x.replace("{c}", asked) for x in how]
        # What was written as a format is one only for `{s}`.
        return [x.replace("{{", "{").replace("}}", "}").replace("{s}", s) for x in list(before) + text]

    for keep, how, t, name in kept(src, ret):
        use, of = reads(src, t, name)
        use = lines(*use)
        first = holder.setup() + got(how, "")
        for ends, what, owner in ((of_box, "box", holder.owner), (of_mem, "mem", holder.elem and holder.elem.mem)):
            for end, (plain, raw) in ends.items():
                kind = "bad" if what in of else "fine"
                if kind == "fine" and what == "mem" and has_views(t):
                    continue
                hidden = holder.setup()
                at = f"let p = pointer<{pointed(holder, owner)}>(at)"
                hidden += got(how, "") + [f"let at = address(&mut {owner})", "unsafe {", *("    " + x for x in [at, *raw]), "}"] + use
                out[f"{kind}_{keep}_{end}"] = (first + plain + use, hidden)
                if kind == "bad":
                    out[f"good_{keep}_{end}"] = (first + use + plain, None)
        # Out of scope: what is kept is of a container that is no more.
        if of:
            is_opt = t[0] == "opt"
            inside = holder.setup("2") + got(how, "2") + ["h = r"]
            after = [x.replace("= r {", "= h {", 1) for x in use] if is_opt else ["if let mut r = h {", *("    " + x for x in use), "}"]
            body = [f"let mut h: {spelled(t if is_opt else ('opt', t))} = none", "{", *("    " + x for x in inside), "}"] + after
            end = next(iter(of_box if "box" in of else of_mem))
            out[f"bad_{keep}_scope"] = (body, out[f"bad_{keep}_{end}"][1])
    return out


def pointed(holder, owner):
    """The type of what the raw pointer is to."""
    if owner in MEM:
        return "String" if owner == "text" else "List<i32>"
    return "Path" if holder.name == "Path" else holder.new[: -len("()")]


def function(name, body):
    return f"fn {name}() {{\n" + "".join(f"    {x}\n" for x in body) + "}\n\n"


# ---- asking the checks -----------------------------------------------------------------------------

# The lines of `dz check --steps`, and whose they are.
WHOSE = {"old": "`dz check`", "new": "the new check"}


def ask(dz, env, work, files, jobs):
    """What `dz check --steps` says of each file: the functions that each refuses, with the codes, and
    whether it was checked at all."""
    size = max(1, min(25, len(files) // (jobs * 3) + 1))
    groups = [files[i : i + size] for i in range(0, len(files), size)]

    def one(numbered):
        n, group = numbered
        at = work / f"list_{n}.txt"
        at.write_text("\n".join(str(f) for f in group), encoding="utf-8")
        code, out, err = run([dz, "check", "--steps", f"@{at}"], env)
        if code not in (0, 1):
            print(f"dz ended with {code} on a file of {at}: {err[-300:]}")
        return out

    said = {}
    with ThreadPoolExecutor(jobs) as pool:
        for text in pool.map(one, enumerate(groups)):
            for line in text.splitlines():
                if line.startswith("= "):
                    now = said[line[2:]] = {"old": collections.defaultdict(set), "new": collections.defaultdict(set), "checked": True}
                elif line.startswith(("old ", "new ")):
                    which, code, _, who = line.split(" ", 4)[:4]
                    now[which][who].add(code)
                elif line.startswith("none "):
                    now["checked"] = False
    return said


def not_a_test(dz, env, file):
    """The functions of a file that are refused for what is no mistake of a view, and what of."""
    _, out, _ = run([dz, "check", file, "--format=json"], env)
    text = Path(file).read_text(encoding="utf-8").split("\n")
    found = {}
    for said in json.loads(out)["diagnostics"]:
        if said["severity"] != "error" or said["code"] in MINE:
            continue
        at = said["line"] - 1
        while at >= 0 and not text[at].startswith("fn "):
            at -= 1
        if at >= 0:
            found.setdefault(re.match(r"fn (\w+)", text[at])[1], f"{said['code']} {said['message']}")
    return found


# ---- running them ---------------------------------------------------------------------------------


def sanitized(dz, env, work, todo, jobs):
    """Runs each of `todo`, `{name: body}`, by itself under AddressSanitizer: what it said, or None where it
    read nothing that was freed."""
    config, extra = CONFIGS["heap"]
    names = list(todo)
    batches = [names[i : i + 40] for i in range(0, len(names), 40)]
    out = {}

    def one(numbered):
        n, batch = numbered
        text = HEAD + "".join(function(f"case_{i}", todo[name]) for i, name in enumerate(batch))
        text += "on start() {\n    let args = Process::args()\n    let which = args[1].parse_i64() or -1\n"
        text += "".join(f"    if which == {i} {{ case_{i}() }}\n" for i in range(len(batch))) + "}\n"
        folder = work / f"asan_{n}"
        write(folder, text)
        code, said, err = run([dz, "build", folder, *config], {**env, **extra})
        if code != 0:
            if len(batch) > 1:
                return [r for k, name in enumerate(batch) for r in one((f"{n}_{k}", [name]))]
            return [(batch[0], "does not build: " + " ".join(re.findall(r"error.*", err)[:1]))]
        exe = next(p for p in (folder / "build/c/bin").iterdir() if p.suffix == EXE and p.stem == "mix")
        done = []
        for i, name in enumerate(batch):
            code, said, err = run([exe, str(i)], {**env, **extra}, timeout=60)
            kind = re.search(r"AddressSanitizer: ([\w-]+)", err)
            done.append((name, "AddressSanitizer: " + kind[1] if kind else None if code == 0 else f"ends with {code}: {err[:200]}"))
        return done

    with ThreadPoolExecutor(max(1, jobs // 2)) as pool:
        for done in pool.map(one, enumerate(batches)):
            out.update(done)
    return out


def together(names):
    """The programs, those of one call to a line: the file's name, then each kind and what is kept, with the ends."""
    calls = collections.defaultdict(lambda: collections.defaultdict(list))
    for n in names:
        file, f = n.split(" ")
        keep, end = re.match(r"(.*?)_((?:mem_)?[a-z]+)$", f).groups()
        calls[file][keep].append(end)
    return [f"{file}  " + "; ".join(f"{k}: {' '.join(sorted(e))}" for k, e in sorted(of.items())) for file, of in sorted(calls.items())]


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("dz")
    a.add_argument("--sample", type=int, default=0, help="at most this many methods of a container of something")
    a.add_argument("--seed", type=int, default=1)
    a.add_argument("--jobs", type=int, default=6)
    a.add_argument("--only", default="", help="names of containers, with commas between")
    a.add_argument("--work", type=os.path.abspath, default=str(ROOT / "target/fuzz_std_views"))
    a.add_argument("--no-run", action="store_true")
    a.add_argument("--list", action="store_true", help="name each right program that is refused")
    o = a.parse_args()
    sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)
    start = time.time()
    dz, work = os.path.abspath(o.dz), Path(o.work).resolve()
    work.mkdir(parents=True, exist_ok=True)
    env = environment(work)
    src = Sources()

    only, unasked, every = set(filter(None, o.only.split(","))), {}, []
    for h in holders():
        if only and h.name not in only:
            continue
        for method, made, why in cases(src, h):
            if made is None:
                unasked[f"{h.name}::{method}"] = why
            else:
                every.append((h, method, made))
    asked = {f"{h.name}::{m}" for h, m, _ in every}
    if o.sample and len(every) > o.sample:
        # One of each method first, so that no seed leaves a method out.
        rng = random.Random(o.seed)
        rng.shuffle(every)
        seen, first, rest = set(), [], []
        for c in every:
            (rest if (c[0].name, c[1]) in seen else first).append(c)
            seen.add((c[0].name, c[1]))
        every = (first + rest)[: max(o.sample, len(first))]

    files, of = {}, {}
    for h, method, made in every:
        name = "_".join([h.name, h.elem.name if h.elem else "text", method])
        path = work / name / "main.dz"
        path.parent.mkdir(exist_ok=True)
        files[str(path)] = (name, dict(made))
        of[name] = h.name

    def written(path):
        text = HEAD + "".join(function(n, b) for n, (b, _) in files[path][1].items()) + "on start() {}\n"
        Path(path).write_bytes(text.encode())

    for path in files:
        written(path)
    said, broken = {}, {}
    todo = list(files)
    # A function that is no program takes the rest of its file with it: it is left out, and the file asked again.
    for _ in range(4):
        said.update(ask(dz, env, work, todo, o.jobs))
        todo = [p for p in todo if not said[p]["checked"] or set().union(*said[p]["old"].values()) - MINE - {"home"}]
        if not todo:
            break
        with ThreadPoolExecutor(o.jobs) as pool:
            for path, wrong in zip(todo, pool.map(lambda p: not_a_test(dz, env, p), todo)):
                name, made = files[path]
                for f, why in wrong.items():
                    if made.pop(f, None):
                        broken[f"{name} {f}"] = why
                written(path)
    for path in todo:
        name, made = files[path]
        broken.update({f"{name} {f}": "the file is not checked" for f in made})
        made.clear()

    count = collections.Counter()
    accepted, refused = {"old": [], "new": []}, {"old": [], "new": []}
    bodies = {}
    for path, (name, made) in files.items():
        for f, (plain, hidden) in made.items():
            codes = {c for w in WHOSE for c in said[path][w].get(f, ())}
            if codes - MINE:
                broken[f"{name} {f}"] = " ".join(sorted(codes - MINE))
                continue
            kind = f.split("_")[0]
            count[of[name], kind] += 1
            for which in WHOSE:
                is_refused = f in said[path][which]
                if kind == "bad" and not is_refused:
                    accepted[which].append(f"{name} {f}")
                    # What `dz check` accepts is run as it is written.
                    bodies[f"{name} {f}"] = hidden if f in said[path]["old"] else plain
                elif kind != "bad" and is_refused:
                    count[of[name], kind, which] += 1
                    refused[which].append(f"{name} {f} {' '.join(sorted(said[path][which][f]))}")

    ran = {} if o.no_run else sanitized(dz, env, work, bodies, o.jobs)
    holes = {w: [n for n in accepted[w] if o.no_run or (ran.get(n) or "").startswith("AddressSanitizer")] for w in accepted}
    print(f"{'':14}{'bad':>7}{'holes':>8}{'holes':>7}{'good':>8}{'refused':>9}{'':>6}{'fine':>7}{'refused':>9}")
    print(f"{'container':14}{'':>7}{'dz':>8}{'new':>7}{'':>8}{'dz':>9}{'new':>6}{'':>7}{'dz':>9}{'new':>6}")
    for h in sorted(set(of.values())):
        n = [sum(of[x.split(" ")[0]] == h for x in holes[w]) for w in WHOSE]
        c = lambda *k: count[(h, *k)]
        print(f"{h:14}{c('bad'):7}{n[0]:8}{n[1]:7}{c('good'):8}{c('good', 'old'):9}{c('good', 'new'):6}{c('fine'):7}"
              f"{c('fine', 'old'):9}{c('fine', 'new'):6}")
    for which in WHOSE:
        for line in together(holes[which]):
            print(f"ACCEPTED by {WHOSE[which]}: {line}")
    either = sorted(set(accepted["old"]) | set(accepted["new"]))
    # A panic ends the program before it reads what is gone.
    harmless = [n for n in either if n in ran and (ran[n] is None or "panic: " in ran[n])]
    odd = [n for n in either if n in ran and n not in harmless and not ran[n].startswith("AddressSanitizer")]
    for which in WHOSE:
        for line in together([n for n in harmless if n in accepted[which]]):
            print(f"NOT A TEST, nothing freed is read (accepted by {WHOSE[which]}): {line}")
    for why in sorted({ran[n] for n in odd}):
        for line in together([n for n in odd if ran[n] == why]):
            print(f"NOT RUN: {line}: {why}")
    whys = collections.defaultdict(list)
    for n, why in broken.items():
        whys[why].append(n)
    for why, names in sorted(whys.items(), key=lambda x: -len(x[1]))[:15]:
        print(f"NOT A PROGRAM ({len(names)}): {names[0]}: {why}")
    for n, why in sorted(unasked.items()):
        print(f"NOT ASKED: {n}: {why}")
    if o.list:
        for which in WHOSE:
            for codes in sorted({n.split(" ", 2)[2] for n in refused[which]}):
                for line in together([n.rsplit(" " + codes, 1)[0] for n in refused[which] if n.split(" ", 2)[2] == codes]):
                    print(f"REFUSED by {WHOSE[which]}, {codes}: {line}")
    print(f"{len(asked)} methods, {len(files)} files, {sum(count[k] for k in count if len(k) == 2)} programs; accepted of the bad: "
          f"{len(holes['old'])} by `dz check`, {len(holes['new'])} by the new check; {len(harmless)} read nothing freed, "
          f"{len(odd)} did not run, {len(broken)} are no program; {time.time() - start:.0f} s")
    sys.exit(1 if holes["old"] or holes["new"] else 0)


if __name__ == "__main__":
    main()
