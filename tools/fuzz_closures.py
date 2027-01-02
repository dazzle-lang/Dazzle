"""fuzz_closures.py: what a call of a closure does to what is in use around it (T-1365, T-1366), and a function of less said (T-1656).

A closure's type says only what it kills, and a call of one says nothing of what the closure captured. Seven
families of program are made of the ways that could matter:

- `rc`: a closure replaces an `Rc` while a block uses its value, by each way to replace one, each way to
  run a closure, and each place the `Rc` may be. Replacing it is allowed, and the value has to live until
  the block ends (spec §14.5), so each must be accepted, and right with every value on the heap under
  AddressSanitizer.
- `view`: a closure, or a function, keeps a view in what it captured or was lent, and what it views is
  freed after. A `bad` one is refused, and a `good` one, which views what nothing frees, is accepted.
- `given`: a function gives a view of an `Rc`'s value, or of a static, to a function value it was given, a closure or a plain
  function, that frees it through another handle and reads on.
- `leaves`: a function gives away a closure it made, by each way out of it and with each thing it may have captured (T-1633).
  Refused, unless it captured nothing, was given, or is called where it was made.
- `chain`: `map`, `filter` and `indexed` after one another in a generic function, each with a closure, and a function kept beside
  a value of a type parameter (T-1631). A `bad` one is refused, and a `good` one accepted.
- `lends`: a function gives a reference into a struct it is given, and is called by what says less of where: a trait, an
  object, a base, or a function type, which it comes to through a tuple, an `if`, an array (T-1656). The struct is plain or a
  view struct, which stands for what it views; what is lent is its own or what it views, and after the call the struct is used,
  changed or gone. A `bad` one is refused, and a `good` one accepted.
- `kill`: a closure ends what is in use around its call, a payload, an element or a `Box`'s value. Refused, or
  right.

    DZ=target/debug/dz python tools/fuzz_closures.py [--only rc] [--batch 40] [--jobs 4] [--no-run] [--work DIR] [--list FILE]

Accepted programs are run, many to a program, with clang's AddressSanitizer; one that fails is run again
alone. Prints each that is wrong, and exits 1 if there is any.
`--list` writes what was said of each, which two compilers can be compared by."""

import argparse
import collections
import itertools
import os
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

PRELUDE = """struct Bag {
    pub items: List<String>
    pub next: Rc<Bag> = null
}

struct Own {
    pub n: i32
    pub h: Rc<Bag>

    pub fn drop_it(&mut self) {
        self.h = null
    }
}

union Shape {
    Named { name: String }
    Round { r: i32 }
}

#[thread_local]
pub static NAMES: List<String> = List<String>()

#[thread_local]
pub static ONE: i32 = 1

#[thread_local]
static KEPT: Rc<Bag> = null

view struct Runs {
    pub f: view fn()

    pub fn go(&self) {
        (self.f)()
    }
}

view struct Last {
    pub f: view fn()
}

impl Drop for Last {
    fn drop(&mut self) {
        (self.f)()
    }
}

view struct Hold {
    pub at: &str
}

fn text(n: i32) -> String {
    return format!("a text too long to be kept inside the string {}", n)
}

fn bag(n: i32) -> Rc<Bag> {
    let mut b = Bag{ items: List<String>() }
    b.items.push(text(n))
    return Rc<Bag>(b)
}

fn run(f: view fn()) {
    f()
}

fn twice(f: view fn()) {
    run(f)
    f()
}

fn empty(h: &mut Rc<Bag>) {
    h = null
}

fn three() -> List<i32> {
    let mut xs = List<i32>()
    xs.push(3)
    xs.push(1)
    xs.push(2)
    return xs
}
"""

# --- how a closure is run: what is made before the block, and the lines in it. `{c}` is the closure's
# body, already indented lines.
RUN = {
    "named": ("", "let f_ = fn() {{ {c} }}\nf_()"),
    "before": ("let f_ = fn() {{ {c} }}", "f_()"),
    "handed": ("", "run(fn() {{ {c} }})"),
    "handed_before": ("let f_ = fn() {{ {c} }}", "run(f_)"),
    "twice": ("", "twice(fn() {{ {c} }})"),
    "loop": ("", "for _i in 0..2 {{\nrun(fn() {{ {c} }})\n}}"),
    "struct_method": ("let r_ = Runs{{ f: fn() {{ {c} }} }}", "r_.go()"),
    "struct_field": ("", "let r_ = Runs{{ f: fn() {{ {c} }} }}\n(r_.f)()"),
    "struct_ref": ("let r_ = Runs{{ f: fn() {{ {c} }} }}\nlet q_ = &r_", "q_.go()"),
    "dropped": ("", "{{\nlet d_ = Last{{ f: fn() {{ {c} }} }}\n}}"),
    "tuple": ("let t_ = (fn() {{ {c} }}, 1)", "(t_.0)()"),
    "optional": ("let mut o_: (view fn())? = fn() {{ {c} }}", "let g_ = o_ or unreachable\ng_()"),
    "closure": ("", "let f_ = fn() {{ {c} }}\nlet g_ = fn() {{ f_() }}\ng_()"),
    "nested": ("", "run(fn() {{ run(fn() {{ {c} }}) }})"),
    "retain": ("let mut xs_ = three()", "xs_.retain(fn(_x) {{ {c}\nreturn true }})"),
    "sort_by": ("let mut xs_ = three()", "xs_.sort_by(fn(a_, b_) {{ {c}\nreturn a_ < b_ }})"),
    "filter": ("let xs_ = three()", "for x_ in xs_.filter(fn(_x) {{ {c}\nreturn true }}) {{\nassert(x_ > 0)\n}}"),
    # Its first element is asked of when it is made, so what it does waits for the second.
    "filter_before": ("let xs_ = three()\nlet it_ = xs_.filter(fn(q_) {{ if q_ == 2 {{\n{c}\n}}\nreturn true }})",
                      "for x_ in it_ {{\nassert(x_ > 0)\n}}"),
    "map": ("let xs_ = three()", "for x_ in xs_.map(fn(x) {{ {c}\nreturn x + 1 }}) {{\nassert(x_ > 0)\n}}"),
    "deferred": ("", "defer run(fn() {{ {c} }})"),
}

# --- how a closure lets go of the `Rc` at `{h}`, whose owner is `{o}`, a place written whole as `{w}`.
LET_GO = {
    "null": "{h} = null",
    "other": "{h} = bag(9)",
    "replace": "let _old = replace(&mut {h}, null)",
    "fn": "empty(&mut {h})",
    "whole": "{o} = {w}",
    "method": "{o}.drop_it()",
    "alias": "k_ = null",
}

# --- where the `Rc` is: what declares it, its place, its owner and the owner whole, and, for one that a
# function is lent, that function's parameters and what it is given.
HOME = {
    "local": ("let mut h = bag(1)", "h", None, None),
    "field": ("let mut o = Own{{ n: 1, h: bag(1) }}", "o.h", "o", "Own{{ n: 2, h: null }}"),
    "tuple": ("let mut t = (bag(1), 1)", "t.0", None, None),
    "nested": ("let mut o = (Own{{ n: 1, h: bag(1) }}, 1)", "o.0.h", "o.0", "Own{{ n: 2, h: null }}"),
    "array": ("let mut l = [bag(1), bag(8)]", "l[0]", None, None),
    "listed": ("let mut l = List<Rc<Bag>>()\nl.push(bag(1))", "l[0]", None, None),
}
OPEN = {
    "if_let": ("if let &b = {h} {{\n{in_}\nprintln!(\"{{}}\", b.items[0])\n}}"),
    "if_let_mut": ("if let &mut b = {h} {{\n{in_}\nprintln!(\"{{}}\", b.items[0])\n}}"),
    "or": ("let b = {h} or return\n{in_}\nprintln!(\"{{}}\", b.items[0])"),
}


def indent(text):
    """`text` with a line for each statement, by its braces."""
    out, depth = [], 0
    for line in text.replace("{ ", "{\n").replace(" }", "\n}").split("\n"):
        line = line.strip()
        if not line:
            continue
        back = len(line) - len(line.lstrip("})"))
        out.append("    " * max(0, depth - (1 if back else 0)) + line)
        depth += line.count("{") - line.count("}")
    return "\n".join(out)


def literal(text):
    """Keep the braces of a struct literal and of a format string on their line."""
    text = re.sub(r"(\w)\{ ([^{}\n]*) \}", r"\1{\2}", text)
    return re.sub(r"(\w)\{ ([^{}\n]*\{[^{}\n]*\}[^{}\n]*) \}", r"\1{\2}", text)


def fn(name, body, params="", more=""):
    return f"fn {name}({params}){more} {{\n" + "\n".join(
        "    " + l for l in indent(literal(body)).split("\n")) + "\n}\n\n"


def rc_cases():
    """`(name, text of its functions, what it prints, whether it may be refused)`."""
    said = "a text too long to be kept inside the string 1\n"
    for home, go, how, opened in itertools.product(HOME, LET_GO, RUN, OPEN):
        decl, h, owner, whole = HOME[home]
        effect = LET_GO[go]
        if "{o}" in effect and owner is None:
            continue
        # A `defer` or a `let` in `or`'s block reads it before it runs.
        before, inside = RUN[how]
        c = effect.format(h=h, o=owner, w=(whole or "").format())
        pre = before.format(c=c)
        if go == "alias":
            pre = f"let k_ = &mut {h}\n" + pre
        block = OPEN[opened].format(h=h, in_=inside.format(c=c))
        yield f"rc_{home}_{go}_{how}_{opened}", fn("@", "\n".join([decl.format(), pre, block])), said, False
    # In a function lent the handle and something that replaces it.
    lent = {
        "closure": ("h: &Rc<Bag>, f: view fn()", "f()", "&h, fn() {{ h = null }}"),
        "closure_on": ("h: &Rc<Bag>, f: view fn()", "run(f)", "&h, fn() {{ h = null }}"),
        "struct": ("h: &Rc<Bag>, r: &Runs", "r.go()", "&h, &Runs{{ f: fn() {{ h = null }} }}"),
        "struct_val": ("h: &Rc<Bag>, r: Runs", "(r.f)()", "&h, Runs{{ f: fn() {{ h = null }} }}"),
        "captured": ("h: &Rc<Bag>, f: view fn()", "let g_ = fn() {{ f() }}\ng_()", "&h, fn() {{ h = null }}"),
        "mut": ("h: &Rc<Bag>, k: &mut Rc<Bag>", "k = null", "&h, &mut h"),
        "mut_fn": ("h: &Rc<Bag>, k: &mut Rc<Bag>", "empty(&mut k)", "&h, &mut h"),
        "mut_closure": ("h: &Rc<Bag>, k: &mut Rc<Bag>", "run(fn() {{ k = null }})", "&h, &mut h"),
        "retain": ("h: &Rc<Bag>, f: view fn()", "let mut xs_ = three()\nxs_.retain(fn(_x) {{ f()\nreturn true }})",
                   "&h, fn() {{ h = null }}"),
        "filter": ("h: &Rc<Bag>, f: view fn()", "let xs_ = three()\nfor _x in xs_.filter(fn(_y) {{ f()\nreturn true }}) {{\n}}",
                   "&h, fn() {{ h = null }}"),
        "drop": ("h: &Rc<Bag>, f: view fn()", "{{\nlet d_ = Last{{ f: f }}\n}}", "&h, fn() {{ h = null }}"),
        "static": ("h: &Rc<Bag>", "KEPT = null", "&KEPT"),
        "static_fn": ("h: &Rc<Bag>", "let_kept_go()", "&KEPT"),
        "static_closure": ("h: &Rc<Bag>, f: view fn()", "f()", "&KEPT, fn() {{ KEPT = null }}"),
        "own": ("h: &Rc<Bag>, o: &mut Own", "o.h = null", "&o.h, &mut o"),
        "own_method": ("h: &Rc<Bag>, o: &mut Own", "o.drop_it()", "&o.h, &mut o"),
        "own_whole": ("h: &Rc<Bag>, o: &mut Own", "o = Own{{ n: 2, h: null }}", "&o.h, &mut o"),
        "list": ("h: &Rc<Bag>, l: &mut List<Rc<Bag>>", "l[0] = null", "&l[0], &mut l"),
        "tuple": ("h: &Rc<Bag>, k: (&mut Rc<Bag>, i32)", "k.0 = null", "&h, (&mut h, 1)"),
        "through": ("t: &Bag, k: &Rc<Bag>", "let mut d_ = k.clone()\nif let &mut x_ = d_ {{\nx_.next = null\n}}", None),
        "through_fn": ("t: &Bag, k: &Rc<Bag>", "cut(k)", None),
        "through_closure": ("t: &Bag, f: view fn()", "f()", None),
    }
    decls = "let mut h = bag(1)\nlet mut o = Own{{ n: 1, h: bag(1) }}\nlet mut l = List<Rc<Bag>>()\nl.push(bag(1))\nKEPT = bag(1)\nh.clone()\no.n += 1\n"
    for (name, (params, inside, given)), opened in itertools.product(lent.items(), OPEN):
        h = "h" if given else "t.next"
        block = OPEN[opened]
        if opened == "if_let_mut":
            # Written through a `&mut` alone: the same handle, lent to write.
            continue
        text = fn("@f", block.format(h=h, in_=inside.format()), params)
        if given:
            main = decls.format() + f"@f({given.format()})"
        else:
            last = "fn() { if let &mut x_ = c { x_.next = null } }" if name == "through_closure" else "&c"
            main = ("let mut a = bag(2)\nif let &mut x_ = a {\nx_.next = bag(1)\n}\nlet mut c = a.clone()\nc = a.clone()\n"
                    f"if let &t = a {{\n@f(&t, {last})\n}}")
        yield f"rc_lent_{name}_{opened}", text + fn("@", main), said, name.startswith("through")


# --- where a closure keeps a view: what declares it, what stores the view `{v}` of a `&str` or a
# `&String`, and what reads it.
DEST = {
    "str": ("let mut t: &str = \"\"", "t = {v}.as_str()", "println!(\"{{}}\", t)"),
    "alias": ("let mut s_: &str = \"\"\nlet t = &mut s_", "t = {v}.as_str()", "println!(\"{{}}\", t)"),
    "struct": ("let mut t = Hold{{ at: \"\" }}", "t.at = {v}.as_str()", "println!(\"{{}}\", t.at)"),
    "whole": ("let mut t = Hold{{ at: \"\" }}", "t = Hold{{ at: {v}.as_str() }}", "println!(\"{{}}\", t.at)"),
    "opt": ("let mut t: (&str)? = none", "t = {v}.as_str()", "println!(\"{{}}\", t or \"\")"),
    "opt_ref": ("let mut t: (&String)? = none", "t = &{v}", "if let u_ = t {{\nprintln!(\"{{}}\", u_)\n}}"),
    "slice": ("let mut t: &[]u8 = \"abc\".as_bytes()", "t = {v}.as_str().as_bytes()", "println!(\"{{}}\", t[0])"),
    "array": ("let mut t: [2]&str = [\"\", \"\"]", "t[1] = {v}.as_str()", "println!(\"{{}}\", t[1])"),
    "tuple": ("let mut t = (\"\", 1)", "t.0 = {v}.as_str()", "println!(\"{{}}\", t.0)"),
    "list": ("let mut t = List<&str>()", "t.push({v}.as_str())", "println!(\"{{}}\", t[0])"),
    "through": ("let mut t: &str = \"\"", "keep_(&mut t, &{v})", "println!(\"{{}}\", t)"),
    "copied": ("let mut t: &str = \"\"", "let p_ = &{v}\nlet w_ = p_.as_str()\nt = w_", "println!(\"{{}}\", t)"),
}
# --- what is viewed: declared, named, freed after the call, and what the body needs in its `kills`.
SOURCE = {
    "static": ("NAMES.clear()\nNAMES.push(text(1))", "NAMES[0]", "NAMES.clear()", " kills NAMES"),
    "local": ("let mut xs = List<String>()\nxs.push(text(1))", "xs[0]", "xs.clear()", ""),
    "own": ("", "inner_", "", ""),
    "rc": ("let mut h = bag(1)", "b.items[0]", "h = null", ""),
}


def view_cases():
    for (dest, (td, store, read)), (src, (sd, name, free, kills)), how in itertools.product(
            DEST.items(), SOURCE.items(), RUN):
        if how in ("deferred",):
            continue
        before, inside = RUN[how]
        c = store.format(v=name)
        if src == "own":
            c = f"let inner_ = text(1)\n{c}"
        if src == "rc":
            c = f"if let &b = h {{ {c} }}"
        run = "\n".join(x for x in [before.format(c=c), inside.format(c=c)] if x)
        for bad in (True, False):
            if not bad and src in ("own", "rc"):
                continue
            after = f"{free}\n{read.format()}" if bad else f"{read.format()}\n{free}"
            text = fn("@", "\n".join([td.format(), sd, run, after]), "", kills)
            yield f"view_{'bad' if bad else 'unsaid'}_{dest}_{src}_{how}", text, None, True
    # Freed by the function that calls the closure, or by the next pass of what calls it.
    callee = {
        "after": ("f: view fn()", "f()\nNAMES.clear()"),
        "between": ("f: view fn()", "f()\nNAMES.clear()\nNAMES.push(text(2))\nf()"),
        "struct": ("r: &Runs", "r.go()\nNAMES.clear()"),
        "loop": ("f: view fn()", "for _i in 0..2 {{\nf()\nNAMES.clear()\nNAMES.push(text(2))\n}}"),
    }
    for (dest, (td, store, read)), (when, (params, body)) in itertools.product(DEST.items(), callee.items()):
        closure = "fn() {{ " + store.format(v="NAMES[0]") + " }}"
        if when in ("between", "loop"):
            closure = "fn() {{ if t_ {{ " + read.format() + " }} else {{ t_ = true\n" + store.format(v="NAMES[0]") + " }} }}"
        given = "&Runs{{ f: " + closure + " }}" if when == "struct" else closure
        text = fn("@f", body.format(), params, " kills NAMES")
        main = "\n".join([td.format(), "let mut t_ = false\nt_ = false", SOURCE["static"][0],
                          "@f(" + given.replace("{{", "{").replace("}}", "}") + ")", read.format()])
        yield f"view_bad_{dest}_callee_{when}", text + fn("@", main, "", " kills NAMES"), None, True
        # What the function shows it: a text of its own.
        text = fn("@f", "let s_ = text(1)\nf(&s_)", "f: view fn(s: &String)")
        main = "\n".join([td.format(), "@f(fn(s) { " + store.format(v="s") + " })", read.format()])
        yield f"view_bad_{dest}_shown_{when}", text + fn("@", main), None, True
    # The same by a function, a method, a trait's, one called by its value, and what makes a struct.
    fns = {
        "fn": ("fn @f(t: &mut &str){s} {{\n    t = NAMES[0].as_str()\n}}\n\n", "@f(&mut t)", "t", "NAMES to t"),
        "fn_on": ("fn @g(t: &mut &str) sends NAMES to t {{\n    t = NAMES[0].as_str()\n}}\n\nfn @f(t: &mut &str){s} {{\n    @g(&mut t)\n}}\n\n",
                  "@f(&mut t)", "t", "NAMES to t"),
        "fn_list": ("fn @f(t: &mut List<&str>) kills t%items{s} {{\n    t.push(NAMES[0].as_str())\n}}\n\n", "@f(&mut l)", "l[0]", "NAMES to t"),
        "fn_struct": ("fn @f(t: &mut Hold){s} {{\n    t.at = NAMES[0].as_str()\n}}\n\n", "@f(&mut o)", "o.at", "NAMES to t"),
        "method": ("view struct V@ {{\n    pub at: &str\n\n    pub fn pick(&mut self){s} {{\n        self.at = NAMES[0].as_str()\n    }}\n}}\n\n",
                   "let mut v = V@{ at: \"\" }\nv.pick()", "v.at", "NAMES to self"),
        "ctor": ("view struct V@ {{\n    pub at: &str\n\n    pub V@() {{\n        self.at = NAMES[0].as_str()\n    }}\n}}\n\n",
                 "let v = V@()", "v.at", None),
        "value": ("fn @f(t: &mut &str){s} {{\n    t = NAMES[0].as_str()\n}}\n\n",
                  "let g_: fn(t: &mut &str) = @f\ng_(&mut t)", "t", "NAMES to t"),
        "value_said": ("fn @f(t: &mut &str){s} {{\n    t = NAMES[0].as_str()\n}}\n\n",
                       "let g_: fn(t: &mut &str) sends NAMES to t = @f\ng_(&mut t)", "t", "NAMES to t"),
        "trait": ("trait P@ {{\n    fn pick(&self, t: &mut &str)\n}}\n\nstruct S@ {{\n    pub n: i32\n}}\n\nimpl P@ for S@ {{\n"
                  "    fn pick(&self, t: &mut &str){s} {{\n        t = NAMES[0].as_str()\n    }}\n}}\n\n",
                  "let p_ = S@{ n: 1 }\np_.pick(&mut t)", "t", "NAMES to t"),
        "trait_said": ("trait P@ {{\n    fn pick(&self, t: &mut &str) sends NAMES to t\n}}\n\nstruct S@ {{\n    pub n: i32\n}}\n\nimpl P@ for S@ {{\n"
                       "    fn pick(&self, t: &mut &str){s} {{\n        t = NAMES[0].as_str()\n    }}\n}}\n\n",
                       "let p_ = S@{ n: 1 }\np_.pick(&mut t)", "t", "NAMES to t"),
    }
    decls = "NAMES.clear()\nNAMES.push(text(1))\nlet mut t: &str = \"\"\nlet mut l = List<&str>()\nlet mut o = Hold{ at: \"\" }"
    for name, (text, call, read, clause) in fns.items():
        for said, bad in itertools.product((False, True), (True, False)):
            if said and clause is None:
                continue
            show = f"println!(\"{{}}\", {read})"
            use = "o.at = t\nl.push(o.at)" if name not in ("fn_list", "fn_struct") else "t = \"\"\nprint!(\"{}\", t)"
            main = "\n".join([decls, call, f"NAMES.clear()\n{show}" if bad else f"{use}\n{show}\nNAMES.clear()"])
            kind = "bad" if bad else "good" if said and name not in ("value", "trait") else "unsaid"
            yield (f"view_{kind}_by_{name}_{'said' if said else 'silent'}{'_after' if not bad else ''}",
                   text.format(s=f" sends {clause}" if said else "") + fn("@", main, "", " kills NAMES"), None, True)


def kill_cases():
    alive = {
        "optional": ("let mut o: String? = text(1)", "if let &b = o {{\n{in_}\nprintln!(\"{{}}\", b)\n}}",
                     {"none": "o = none", "other": "o = text(2)"}),
        "box": ("let mut o = Box<String>(text(1))", "if let &b = o {{\n{in_}\nprintln!(\"{{}}\", b)\n}}",
                {"null": "o = null", "other": "o = Box<String>(text(2))"}),
        "payload": ("let mut o = Shape::Named{{ name: text(1) }}",
                    "switch o {{\ncase Named(&b) {{\n{in_}\nprintln!(\"{{}}\", b.name)\n}}\ncase Round {{\n}}\n}}",
                    {"other": "o = Shape::Round{{ r: 1 }}"}),
        "element": ("let mut o = List<String>()\no.push(text(1))", "let b = &o[0]\n{in_}\nprintln!(\"{{}}\", b)",
                    {"clear": "o.clear()", "whole": "o = List<String>()", "element": "o[0] = text(2)"}),
        "for": ("let mut o = List<String>()\no.push(text(1))", "for &b in o {{\n{in_}\nprintln!(\"{{}}\", b)\n}}",
                {"clear": "o.clear()", "push": "o.push(text(2))"}),
        "field": ("let mut o = Bag{{ items: List<String>() }}\no.items.push(text(1))",
                  "let b = o.items[0].as_str()\n{in_}\nprintln!(\"{{}}\", b)",
                  {"clear": "o.items.clear()", "whole": "o = Bag{{ items: List<String>() }}"}),
        "in_rc": ("let mut o = bag(1)\nlet mut c = o.clone()", "if let &x_ = o {{\nlet b = x_.items[0].as_str()\n{in_}\nprintln!(\"{{}}\", b)\n}}",
                  {"clear": "if let &mut y_ = c {{ y_.items.clear() }}", "element": "if let &mut y_ = c {{ y_.items[0] = text(2) }}"}),
        "sliced_in_rc": ("let mut o = bag(1)\nlet mut c = o.clone()", "if let &x_ = o {{\nlet l_ = x_.items[..]\nlet b = l_[0].as_str()\n{in_}\nprintln!(\"{{}}\", b)\n}}",
                  {"clear": "if let &mut y_ = c {{ y_.items.clear() }}", "element": "if let &mut y_ = c {{ y_.items[0] = text(2) }}"}),
        "static": ("NAMES.clear()\nNAMES.push(text(1))", "let b = NAMES[0].as_str()\n{in_}\nprintln!(\"{{}}\", b)",
                   {"clear": "NAMES.clear()", "element": "NAMES[0] = text(2)"}),
    }
    for name, (decl, block, effects) in alive.items():
        for (e, effect), how in itertools.product(effects.items(), RUN):
            before, inside = RUN[how]
            c = effect.format()
            text = "\n".join([decl.format(), before.format(c=c), block.format(in_=inside.format(c=c))])
            yield f"kill_{name}_{e}_{how}", fn("@", text, "", " kills NAMES" if name == "static" else ""), None, True


# --- what a function gives to the function value `f` it was given: its parameters, how it calls `f`, the type of
# what is given, what it is given beside `f`. `{w}` is a second handle, which a plain function has to be given.
GIVES = {
    "value": ("h: &Rc<Bag>", "if let &x = h {{\nf(x{w})\n}}", "&Bag", "&h"),
    "value_or": ("h: &Rc<Bag>", "let x = h or return\nf(&x{w})", "&Bag", "&h"),
    "part": ("h: &Rc<Bag>", "if let &x = h {{\nf(&x.items[0]{w})\n}}", "&String", "&h"),
    "text": ("h: &Rc<Bag>", "if let &x = h {{\nf(x.items[0].as_str(){w})\n}}", "&str", "&h"),
    "list": ("h: &Rc<Bag>", "if let &x = h {{\nf(&x.items{w})\n}}", "&List<String>", "&h"),
    "slice": ("h: &Rc<Bag>", "if let &x = h {{\nf(x.items[..]{w})\n}}", "&[]String", "&h"),
    "iter": ("h: &Rc<Bag>", "if let &x = h {{\nf(x.items.iter(){w})\n}}", "SliceIter<String>", "&h"),
    "each": ("h: &Rc<Bag>", "if let &x = h {{\nfor &s_ in x.items {{\nf(s_{w})\n}}\n}}", "&String", "&h"),
    "kids": ("h: &List<Rc<Bag>>", "for &k in h {{\nif let &x = k {{\nf(x{w})\n}}\n}}", "&Bag", "&kids_"),
    "owner": ("h: &Own", "if let &x = h.h {{\nf(x{w})\n}}", "&Bag", "&own_"),
    "weak": ("h: &Weak<Bag>", "if let &x = h {{\nf(x{w})\n}}", "&Bag", "&weak_"),
    "clone": ("h: &Rc<Bag>", "let c_ = h.clone()\nif let &x = c_ {{\nf(x{w})\n}}", "&Bag", "&h"),
    "on": ("h: &Rc<Bag>", "if let &x = h {{\n@on(x, f{w})\n}}", "&Bag", "&h"),
    "through": ("h: &Rc<Bag>", "@in(h, f{w})", "&Bag", "&h"),
    "kept_across": ("h: &Rc<Bag>", "if let &x = h {{\nlet s_ = x.items[0].as_str()\nf(x{w})\nprintln!(\"{{}}\", s_)\n}}", "&Bag", "&h"),
    "in_struct": ("h: &Rc<Bag>", "let g_ = @G{{ f: f }}\nif let &x = h {{\n(g_.f)(x{w})\n}}", "&Bag", "&h"),
    "in_closure": ("h: &Rc<Bag>", "let g_ = fn(b: &Bag) {{ f(b{w}) }}\nif let &x = h {{\ng_(x)\n}}", "&Bag", "&h"),
    "static": ("_h: &Rc<Bag>", "f(&NAMES[0]{w})", "&String", "&h"),
    "generic": ("h: &Rc<Bag>", "if let &x = h {{\n@any<Bag>(x, f{w})\n}}", "&Bag", "&h"),
}
# --- what is read of it after, by its type.
READS = {
    "&Bag": ("let r_ = x_.items[0].as_str()", "r_"),
    "&String": ("let r_ = x_.as_str()", "r_"),
    "&str": ("let r_ = x_", "r_"),
    "&List<String>": ("let r_ = x_[0].as_str()", "r_"),
    "&[]String": ("let r_ = x_[0].as_str()", "r_"),
    "SliceIter<String>": ("let mut i_ = x_\nlet r_ = i_.get().as_str()", "r_"),
}
# --- what the function given does to the value meanwhile, by the handle `{c}`.
FREES = {
    "clear": "@clear(&{c})",
    "write": "let mut d_ = {c}.clone()\nif let &mut y_ = d_ {{\ny_.items = List<String>()\n}}",
    "element": "let mut d_ = {c}.clone()\nif let &mut y_ = d_ {{\ny_.items[0] = text(5)\n}}",
    "static": "NAMES.clear()",
    "reads": "if let &y_ = {c} {{\nprintln!(\"{{}}\", y_.items.len())\n}}",
}
SET_UP = ("let mut h = bag(1)\nlet c = h.clone()\nlet mut kids_ = List<Rc<Bag>>()\nkids_.push(h.clone())\n"
          "let own_ = Own{ n: 1, h: h.clone() }\nlet weak_ = Weak<Bag>(&h)\nNAMES.clear()\nNAMES.push(text(1))\n")


def given_cases():
    for (gives, (params, calls, ty, arg)), (frees, free), plain in itertools.product(
            GIVES.items(), FREES.items(), (False, True)):
        if (frees == "static") != (gives == "static") and not (frees == "reads" and gives == "static"):
            continue
        pre, r = READS[ty]
        w, wt = (", w", ", w: &Rc<Bag>") if plain else ("", "")
        ft = f"fn({ty}{', &Rc<Bag>' if plain else ''})"
        ft = ft if plain else "view " + ft
        kills = " kills NAMES" if frees == "static" else ""
        sig = f"f: {ft}{kills}{wt}"
        for bad in (True,) if frees == "reads" else (True, False):
            does = free.format(c="w" if plain else "c")
            show = f"println!(\"{{}}\", {r})"
            body = f"{pre}\n{does}\n{show}" if bad else f"{pre}\n{show}\n{does}"
            text = ("fn @clear(h: &Rc<Bag>) {\n    let mut d = h.clone()\n    if let &mut y = d {\n"
                    "        y.items.clear()\n    }\n}\n\n")
            if gives in ("on", "through"):
                text += fn("@on", f"f(x{w})", f"x: &Bag, {sig}")
            if gives == "through":
                text += fn("@in", f"if let &x = h {{\n@on(x, f{w})\n}}", f"h: &Rc<Bag>, {sig}")
            if gives == "generic":
                text += fn("@any<T>", f"f(x{w})", f"x: &T, {sig.replace('&Bag', '&T')}")
            if gives == "in_struct":
                text += f"view struct @G {{\n    pub f: {ft}\n}}\n\n"
            text += fn("@f", calls.format(w=w), f"{params}, {sig}", kills)
            if plain:
                text += fn("@do", body, f"x_: {ty}, w: &Rc<Bag>", kills)
                main = SET_UP + f"@f({arg}, @do, &c)"
            else:
                main = SET_UP + f"@f({arg}, fn(x_) {{ {body} }})"
            yield (f"given_{'good' if frees == 'reads' else 'bad' if bad else 'after'}_{gives}_{frees}_{'fn' if plain else 'closure'}",
                   text + fn("@", main, "", " kills NAMES"), None, True)
    # By `std`'s own functions, of a list, a map or a set in an `Rc`, or of handles in one.
    std = {
        "filter": ("", "for &y in x.items.filter(fn(x_) {{ {c}\nreturn true }}) {{\nassert(y.len() > 0)\n}}", "&String"),
        "map": ("", "for y in x.items.map(fn(x_) {{ {c}\nreturn 1 }}) {{\nassert(y > 0)\n}}", "&String"),
        "filter_before": ("", "let it_ = x.items.filter(fn(x_) {{ {c}\nreturn true }})\nfor &y in it_ {{\nassert(y.len() > 0)\n}}", "&String"),
        "retain_mut": ("mut", "x.items.retain(fn(x_) {{ {c}\nreturn true }})", "&String"),
        "sort_mut": ("mut", "x.items.push(text(2))\nx.items.sort_by(fn(x_, _z) {{ {c}\nreturn false }})", "&String"),
    }
    for (name, (kind, call, ty)), (frees, free), bad in itertools.product(std.items(), FREES.items(), (True, False)):
        if frees == "static" or frees == "reads" and not bad:
            continue
        pre, r = READS[ty]
        show = f"println!(\"{{}}\", {r})"
        c = f"{pre}\n{free.format(c='c')}\n{show}" if bad else f"{pre}\n{show}"
        text = ("fn @clear(h: &Rc<Bag>) {\n    let mut d = h.clone()\n    if let &mut y = d {\n        y.items.clear()\n    }\n}\n\n")
        main = SET_UP + f"if let &{'mut ' if kind else ''}x = h {{\n{call.format(c=c)}\n}}"
        yield f"given_{'good' if frees == 'reads' else 'bad' if bad else 'after'}_std_{name}_{frees}", text + fn("@", main, "", " kills NAMES"), None, True
    # Handles in a collection, each opened in the closure.
    held = {
        "list_retain": ("let mut m_ = List<Rc<Bag>>()\nm_.push(h.clone())", "m_.retain(fn(k_) {{ {c}\nreturn true }})"),
        "list_filter": ("let mut m_ = List<Rc<Bag>>()\nm_.push(h.clone())", "for &y in m_.filter(fn(k_) {{ {c}\nreturn true }}) {{\nassert(y != null)\n}}"),
        "list_sort": ("let mut m_ = List<Rc<Bag>>()\nm_.push(h.clone())\nm_.push(h.clone())", "m_.sort_by(fn(k_, _z) {{ {c}\nreturn false }})"),
        "map_retain": ("let mut m_ = HashMap<i32, Rc<Bag>>()\nm_.insert(1, h.clone())", "m_.retain(fn(_k, k_) {{ {c}\nreturn true }})"),
        "slots_retain": ("let mut m_ = SlotMap<Rc<Bag>>()\nm_.insert(h.clone())", "m_.retain(fn(_k, k_) {{ {c}\nreturn true }})"),
    }
    for (name, (decl, call)), (frees, free), bad in itertools.product(held.items(), FREES.items(), (True, False)):
        if frees == "static" or frees == "reads" and not bad:
            continue
        show = "println!(\"{}\", r_)"
        body = f"let r_ = x_.items[0].as_str()\n" + (f"{free.format(c='c')}\n{show}" if bad else f"{show}")
        c = f"if let &x_ = k_ {{ {body} }}"
        text = ("fn @clear(h: &Rc<Bag>) {\n    let mut d = h.clone()\n    if let &mut y = d {\n        y.items.clear()\n    }\n}\n\n")
        yield (f"given_{'good' if frees == 'reads' else 'bad' if bad else 'after'}_held_{name}_{frees}",
               text + fn("@", SET_UP + decl + "\n" + call.format(c=c), "", " kills NAMES"), None, True)


HELPERS = """fn one() -> List<i32> {
    return List<i32>([1, 1])
}

fn three_fn() -> i32 {
    return 3
}

fn zero_fn() -> i32 {
    return 0
}

fn called(f: view fn() -> i32) -> i32 {
    return f()
}

fn through(f: view fn() -> i32) -> (view fn() -> i32) in f {
    return f
}

fn any<view T>(t: T) -> T in t {
    return t
}

fn gone<view T>(_t: T) {
}

/// Writes over what the functions that ended had of the stack.
fn deep(n: i32) -> i32 {
    let mut xs = [n, n, n, n, n, n, n, n, n, n, n, n, n, n, n, n, n, n, n, n, n, n, n, n]
    if n > 0 {
        xs[n as usize] = deep(n - 1)
    }
    let mut all = 0
    for x in xs {
        all += x
    }
    return all
}

fn let_kept_go() {
    KEPT = null
}

fn cut(k: &Rc<Bag>) {
    let mut d = k.clone()
    if let &mut x = d {
        x.next = null
    }
}

fn keep_(t: &mut &str, s: &String) sends s to t {
    t = s.as_str()
}

"""
# What a closure captures that its function did not make: who it is given to, the closure's body, and the place a clause names.
FN = "(view fn() -> i32)"
CAPTURES = {
    "field": ("&self", "", "", "return n", "self%*"),
    "field_mut": ("&mut self", "", "", "n += 0\nreturn n", "self%*"),
    "self": ("&self", "", "", "return self.val()", "self%*"),
    "self_fn": ("&self", "", "", "return f() + 3", "self%*"),
    "ref": ("&self", "a: &i32", "&n_", "return a + 0", "a"),
    "ref_mut": ("&self", "a: &mut i32", "&mut n_", "a += 0\nreturn a + 0", "a"),
    "struct": ("&self", "a: &@S", "&s2_", "return a.n", "a"),
    "view": ("&self", "a: @G", "@G{ f: three_fn }", "return a.f()", "a"),
    "slice": ("&self", "a: &[]i32", "xs_[..]", "return a[0]", "a"),
    "str": ("&self", "a: &str", "\"abc\"", "return a.len() as i32", "a"),
    "fn": ("&self", f"a: {FN}", "three_fn", "return a()", "a"),
    "item": ("&self", "a: &List<i32>", "&xs_", "return a[0]", "a"),
    "two": ("&self", "a: &i32", "&n_", "return a + n - 3", "(a, self%*)"),
    "nothing": ("&self", "", "", "return 3", "self%*"),
    "static": ("&self", "", "", "return NAMES.len() as i32 + 3", "self%*"),
}
# Ways for one to leave the function, or the pass, that it is written in: more that the function takes, what it gives, what it
# does, its clause, what is passed for more, and how its caller calls the closure.
LEAVES = {
    "return": ("", FN, "return {c}", "in", "", "r_()"),
    "local": ("", FN, "let c_ = {c}\nlet d_ = c_\nreturn d_", "in", "", "r_()"),
    "typed": ("", FN, f"let mut c_: {FN} = three_fn\nc_ = {{c}}\nreturn c_", "in", "", "r_()"),
    "block": ("", FN, f"let mut c_: {FN} = three_fn\nif n > 0 {{{{\nc_ = {{c}}\n}}}}\nreturn c_", "in", "", "r_()"),
    "loop": ("", FN, f"let mut c_: {FN} = three_fn\nfor i_ in 0..3 {{{{\nif i_ == 2 {{{{\nreturn c_\n}}}}\nc_ = {{c}}\n}}}}\nreturn three_fn",
             "in", "", "r_()"),
    "either": ("", FN, "return if n > 0 {{\n{c}\n}} else {{\nf\n}}", "in", "", "r_()"),
    "optional": ("", f"{FN}?", "return {c}", "in", "", "(r_ or three_fn)()"),
    "tuple": ("", f"({FN}, i32)", "return ({c}, 1)", "in", "", "r_.0()"),
    "view_struct": ("", "@G", "return @G{{ f: {c} }}", "in", "", "r_.f()"),
    "fallible": ("", f"!{FN}", "return {c}", "in", "", "r_()"),
    "through": ("", FN, "return through({c})", "in", "", "r_()"),
    "any": ("", FN, "return any({c})", "in", "", "r_()"),
    "list": ("", f"List<{FN}>", f"let mut l_ = List<{FN}>()\nl_.push({{c}})\nreturn l_", "in", "", "r_[0]()"),
    "array": ("", f"[2]{FN}", "return [{c}, three_fn]", "in", "", "r_[0]()"),
    "inner": ("", FN, f"let m_ = fn() -> {FN} {{{{ return {{c}} }}}}\nreturn m_()", "in", "", "r_()"),
    "inner_used": ("", "i32", f"let m_ = fn() -> {FN} {{{{ return {{c}} }}}}\nlet c_ = m_()\ndeep(9)\nreturn c_()", "", "", "r_"),
    "captured": ("", FN, "let c_ = {c}\nreturn fn() {{ return c_() }}", "in", "", "r_()"),
    "out": (f"o_: &mut {FN}", "", "o_ = {c}", "sends", f"let mut o_: {FN} = three_fn", "o_()"),
    "out_deferred": (f"o_: &mut {FN}", "", "defer {{\no_ = {c}\n}}", "sends", f"let mut o_: {FN} = three_fn", "o_()"),
    "out_struct": ("o_: &mut @G", "", "o_.f = {c}", "sends", "let mut o_ = @G{ f: three_fn }", "o_.f()"),
    "out_list": (f"o_: &mut List<{FN}>", "", "o_.push({c})", "push", f"let mut o_ = List<{FN}>()", "o_[0]()"),
    "field": ("", "", "f = {c}", "self", "", "s_.f()"),
    "pass": ("o_: &mut List<@G>", "", "parallel for &mut g_ in o_ {{\ng_.f = {c}\n}}", "sends",
             "let mut o_ = List<@G>()\nfor _ in 0..4 {\no_.push(@G{ f: three_fn })\n}", "o_[2].f()"),
    "pass_used": ("", "i32", "let mut o_ = [@G{{ f: three_fn }}, @G{{ f: three_fn }}, @G{{ f: three_fn }}]\nparallel for &mut g_ in o_ {{\n"
                  "g_.f = {c}\n}}\ndeep(9)\nreturn o_[1].f()", "", "", "r_"),
    "used": ("", "i32", "let c_ = {c}\ndeep(9)\nreturn c_()", "", "", "r_"),
    "used_block": ("", "i32", f"let mut c_: {FN} = three_fn\nfor _ in 0..2 {{{{\nc_ = {{c}}\n}}}}\ndeep(9)\nreturn c_()", "", "", "r_"),
    "used_list": ("", "i32", f"let mut l_ = List<{FN}>()\nfor _ in 0..4 {{{{\nl_.push({{c}})\n}}}}\ndeep(9)\nreturn l_[1]()", "", "", "r_"),
    "down": ("", "i32", "return called({c})", "", "", "r_"),
}


def leaves_cases():
    """A closure that captured what outlives its function, and leaves it by each way there is: what it captured is
    still there, and the record of it is not, which is in the function's frame (T-1633)."""
    types = f"""view struct @G {{
    pub f: {FN}
}}

"""
    for (cap, (this, param, arg, does, of)), (way, (more, ret, body, clause, held, got)) in itertools.product(
            CAPTURES.items(), LEAVES.items()):
        if way == "field":
            this = "&mut self"
        # What the passes share is only read, and holds no function.
        if way.startswith("pass") and cap not in ("ref", "slice", "str", "item"):
            continue
        c = f"fn() -> i32 {{ {does} }}"
        # What a function sends it takes by a `&mut`, and one that captured nothing sends nothing.
        if clause in ("sends", "push") and "self" in of:
            this = "&mut self"
        to = {"self%*": "self", "(a, self%*)": "self"}.get(of, of)
        sends = f" sends {to} to o_" if cap not in ("nothing", "static") else ""
        said = {"in": f" in {of}", "sends": sends, "push": " kills o_%items" + sends, "self": "", "": ""}[clause]
        if clause == "self" and not of.startswith("self"):
            said = " sends a to self"
        sig = ", ".join(x for x in (this, param, more) if x)
        args = ", ".join(x for x in (arg, "&mut o_" if more else "") if x)
        call = f"s_.go({args})" + (" or three_fn" if ret[:1] == "!" else "")
        text = (types + f"view struct @S {{\n    pub n: i32\n    pub f: {FN}\n\n    pub fn val(&self) -> i32 {{\n        return n\n    }}\n\n"
                f"    pub fn go({sig}){' !-> ' + ret[1:] if ret[:1] == '!' else ' -> ' + ret if ret else ''}{said} {{\n{body.format(c=c)}\n}}\n}}\n\n")
        main = ("let mut n_ = 3\nlet xs_ = three()\nlet s2_ = @S{ n: 3, f: zero_fn }\nlet mut s_ = @S{ n: 3, f: zero_fn }\nassert(xs_[0] == n_ && s2_.n == 3)\nn_ = 3\n"
                + (held + "\n" if held else "") + (f"let r_ = {call}" if ret else call)
                + f"\ndeep(20)\nprintln!(\"{{}}\", {got})")
        good = cap in ("nothing", "static") or way in ("used", "used_block", "used_list", "down")
        yield f"leaves_{'good' if good else 'bad'}_{cap}_{way}", text + fn("@", main), "3\n" if good else None, True
    # A default of a trait, whose `self` is any type, by itself and through a type parameter.
    for bad, kept in itertools.product((True, False), ("self", "given")):
        c = "fn() { return self.n_() }" if bad else "g"
        for by in ("type", "parameter"):
            text = (f"trait @D {{\n    fn n_(&self) -> i32\n    fn go(&self, g: {FN}) -> {FN} in (self%*, g) {{\n"
                    + (f"        return {c}\n" if kept == "self" else f"        let l_: [2]{FN} = [{c}, g]\n        return l_[0]\n")
                    + "    }\n}\n\nstruct @S {\n    pub n: i32\n}\n\nimpl @D for @S {\n    fn n_(&self) -> i32 {\n        return n\n    }\n}\n\n"
                    f"fn @any<T: @D>(t: &T, g: {FN}) -> {FN} in (t%*, g) {{\n    return t.go(g)\n}}\n\n")
            call = "s_.go(three_fn)" if by == "type" else "@any(&s_, three_fn)"
            yield (f"leaves_{'bad' if bad else 'good'}_default_{kept}_{by}",
                   text + fn("@", f"let s_ = @S{{ n: 3 }}\nlet r_ = {call}\ndeep(20)\nprintln!(\"{{}}\", r_())"), None if bad else "3\n", True)


# One step of a chain. `{c}` is a number that its function reads, and not the item.
STEPS = {
    "map": ".map(fn(_x) {{ return {c} + 0 }})",
    "filter": ".filter(fn(_x) {{ return {c} >= 0 }})",
    "indexed": ".indexed()",
}
# What a generic function is given to go over, and the chain's first step on it.
OVER = {
    "iter": ("<view I: Iterate + Clone>", "it: I, keep: view fn(I::Item) -> bool", "Filter<I>(it.clone(), keep)",
             "xs_.iter(), fn(_x) { return true }"),
    "list": ("<T>", "it: &List<T>, keep: view fn(&T) -> bool", "it.filter(keep)", "&xs_, fn(_x) { return true }"),
    "ints": ("", "it: &List<i32>, keep: view fn(&i32) -> bool", "it.filter(keep)", "&xs_, fn(_x) { return true }"),
}
# A view struct that keeps a function beside a value of a type parameter, which may have one too.
KEEPS = """trait P@ {
    fn set(&mut self, f: view fn() -> i32) sends f to self
    fn pick(&self) -> (view fn() -> i32) in self%*
}

view struct K@ {
    pub f: view fn() -> i32
}

impl P@ for K@ {
    fn set(&mut self, f: view fn() -> i32) sends f to self {
        self.f = f
    }

    fn pick(&self) -> (view fn() -> i32) in self%* {
        return self.f
    }
}

view struct W@<view T: P@> {
    pub t: T
    pub f: view fn() -> i32

    pub fn beside(&self) -> (view fn() -> i32) in self%* {
        return self.f
    }

    pub fn within(&self) -> (view fn() -> i32) in self%* {
        return self.t.pick()
    }

    pub fn either(&self, a: bool) -> (view fn() -> i32) in self%* {
        return if a {
            self.t.pick()
        } else {
            self.f
        }
    }
}

"""
# Where the function goes, and how it is got out: in the field, or in the value of a type parameter.
KINDS = {
    "beside": ("t.clone()", "{f}", "w_.beside()"),
    "within": ("k_", "g", "w_.within()"),
    "either": ("k_", "g", "w_.either(true)"),
}


def chain_cases():
    """Chains of steps in a generic function (T-1631), each with a function that captured something, and a view struct
    that keeps a function beside a value of a type parameter."""
    used = "let mut n_ = 0\nfor {e} in {c} {{\nn_ += {o}\n}}\nreturn n_"
    for (over, (generics, params, first, args)), depth in itertools.product(OVER.items(), (1, 2, 3)):
        for steps in itertools.product(STEPS, repeat=depth):
            # The items are the container's own until a step makes others.
            own = over != "iter" and steps[-1] != "map" and not {"map", "indexed"} & set(steps[:-1])
            e = ("_i, " if steps[-1] == "indexed" else "") + ("&_e" if own else "_e")

            def say(c):
                return first + "".join(STEPS[s].format(c=c) for s in steps)
            # A step made with no name is a copy, which the check has end with the statement (T-1634).
            kept = "good_kept" if over != "iter" else "unsaid_kept"
            ends = {
                "good_plain": used.format(e=e, c=say("1"), o="1"),
                "good_own": "let own_ = three()\n" + used.format(e=e, c=say("own_[0]"), o="own_[1]"),
                kept: f"let own_ = three()\nlet c_ = {say('own_[0]')}\n" + used.format(e=e, c="c_", o="own_[1]"),
            }
            if any(s != "indexed" for s in steps):
                ends["bad_cleared"] = ("let mut own_ = three()\nlet s_ = own_[..]\n"
                                       + used.format(e=e, c=say("s_[0]"), o="1\nown_ = three()"))
                ends["bad_outlived"] = (f"let out_ = three()\nlet mut c_ = {say('out_[0]')}\n{{\nlet own_ = three()\n"
                                        f"c_ = {say('own_[0]')}\n}}\n" + used.format(e=e, c="c_", o="1"))
            # One step alone captured what ends, and what is called in the loop may be any step's.
            fns = [i for i, s in enumerate(steps) if s != "indexed"]
            for i in fns if depth < 3 or over == "iter" else []:
                one = first + "".join(STEPS[s].format(c="s_[0]" if j == i else "1") for j, s in enumerate(steps))
                owned = "let mut own_ = three()\nlet s_ = own_[..]\n"
                ends[f"bad_one{i}"] = owned + used.format(e=e, c=one, o="1\nown_.push(1)")
                ends[f"bad_taken{i}"] = owned + f"let c_ = {one}\ngone(own_)\n" + used.format(e=e, c="c_", o="1")
                ends[f"bad_through{i}"] = owned + f"let c_ = any({one})\nown_ = three()\n" + used.format(e=e, c="c_", o="1")
                # Over an `I` of the body's own, what a step captured by value is thought to be put in it (T-1635).
                other = "good_other" if over != "iter" else "unsaid_other"
                ends[f"{other}{i}"] = owned + "let mut more_ = three()\n" + used.format(e=e, c=one, o="1\nmore_.push(1)")
            if over == "iter":
                mine = "Filter<I>(it.clone(), fn(_x) { return s_[0] > 0 })" + "".join(STEPS[s].format(c="1") for s in steps)
                ends["bad_first"] = "let mut own_ = three()\nlet s_ = own_[..]\n" + used.format(e=e, c=mine, o="1\nown_.push(1)")
            main = fn("@", f"let xs_ = three()\nprintln!(\"{{}}\", @g({args}))")
            for end, body in ends.items():
                head = f"fn @g{generics}({params}) -> i32 {{\n{body}\n}}\n\n"
                want = None if end.startswith("bad") else "3\n"
                yield f"chain_{end}_{over}_{'_'.join(steps)}", head + main, want, True
    for (kind, (t, g, got)), end in itertools.product(KINDS.items(), ("good_used", "bad_cleared", "bad_outlived")):
        f = "fn() { return s_[0] }" if end == "bad_cleared" else "fn() { return own_[0] }"
        made = f"let mut k_ = t.clone()\nk_.set({f})\n" if t == "k_" else ""
        made += f"let w_ = W@<T>{{ t: {t}, f: {g.format(f=f)} }}"
        body = {
            "good_used": f"let own_ = three()\n{made}\nlet q_ = {got}\nreturn q_()",
            "bad_cleared": f"let mut own_ = three()\nlet s_ = own_[..]\n{made}\nlet q_ = {got}\nown_ = three()\nreturn q_()",
            "bad_outlived": f"let mut q_ = g\n{{\nlet own_ = three()\n{made}\nq_ = {got}\n}}\nreturn q_()",
        }[end]
        head = f"fn @g<view T: P@ + Clone>(t: T, g: view fn() -> i32) -> i32 {{\n{body}\n}}\n\n"
        main = fn("@", "println!(\"{}\", @g(K@{ f: fn() { return 1 } }, fn() { return 2 }))")
        # What is put in a copy of `t` may be reached by `t`, as the check has it.
        name = "unsaid_used" if end == "good_used" and kind != "beside" else end
        yield f"chain_{name}_{kind}", KEEPS + head + main, "3\n" if end == "good_used" else None, True


# What is lent from: its declaration, how one is made, and its parts, each with the place and how it is read.
INNER = """view struct @I {
    pub xs: List<i32>
    pub n:  i32
    pub v:  &[]i32
}

"""
LENDERS = {
    "plain": ("struct @S {\n    pub xs: List<i32>\n    pub n:  i32\n}\n\n", "@S{{ xs: one(), n: 1 }}", {
        "own": ("o.xs%items", "return &o.xs[0]", "o_.xs.clear()\no_.xs.push(9)"),
        "number": ("o.n", "return &o.n", "o_.n = 9")}),
    "view": (INNER.replace("@I", "@S"), "@S{{ xs: one(), n: 1, v: {v} }}", {
        "own": ("o.xs%items", "return &o.xs[0]", "o_.xs.clear()\no_.xs.push(9)"),
        "number": ("o.n", "return &o.n", "o_.n = 9"),
        "viewed": ("o.v", "return &o.v[0]", "o_.xs.clear()\no_.n = 9")}),
    "nested": (INNER + "view struct @S {\n    pub i: @I\n}\n\n", "@S{{ i: @I{{ xs: one(), n: 1, v: {v} }} }}", {
        "own": ("o.i.xs%items", "return &o.i.xs[0]", "o_.i.xs.clear()\no_.i.xs.push(9)"),
        "number": ("o.i.n", "return &o.i.n", "o_.i.n = 9"),
        "viewed": ("o.i.v", "return &o.i.v[0]", "o_.i.xs.clear()\no_.i.n = 9"),
        "under": ("o.i%*", "return &o.i.v[0]", "o_.i.xs.clear()\no_.i.n = 9")}),
    "maybe": (INNER + "view struct @S {\n    pub i: @I?\n}\n\n", "@S{{ i: @I{{ xs: one(), n: 1, v: {v} }} }}", {
        "own": ("o.i%*", 'if let &p = o.i {\nreturn &p.xs[0]\n}\npanic!("none")', "o_.i = none"),
        "number": ("o.i%*", 'if let &p = o.i {\nreturn &p.n\n}\npanic!("none")', "o_.i = none")}),
    "listed": (INNER + "view struct @S {\n    pub i: List<@I>\n}\n\n",
               "@S{{ i: List<@I>([@I{{ xs: one(), n: 1, v: {v} }}]) }}", {
        "own": ("o.i[*].xs%items", "return &o.i[0].xs[0]", "o_.i[0].xs.clear()\no_.i[0].xs.push(9)"),
        "viewed": ("o.i[*].v", "return &o.i[0].v[0]", "o_.i.clear()")}),
}
# How it is called: declarations, what goes before the call in `by`, and the function called there. `{w}` is what the
# type says, `{n}` what the function does.
LESS = {
    "value": ("", "", "f"),
    "tuple": ("", "let a_ = (1, @f)\nlet b_: (i32, {w}) = a_\n", "(b_.1)"),
    "if": ("", "let b_ = if o.len() > 90 {{ @z }} else {{ @f }}\n", "b_"),
    "switch": ("", "let b_ = switch o.len() {{\ncase 1 {{ @f }}\ndefault {{ @z }}\n}}\n", "b_"),
    "array": ("", "let a_ = [@z, @f]\nlet b_ = a_[1]\n", "b_"),
    "slice": ("", "let a_: [1]{n} = [@f]\nlet c_: &[]{w} = a_[..]\nlet b_ = c_[0]\n", "b_"),
    "optional": ("", "let a_: ({n})? = @f\nlet c_: ({w})? = a_\nlet b_ = c_ or @z\n", "b_"),
    "or": ("", "let a_: ({w})? = none\nlet b_ = a_ or @f\n", "b_"),
    "result": ("fn @r() -> {n} {{\n    return @f\n}}\n\nfn @c(g: fn() -> {w}) -> {w} {{\n    return g()\n}}\n\n", "let b_ = @c(@r)\n", "b_"),
    "field": ("struct @H {{\n    pub f: {w}\n}}\n\n", "let h_ = @H{{ f: @f }}\nlet b_ = h_.f\n", "b_"),
}


def lends_cases():
    """A function that says where what it lends is, called by a type, a trait or a base that says less (T-1656)."""
    for (kind, (decl, made, parts)), (part, (place, body, change)) in (
            (k, p) for k in LENDERS.items() for p in k[1][2].items()):
        lent = part == "viewed"
        ways = [(f"{how}_{said}", how, said) for how in LESS for said in ("any", "both", "same") + (("part",) if kind not in ("plain", "view") else ())]
        ways += [(how, how, "any") for how in ("trait", "moved", "object", "base", "generic")]
        for (way, how, said), end in itertools.product(ways, ("used", "changed", "gone")):
            wide = {"any": "o%*", "both": f"(o%*, {place})", "same": place, "part": "o.i[*]%*" if kind == "listed" else "o.i%*"}[said]
            of = kind != "plain" and "view " or ""
            say = wide.replace("o", "self", 1) if wide[0] == "o" else wide
            body_ = indent(body).replace("\n", "\n    ")
            f = f"fn @f(o: &@S) -> &i32 in {place} {{\n    {body_}\n}}\n\n"
            z = f"fn @z(_o: &@S) -> &i32 in {wide.replace('o.', '_o.').replace('o%', '_o%')} {{\n    panic!(\"none\")\n}}\n\n"
            z += "fn @n(_o: &@S) -> usize {\n    return 1\n}\n\n"
            make = made.format(v="s_[..]")
            by, head = "@by(&o_)", decl + f + z
            mine = place.replace("o", "self", 1)
            if how in LESS:
                more, pre, call = LESS[how]
                w, n = f"fn(o: &@S) -> &i32 in {wide}", f"fn(o: &@S) -> &i32 in {place}"
                pre = indent(literal(pre.format(w=w, n=n).replace("o.len()", "@n(o)"))).replace("\n", "\n    ")
                head += more.format(w=w, n=n)
                head += f"fn @by(f: {w}, o: &@S) -> &i32 in {wide} {{\n    let _ = f\n    {pre}\n    return {call}(o)\n}}\n\n" if call != "f" \
                    else f"fn @by(f: {w}, o: &@S) -> &i32 in {wide} {{\n    return f(o)\n}}\n\n"
                by = "@by(@f, &o_)" if call == "f" else "@by(@z, &o_)"
            elif how == "generic":
                head += "fn @by<view T>(f: fn(o: &T) -> &i32 in o%*, o: &T) -> &i32 in o%* {\n    return f(o)\n}\n\n"
                by = "@by(@f, &o_)"
            elif how == "base":
                # A `by` of the base, and the struct's own part lent by what is derived of it.
                head = decl.replace(" {\n", " {\n    pub virtual fn lend(&self) -> &i32 in self%* {\n        panic!(\"none\")\n    }\n\n", 1) \
                    if kind in ("plain", "view") else None
                if head is None:
                    continue
                inner = body_.replace("o.", "self.")
                head += f"{of}struct @D : @S {{\n    pub override fn lend(&self) -> &i32 in {mine} {{\n        {inner}\n    }}\n}}\n\n"
                head += "fn @by(o: &@S) -> &i32 in o%* {\n    return o.lend()\n}\n\n"
                make = make.replace("@S{", "@D{", 1)
            else:
                head += "trait @T {\n    fn lend(&self) -> &i32 in self%*\n}\n\n"
                head += f"impl @T for @S {{\n    fn lend(&self) -> &i32 in {mine} {{\n        return @f(&self)\n    }}\n}}\n\n"
                o = {"trait": "<view T: @T>(o: &T)", "moved": "<view T: @T>(o: T)", "object": "(o: &@T)"}[how]
                head += f"fn @by{o} -> &i32 in o%* {{\n    return o.lend()\n}}\n\n"
                if how == "moved":
                    if end != "gone":
                        continue
                    by = "@by(o_)"
            main = "let s_ = List<i32>([1, 1])\n"
            if end == "gone":
                main += f"let mut q_: (&i32)? = &ONE\n{{\nlet o_ = {make}\nq_ = {by}\n}}\nlet t_ = List<i32>([9, 9])\n"
            else:
                main += f"let mut o_ = {make}\nlet q_ = {by}\n" + (change + "\n" if end == "changed" else "")
            main += f'println!("{{}}", {"q_ or &ONE" if end == "gone" else "q_"})' + ("\nlet _ = t_[0]" if end == "gone" else "")
            # A number that is written over is still there. `o.i%*` is in what `o.i` owns too, but an element of a list
            # of view structs stands for what it views, as `o` does. What is called by a trait may lend the struct's
            # own, and a caller then keeps the struct (T-1656).
            lent_ = lent and said != "part"
            here = end == "used" or part == "number" and end == "changed" and kind != "maybe"
            views = said == "any" or said == "part" and kind == "listed"
            good = lent_ and part != "under" or here and (kind == "plain" or not views or how in ("trait", "object"))
            name = f"lends_{'good' if good else 'may' if here or lent or part == 'under' else 'bad'}_{kind}_{part}_{way}_{end}"
            yield name, head + fn("@", main), "9\n" if here and end == "changed" else "1\n", not good


FAMILIES = {"lends": lends_cases, "rc": rc_cases, "view": view_cases, "kill": kill_cases, "given": given_cases, "leaves": leaves_cases,
            "chain": chain_cases}


def whole(cases):
    """One program of `cases`, each named apart, and a line before what each prints."""
    out, calls, kills = [PRELUDE, "\n", HELPERS], [], False
    for i, (name, text, *_) in enumerate(cases):
        out.append(text.replace("@", f"case_{i}_").replace("%", "@"))
        kills |= " kills NAMES" in text
        calls.append(f"    println!(\"= {name}\")\n    case_{i}_()\n")
    out.append("on start()" + (" kills NAMES" if kills else "") + " {\n" + "".join(calls) + "}\n")
    return "".join(out)


def environment(work):
    env = dict(os.environ)
    for k in ("DZ_CC", "DZ_CXX"):
        env.pop(k, None)
    env.update(ASAN_OPTIONS="detect_leaks=0:detect_stack_use_after_return=1", DZ_REGIONS="0", DZ_CACHE_DIR=str(work / "cache"),
               DZ_CFLAGS="-g -fsanitize=address,undefined -fno-sanitize-recover=undefined")
    clang = shutil.which("clang")
    if os.name == "nt" and clang:
        r = subprocess.run([clang, "--print-resource-dir"], capture_output=True, text=True)
        env["PATH"] = str(Path(r.stdout.strip()) / "lib/windows") + os.pathsep + env["PATH"]
    return env


def main():
    sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)
    a = argparse.ArgumentParser()
    a.add_argument("--only", default="", help="a family, or the start of the names")
    a.add_argument("--batch", type=int, default=40)
    a.add_argument("--jobs", type=int, default=4)
    a.add_argument("--no-run", action="store_true", help="only check")
    a.add_argument("--work", type=os.path.abspath, default="target/fuzz_closures")
    a.add_argument("--list", help="a file for what is said of each, to compare two compilers")
    o = a.parse_args()
    dz = os.path.abspath(os.environ.get("DZ", "target/debug/dz" + (".exe" if os.name == "nt" else "")))
    work = Path(o.work).resolve()
    env = environment(work)
    cases = [c for f in FAMILIES.values() for c in f() if c[0].startswith(o.only)]

    runs = itertools.count()
    work.mkdir(parents=True, exist_ok=True)

    def write(name, cases):
        path = work / (name + ".dz")
        path.write_bytes(whole(cases).encode())
        return path

    def check(cases):
        """Each case with the codes of its errors: those with one are taken out until none has."""
        out, left = [], cases
        while left:
            path = write(cases[0][0], left)
            text = path.read_text(encoding="utf-8").split("\n")
            r = subprocess.run([dz, "check", path], capture_output=True, text=True, encoding="utf-8", errors="replace")
            if r.returncode == 0:
                return out + [(c, []) for c in left]
            said = collections.defaultdict(set)
            for code, line in re.findall(r"^error\[(DZ\d+)\].*?:(\d+):\d+\n", r.stderr + r.stdout, re.M | re.S):
                # The case is the last one named by a declaration at or above the line.
                at = next((m for m in (re.search(r"case_(\d+)_", l) for l in text[int(line) - 1::-1]) if m), None)
                if at:
                    said[int(at[1])].add(code)
            if not said and len(left) > 1:
                half = len(left) // 2
                return out + check(left[:half]) + check(left[half:])
            if not said:
                return out + [(left[0], ["crash"])]
            out += [(left[i], sorted(codes)) for i, codes in said.items()]
            left = [c for i, c in enumerate(left) if i not in said]
        return out

    def run(batch):
        """The cases of `batch` that are wrong, each with why."""
        # A folder of its own each time: Windows takes one away a little after it is told to.
        name = f"run_{os.getpid()}_{next(runs)}"
        path = write(name, batch)
        build = work / name
        (build / "src").mkdir(parents=True)
        (build / "dazzle.toml").write_text('[module]\nname = "fuzz"\nsources = ["src/**/*.dz"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\noutput = "executable"\n')
        (build / "src/main.dz").write_bytes(path.read_bytes())
        path.unlink()
        r = subprocess.run([dz, "run", "--cc", "clang", build], capture_output=True, text=True,
                           encoding="utf-8", errors="replace", env=env)
        said = {p.split("\n", 1)[0]: p.split("\n", 1)[1] for p in r.stdout.replace("\r", "").split("= ")[1:]}
        wrong = [(n, f"printed {said.get(n)!r}") for n, _, want, _ in batch if want is not None and said.get(n) != want]
        if r.returncode == 0 and not wrong:
            shutil.rmtree(build, ignore_errors=True)
            return []
        if len(batch) == 1:
            why = re.findall(r"AddressSanitizer: \S+|runtime error: .*", r.stderr)
            return [(batch[0][0], why[0] if why else wrong[0][1] if wrong else "it fails\n" + r.stderr[-600:])]
        shutil.rmtree(build, ignore_errors=True)
        # Where it stopped is where it went wrong; the rest is still to be run.
        at = len(said) - 1 if r.returncode and said else None
        if at is None or wrong and wrong[0][0] != batch[at][0]:
            half = len(batch) // 2
            return run(batch[:half]) + run(batch[half:])
        rest = batch[at + 1:]
        return run([batch[at]]) + (run(rest) if rest else [])

    def groups(cases, n):
        return [cases[i:i + n] for i in range(0, len(cases), n)]

    with ThreadPoolExecutor(o.jobs) as pool:
        # What a function value may do is asked of the whole program, so each is one.
        alone = [c for c in cases if c[0].startswith(("rc_lent", "given"))]
        batches = groups([c for c in cases if c not in alone], o.batch) + [[c] for c in alone]
        results = [r for g in pool.map(check, batches) for r in g]
        taken = [c for c, codes in results if not codes]
        batches = groups([c for c in taken if c not in alone], o.batch) + [[c] for c in taken if c in alone]
        wrong = [] if o.no_run else [w for g in pool.map(run, batches) for w in g]
    ownership = {"DZ0410", "DZ0413", "DZ0414", "DZ0415", "DZ0416", "DZ0420", "DZ0421", "DZ0422", "DZ0436", "DZ0438",
                 "DZ0568", "DZ0573", "DZ0584", "DZ0572", "DZ0909"}
    counts = collections.defaultdict(collections.Counter)
    if o.list:
        said = sorted(f"{name} {' '.join(codes) or 'accepted'}\n" for (name, *_), codes in results)
        Path(o.list).write_text("".join(said), encoding="utf-8")
    for (name, _, _, may), codes in results:
        kind = "_".join(name.split("_")[:2]) if name.startswith(("view", "given", "chain", "lends")) else name.split("_")[0]
        counts[kind]["+".join(codes) or "accepted"] += 1
        # What lets a closure of a pass go is told beside what the pass does to what it is given.
        # Arms that say different things of a view struct's own disagree, as two types do.
        arms = name.startswith("lends_") and re.search("_(if|switch|array|or)_", name)
        if set(codes) - ownership - ({"DZ0501", "DZ0523"} if arms else set()) and not (
                name.startswith("leaves_bad") and "DZ0413" in codes):
            print("NOT A TEST", name, codes)
        elif codes and (not may or name.startswith(("view_good", "given_good", "chain_good", "lends_good"))):
            print("REFUSED", name, codes)
    bad = {name for name, _ in wrong}
    for (name, *_), codes in results:
        # Refused is what they are for; run and right is what they may be.
        if not codes and name not in bad and "_bad_" in name:
            print("RIGHT", name)
    for name, why in wrong:
        print("WRONG", name, why)
    for kind, c in counts.items():
        print(f"{kind}: {sum(c.values())} programs: {dict(c)}")
    print(f"{len(results)} programs, {len(taken)} accepted, {len(wrong)} of those wrong")
    sys.exit(1 if wrong else 0)


if __name__ == "__main__":
    main()
