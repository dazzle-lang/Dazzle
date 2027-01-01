#!/usr/bin/env python3
"""Random programs that move owned values about, checked against a Python model.

Each case is a function. It makes strings, lists, structs, optionals, boxes, tuples and
maps, moves them between scopes, loops, branches and calls, and prints what is left. The
model says what must be printed and how many `Loud` values must have been made and dropped.

    cargo build --release -p dz
    python3 tools/fuzz_place.py --count=40                 # ASan, regions on
    python3 tools/fuzz_place.py --count=40 --regions=0     # the same with everything on the heap
    python3 tools/fuzz_place.py --count=40 --mode=rel      # an optimised build, no sanitizer
    python3 tools/fuzz_place.py --seed=3011 --print=1      # one program, printed

Options: --seed, --count, --cases (functions in a program), --size (statements in one),
--mode=asan|ubsan|rel, --jobs, --lines (of output shown for a failure), --work (a folder).
--exits=1 adds `or return`, `or break` and `or continue` inside expressions (AUD-26).
--noleave=1 leaves out `take` and `pop`, which AUD-01 breaks.
--all=1 lifts two restrictions that step round known bugs: `take` on a tuple (AUD-15) and
writing an optional's payload whole through `if let &mut` (AUD-44). Use it once those are fixed.

A program that fails with regions and passes without them is a placement bug.
"""
import os, random, shutil, subprocess, sys, signal
from concurrent.futures import ThreadPoolExecutor

from options import options

EXE = ".exe" if os.name == "nt" else ""
ROOT = os.getcwd()          # run it from the repository's root
DZ = next((p for p in (os.environ.get("DZ", ""), ROOT + "/target/release/dz" + EXE, ROOT + "/target/debug/dz" + EXE) if p and os.path.exists(p)), "dz")
HERE = ROOT + "/target/fuzz_place"

PRELUDE = '''static MADE: Atomic<i64> = Atomic<i64>(0)
static GONE: Atomic<i64> = Atomic<i64>(0)

pub struct Loud {
    pub name: String
}

impl Drop for Loud {
    fn drop(&mut self) {
        if name.byte_len() != 0 {
            GONE.add(1)
        }
    }
}

impl Clone for Loud {
    fn clone(&mut self, other: &Self) {
        self.name = other.name.clone()
        if other.name.byte_len() != 0 {
            MADE.add(1)
        }
    }
}

pub struct Pack {
    pub name:  String
    pub items: List<String>
    pub d:     Loud
}

fn mk(id: i32, n: i32) -> String {
    let mut s = format!("s{}", id)
    for _i in 0..n {
        s.push_str("x")
    }
    return s
}

fn mkl(id: i32, k: i32, n: i32) -> List<String> {
    let mut xs = List<String>()
    for i in 0..k {
        xs.push(mk(id * 100 + i, n))
    }
    return xs
}

fn loud(id: i32, n: i32) -> Loud {
    MADE.add(1)
    return Loud{ name: mk(id, n) }
}

fn opt_S(i: i32, n: i32, c: i32) -> String? {
    if c % 2 != 0 {
        return none
    }
    return mk(i, n)
}

fn opt_L(i: i32, n: i32, c: i32) -> List<String>? {
    if c % 2 != 0 {
        return none
    }
    return mkl(i, 2, n)
}

fn opt_D(i: i32, n: i32, c: i32) -> Loud? {
    if c % 2 != 0 {
        return none
    }
    return loud(i, n)
}

fn yes(n: i32) -> bool {
    return n % 2 == 0
}

fn at(xs: &List<String>, i: usize) -> String {
    if i < xs.len() {
        return xs[i].clone()
    }
    return String("none")
}

fn show_S(t: const &str, s: &String) {
    println!("{} {}", t, s)
}

fn show_L(t: const &str, xs: &List<String>) {
    print!("{} [", t)
    for &x in xs {
        print!("{},", x)
    }
    println!("]")
}

fn show_LL(t: const &str, xs: &List<List<String>>) {
    print!("{} [", t)
    for &x in xs {
        print!("[")
        for &y in x {
            print!("{},", y)
        }
        print!("]")
    }
    println!("]")
}

fn show_D(t: const &str, d: &Loud) {
    println!("{} <{}>", t, d.name)
}

fn show_LD(t: const &str, xs: &List<Loud>) {
    print!("{} [", t)
    for &x in xs {
        print!("<{}>,", x.name)
    }
    println!("]")
}

fn show_P(t: const &str, p: &Pack) {
    print!("{} {} <{}> [", t, p.name, p.d.name)
    for &x in p.items {
        print!("{},", x)
    }
    println!("]")
}

fn show_O(t: const &str, o: &Pack?) {
    if let &p = o {
        show_P(t, p)
    } else {
        println!("{} none", t)
    }
}

fn show_B(t: const &str, o: &Box<Pack>) {
    if let &p = o {
        show_P(t, p)
    } else {
        println!("{} none", t)
    }
}

fn show_T(t: const &str, p: &(String, List<String>)) {
    print!("{} {} [", t, p.0)
    for &x in p.1 {
        print!("{},", x)
    }
    println!("]")
}

'''

TY = {
    "S": "String", "L": "List<String>", "LL": "List<List<String>>", "D": "Loud",
    "LD": "List<Loud>", "P": "Pack", "O": "Pack?", "B": "Box<Pack>",
    "T": "(String, List<String>)",
}
ALL = list(TY)
NOLEAVE = False
EXITS = False
EVERY = False


class Loud:
    __slots__ = ("name",)

    def __init__(self, name):
        self.name = name


class Pack:
    __slots__ = ("name", "items", "d")

    def __init__(self, name, items, d):
        self.name, self.items, self.d = name, items, d


def default(t):
    return {"S": lambda: "", "L": list, "LL": list, "D": lambda: Loud(""), "LD": list,
            "P": lambda: Pack("", [], Loud("")), "O": lambda: None, "B": lambda: None,
            "T": lambda: ["", []]}[t]()


class Brk(Exception):
    pass


class Cont(Exception):
    pass


class Ret(Exception):
    def __init__(self, v=None):
        self.v = v


class Cell:
    """A variable: one slot, so an alias is a (getter, setter) on it."""
    __slots__ = ("v",)

    def __init__(self, v):
        self.v = v


class Model:
    def __init__(self):
        self.made = 0
        self.out = []

    def clone(self, t, v):
        if t in ("S",):
            return v
        if t == "L":
            return list(v)
        if t == "LL":
            return [list(x) for x in v]
        if t == "D":
            if v.name:
                self.made += 1
            return Loud(v.name)
        if t == "LD":
            return [self.clone("D", x) for x in v]
        if t == "P":
            return Pack(v.name, list(v.items), self.clone("D", v.d))
        if t == "O":
            return None if v is None else self.clone("P", v)
        if t == "T":
            return [v[0], list(v[1])]
        raise KeyError(t)

    def mk(self, i, n):
        return "s%d" % i + "x" * max(n, 0)

    def show(self, t, tag, v):
        o = self.out
        lst = lambda xs: "[" + "".join(x + "," for x in xs) + "]"
        if t == "S":
            o.append("%s %s" % (tag, v))
        elif t == "L":
            o.append("%s %s" % (tag, lst(v)))
        elif t == "LL":
            o.append("%s [%s]" % (tag, "".join(lst(x) for x in v)))
        elif t == "D":
            o.append("%s <%s>" % (tag, v.name))
        elif t == "LD":
            o.append("%s [%s]" % (tag, "".join("<%s>," % x.name for x in v)))
        elif t == "P":
            o.append("%s %s <%s> %s" % (tag, v.name, v.d.name, lst(v.items)))
        elif t in ("O", "B"):
            if v is None:
                o.append("%s none" % tag)
            else:
                self.show("P", tag, v)
        elif t == "T":
            o.append("%s %s %s" % (tag, v[0], lst(v[1])))


# ---- expressions: (text, eval(env, model)) pairs are built as objects

class E:
    def __init__(self, text, run):
        self.text, self.run = text, run


class Path:
    """A place: its text, its type, and how to read and write it in the model."""
    def __init__(self, text, t, get, put, var):
        self.text, self.t, self.get, self.put, self.var = text, t, get, put, var


class Var:
    def __init__(self, name, t, depth, loop, ref=False, whole=True):
        self.name, self.t, self.depth, self.loop, self.ref = name, t, depth, loop, ref
        self.whole = whole
        self.dead = False      # moved out of, on some path


class Fn:
    def __init__(self, name, params, ret, body, kills=""):
        self.name, self.params, self.ret, self.body = name, params, ret, body


class Gen:
    def __init__(self, rng, helpers):
        self.r = rng
        self.n = 0
        self.id = 0
        self.scopes = []
        self.loops = 0
        self.helpers = helpers
        self.budget = 0
        self.in_ref = 0
        self.ints = []

    def fresh(self, p="v"):
        self.n += 1
        return "%s%d" % (p, self.n)

    def nid(self):
        self.id += 1
        return self.id

    # places usable now
    def vars(self):
        return [v for s in self.scopes for v in s if not v.dead]

    def paths(self, t):
        out = []
        for v in self.vars():
            if v.ref:
                # a reference to a Pack: reading it whole gives the value, writing it writes there
                def put(env, x, n=v.name):
                    o = env[n].v
                    o.name, o.items, o.d = x.name, x.items, x.d

                def get(env, n=v.name):
                    return env[n].v
                out += self.sub(v, v.name, v.t, get, put, t)
                continue
            out += self.sub(v, v.name, v.t, lambda env, n=v.name: env[n].v,
                            lambda env, x, n=v.name: setattr(env[n], "v", x), t)
        return out

    def sub(self, v, text, vt, get, put, t):
        out = []
        if vt == t:
            out.append(Path(text, t, get, put, v if text == v.name else None))
        if vt == "P":
            for f, ft in (("name", "S"), ("items", "L"), ("d", "D")):
                out += self.sub(v, text + "." + f, ft,
                                lambda env, g=get, f=f: getattr(g(env), f),
                                lambda env, x, g=get, f=f: setattr(g(env), f, x), t)
        if vt == "T":
            for i, ft in ((0, "S"), (1, "L")):
                out += self.sub(v, "%s.%d" % (text, i), ft,
                                lambda env, g=get, i=i: g(env)[i],
                                lambda env, x, g=get, i=i: g(env).__setitem__(i, x), t)
        return out

    def fresh_expr(self, t, d):
        r = self.r
        i, n = self.nid(), r.choice([0, 0, 3, 40, 40, 90])
        if t == "S":
            return E("mk(%d, %d)" % (i, n), lambda env, m: m.mk(i, n))
        if t == "L":
            k = r.randrange(4)
            return E("mkl(%d, %d, %d)" % (i, k, n),
                     lambda env, m: [m.mk(i * 100 + j, n) for j in range(k)])
        if t == "D":
            def run(env, m):
                m.made += 1
                return Loud(m.mk(i, n))
            return E("loud(%d, %d)" % (i, n), run)
        if t in ("LL", "LD"):
            return E("%s()" % TY[t], lambda env, m: [])
        if t == "P":
            a, b, c = self.expr("S", d + 1), self.expr("L", d + 1), self.expr("D", d + 1)
            return E("Pack{ name: %s, items: %s, d: %s }" % (a.text, b.text, c.text),
                     lambda env, m: Pack(a.run(env, m), b.run(env, m), c.run(env, m)))
        if t == "O":
            return self.expr("P", d + 1)
        if t == "B":
            a = self.expr("P", d + 1)
            return E("Box<Pack>(%s)" % a.text, a.run)
        if t == "T":
            a, b = self.expr("S", d + 1), self.expr("L", d + 1)
            return E("(%s, %s)" % (a.text, b.text),
                     lambda env, m: [a.run(env, m), b.run(env, m)])
        raise KeyError(t)

    def leaving(self, t):
        r = self.r
        i, n = self.nid(), r.choice([0, 3, 40, 90])
        c = r.randrange(6)
        at = None
        if self.ints and r.random() < 0.8:
            at = r.choice(self.ints)
        ct = "%s + %d" % (at, c) if at else "%d" % c
        ways = ["return"] + (["break", "continue"] * 2 if self.loops else [])
        w = r.choice(ways)
        back = None
        wt = w
        if w == "return" and self.ret:
            back = self.fresh_expr(self.ret, 9)
            wt = "return " + back.text

        def run(env, m):
            v = (env[at].v if at else 0) + c
            if v % 2 != 0:
                if w == "break":
                    raise Brk()
                if w == "continue":
                    raise Cont()
                raise Ret(back.run(env, m) if back else None)
            if t == "S":
                return m.mk(i, n)
            if t == "L":
                return [m.mk(i * 100 + j, n) for j in range(2)]
            m.made += 1
            return Loud(m.mk(i, n))
        return E("(opt_%s(%d, %d, %s) or %s)" % (t, i, n, ct, wt), run)

    def built(self, t, d):
        """A list a block builds and gives, one element of it perhaps in a loop (T-1574), or one
        written with its elements (T-1563)."""
        elem = {"L": "S", "LL": "L", "LD": "D"}[t]
        if self.r.random() < 0.4:
            es = [self.expr(elem, d + 1) for _ in range(self.r.randrange(1, 4))]
            made = "List([%s])" if self.r.random() < 0.7 else "List<" + TY[elem] + ">([%s])"
            return E(made % ", ".join(e.text for e in es), lambda env, m: [e.run(env, m) for e in es])
        name = self.fresh("b")
        lines, parts = ["let mut %s = List<%s>()" % (name, TY[elem])], []
        for _ in range(self.r.randrange(4)):
            if self.r.random() < 0.3:
                e, n = self.fresh_expr(elem, d + 1), self.r.randrange(3)
                lines.append("for _ in 0..%d { %s.push(%s) }" % (n, name, e.text))
                parts.append((e, n))
            else:
                e = self.expr(elem, d + 1)
                lines.append("%s.push(%s)" % (name, e.text))
                parts.append((e, 1))
        lines.append(name)

        def run(env, m):
            return [e.run(env, m) for e, n in parts for _ in range(n)]
        return E("{ %s }" % "\n".join(lines), run)

    def expr(self, t, d=0):
        r = self.r
        if EXITS and d > 0 and t in ("S", "L", "D") and r.random() < 0.10:
            return self.leaving(t)
        if t in ("L", "LL", "LD") and 0 < d < 3 and r.random() < 0.15:
            return self.built(t, d)
        if d > 3:
            if t in ("S", "L", "D", "LL", "LD"):
                return self.fresh_expr(t, d)
        k = r.random()
        ps = self.paths(t)
        if ps and k < 0.18 and t != "B":
            p = r.choice(ps)
            return E(p.text + ".clone()", lambda env, m: m.clone(t, p.get(env)))
        ps = [p for p in ps if EVERY or p.var is None or p.var.whole]
        if ps and k < 0.40 and (EVERY or t != "T") and not NOLEAVE:
            p = r.choice(ps)

            def run(env, m):
                v = p.get(env)
                if p.var is not None and p.var.ref:
                    v = Pack(v.name, v.items, v.d)
                p.put(env, default(t))
                return v
            tx = ("take(%s)" if p.var is not None and p.var.ref else "take(&mut %s)") % p.text
            return E(tx, run)
        if k < 0.62:
            # a move of a whole variable, only where no loop runs it twice
            vs = [v for v in self.vars() if v.t == t and not v.ref and v.loop == self.loops]
            if vs:
                v = r.choice(vs)
                v.dead = True
                return E(v.name, lambda env, m, n=v.name: env[n].v)
        if k < 0.72:
            hs = [h for h in self.helpers if h.ret == t]
            if hs and d < 3:
                h = r.choice(hs)
                args = []
                for pn, pt in h.params:
                    args.append(self.expr(pt, d + 1))
                c = r.randrange(6)
                return E("%s(%s)" % (h.name, ", ".join([a.text for a in args] + [str(c)])),
                         lambda env, m: call(h, [a.run(env, m) for a in args], c, m))
        if t == "S" and k < 0.80:
            ls = self.paths("L")
            if ls:
                p, i = r.choice(ls), r.randrange(3)
                tx = p.text if p.var is not None and p.var.ref else "&" + p.text
                return E("at(%s, %d)" % (tx, i),
                         lambda env, m: p.get(env)[i] if i < len(p.get(env)) else "none")
        lists = {"S": "L", "L": "LL", "D": "LD"}
        if t in lists and k < 0.88 and not NOLEAVE:
            ls = self.paths(lists[t])
            if ls:
                p = r.choice(ls)
                other = self.fresh_expr(t, d + 1)

                def run(env, m):
                    xs = p.get(env)
                    return xs.pop() if xs else other.run(env, m)
                return E("(%s.pop() or %s)" % (p.text, other.text), run)
        # Out of a value nothing holds: a list a call or a branch gives, a part of a struct made
        # for it (T-1575).
        if t in lists and k < 0.92 and d < 3 and not NOLEAVE:
            xs = self.expr(lists[t], d + 1)
            other = self.fresh_expr(t, d + 1)

            def run(env, m):
                got = xs.run(env, m)
                return got.pop() if got else other.run(env, m)
            return E("(%s.pop() or %s)" % (xs.text, other.text), run)
        parts = {"S": "name", "L": "items", "D": "d"}
        if t in parts and k < 0.95 and d < 3 and not NOLEAVE:
            whole = self.expr("P", d + 1)
            return E("%s.%s" % (whole.text, parts[t]),
                     lambda env, m: getattr(whole.run(env, m), parts[t]))
        if t == "P" and k < 0.88 and d < 3:
            c = r.randrange(6)
            live = [v for v in self.vars()]
            a = self.expr(t, d + 1)
            da = [v for v in live if v.dead]
            for v in da:
                v.dead = False
            b = self.expr(t, d + 1)
            for v in da:
                v.dead = True
            return E("(if yes(%d) { %s } else { %s })" % (c, a.text, b.text),
                     lambda env, m: a.run(env, m) if c % 2 == 0 else b.run(env, m))
        return self.fresh_expr(t, d)

    # ---- statements: lists of (text lines, run(env, m))

    def cond(self):
        r = self.r
        c = r.randrange(6)
        if self.ints and r.random() < 0.7:
            i = r.choice(self.ints)
            return "yes(%s + %d)" % (i, c), lambda env: (env[i].v + c) % 2 == 0
        return "yes(%d)" % c, lambda env: c % 2 == 0

    def block(self, n, ind):
        self.scopes.append([])
        out = []
        for _ in range(n):
            s = self.stmt(ind)
            if s is None:
                continue
            out.append(s)
            if s[2]:
                break
        self.scopes.pop()
        return out

    def stmt(self, ind):
        """(lines, run, ends) for one statement."""
        r, pad = self.r, "    " * ind
        self.budget -= 1
        k = r.random()
        if self.budget < 0:
            k = k * 0.55
        if k < 0.26:
            t = r.choice(ALL)
            e = self.expr(t)
            name = self.fresh()
            self.scopes[-1].append(Var(name, t, len(self.scopes), self.loops))

            def run(env, m):
                env[name] = Cell(e.run(env, m))
            return (["%slet mut %s: %s = %s" % (pad, name, TY[t], e.text)], run, False)
        if k < 0.42:
            t = r.choice(ALL)
            # what the value moves out of is settled before the place it goes to
            e = self.expr(t)
            ps = [p for p in self.paths(t) if EVERY or p.var is None or p.var.whole]
            if not ps:
                return None
            p = r.choice(ps)

            def run(env, m):
                p.put(env, e.run(env, m))
            return (["%s%s = %s" % (pad, p.text, e.text)], run, False)
        if k < 0.55:
            t, et = r.choice([("L", "S"), ("LL", "L"), ("LD", "D")])
            e = self.expr(et)
            ps = self.paths(t)
            if not ps:
                return None
            p = r.choice(ps)
            via = r.random() < 0.4
            tmp = self.fresh("t")

            def run(env, m):
                v = e.run(env, m)
                p.get(env).append(v)
            lines = ["%slet %s = %s" % (pad, tmp, e.text)]
            if via:
                amp = "" if p.var is not None and p.var.ref else "&mut "
                lines.append("%sadd_%s(%s%s, %s)" % (pad, t, amp, p.text, tmp))
            else:
                lines.append("%s%s.push(%s)" % (pad, p.text, tmp))
            return (lines, run, False)
        if k < 0.72:
            ct, cr = self.cond()
            before = [v for v in self.vars()]
            a = self.block(r.randrange(1, 4), ind + 1)
            da = [v for v in before if v.dead]
            for v in da:
                v.dead = False
            b = self.block(r.randrange(0, 3), ind + 1)
            db = [v for v in before if v.dead]
            # a branch that jumps away kills nothing after it
            enda, endb = bool(a and a[-1][2]), bool(b and b[-1][2])
            for v in da + db:
                v.dead = False
            if not enda:
                for v in da:
                    v.dead = True
            if not endb:
                for v in db:
                    v.dead = True
            lines = ["%sif %s {" % (pad, ct)] + body(a)
            if b:
                lines += ["%s} else {" % pad] + body(b)
            lines.append(pad + "}")

            def run(env, m):
                for s in (a if cr(env) else b):
                    s[1](env, m)
            return (lines, run, enda and endb and bool(b))
        if k < 0.86:
            i = self.fresh("i")
            n = r.randrange(0, 5)
            self.loops += 1
            self.ints.append(i)
            b = self.block(r.randrange(1, 5), ind + 1)
            self.ints.pop()
            self.loops -= 1

            def run(env, m):
                try:
                    for x in range(n):
                        env[i] = Cell(x)
                        try:
                            for s in b:
                                s[1](env, m)
                        except Cont:
                            pass
                except Brk:
                    pass
            return (["%sfor %s in 0..%d {" % (pad, i, n)] + body(b) + [pad + "}"], run, False)
        if k < 0.92:
            t = r.choice(["O", "B"])
            ps = [p for p in self.paths(t)]
            if not ps:
                return None
            p = r.choice(ps)
            a = self.fresh("p")
            # the value is reached through `a`, so its owner is out of reach meanwhile
            owner = [v for v in self.vars() if p.text == v.name or p.text.startswith(v.name + ".")]
            for v in owner:
                v.dead = True
            self.scopes.append([Var(a, "P", len(self.scopes), self.loops + 100, ref=True, whole=t == "B")])
            b = self.block(r.randrange(1, 4), ind + 1)
            self.scopes.pop()
            for v in owner:
                v.dead = False

            def run(env, m):
                v = p.get(env)
                if v is None:
                    return
                env[a] = Cell(v)

                class Through:
                    pass
                for s in b:
                    s[1](env, m)
            lines = ["%sif let &mut %s = %s {" % (pad, a, p.text)] + body(b) + [pad + "}"]
            return (lines, run, False)
        if k < 0.95 and self.loops:
            ct, cr = self.cond()
            w = r.choice(["break", "continue"])

            def run(env, m):
                raise Brk() if w == "break" else Cont()
            return (["%s%s" % (pad, w)], run, True)
        if k < 0.98:
            vs = self.vars()
            if not vs:
                return None
            v = r.choice(vs)
            return self.shown(v, pad)
        b = self.block(r.randrange(1, 4), ind + 1)

        def run(env, m):
            for s in b:
                s[1](env, m)
        return ([pad + "{"] + body(b) + [pad + "}"], run, bool(b and b[-1][2]))

    def shown(self, v, pad):
        amp = "" if v.ref else "&"
        t, n = v.t, v.name

        def run(env, m):
            m.show(t, n, env[n].v)
        return (['%sshow_%s("%s", %s%s)' % (pad, t, n, amp, n)], run, False)

    def function(self, name, size, params=(), ret=None):
        self.n, self.loops, self.scopes, self.ints = 0, 0, [[]], []
        self.ret = ret
        self.budget = size
        for pn, pt in params:
            self.scopes[0].append(Var(pn, pt, 0, 0))
        if ret:
            self.ints.append("c")
        out = []
        self.scopes.append([])
        for _ in range(size):
            s = self.stmt(1)
            if s is None:
                continue
            out.append(s)
            if s[2]:
                break
        if ret:
            e = self.expr(ret)

            def run(env, m):
                raise Ret(e.run(env, m))
            if not (out and out[-1][2]):
                out.append((["    return " + e.text], run, True))
        else:
            for v in self.vars():
                out.append(self.shown(v, "    "))
        return out


def body(ss):
    return [l for s in ss for l in s[0]]


def call(h, args, c, m):
    env = {n: Cell(a) for (n, _), a in zip(h.params, args)}
    env["c"] = Cell(c)
    try:
        for s in h.body:
            s[1](env, m)
    except Ret as x:
        return x.v
    raise AssertionError("no return")


ADDERS = '''fn add_L(xs: &mut List<String>, v: String) kills xs@items sends v to xs {
    xs.push(v)
}

fn add_LL(xs: &mut List<List<String>>, v: List<String>) kills xs@items sends v to xs {
    xs.push(v)
}

fn add_LD(xs: &mut List<Loud>, v: Loud) kills xs@items sends v to xs {
    xs.push(v)
}

'''


def program(seed, cases, size):
    rng = random.Random(seed)
    helpers, text = [], [PRELUDE, ADDERS]
    g = Gen(rng, helpers)
    for i in range(rng.randrange(2, 7)):
        params = [("a%d" % j, rng.choice(ALL)) for j in range(rng.randrange(1, 4))]
        ret = rng.choice(ALL)
        while True:
            b = g.function("h%d" % i, rng.randrange(1, 7), params, ret)
            if b and b[-1][2] and b[-1][0][0].lstrip().startswith("return"):
                break
        h = Fn("h%d" % i, params, ret, b)
        ps = ", ".join("mut %s: %s" % (n, TY[t]) for n, t in params)
        text.append("fn h%d(%s, c: i32) -> %s {\n%s\n}\n\n" % (i, ps, TY[ret], "\n".join(body(b))))
        helpers.append(h)
    want, mains = [], []
    m = Model()
    for i in range(cases):
        b = g.function("case%d" % i, size)
        text.append("fn case%d() {\n%s\n}\n\n" % (i, "\n".join(body(b))))
        mains.append("    println!(\"== %d\")\n    case%d()\n    println!(\"{} {}\", MADE.load(), GONE.load())" % (i, i))
        m.out.append("== %d" % i)
        env = {}
        try:
            for s in b:
                s[1](env, m)
        except Ret:
            pass
        m.out.append("%d %d" % (m.made, m.made))
    text.append("on start() {\n%s\n}\n" % "\n".join(mains))
    return "".join(text), m.out


TOML = '''[module]
name = "app"
version = "0.1.0"
sources = ["src/**/*.dz"]

[dependencies]
std = { open = true }
'''


def sh(cmd, env, t):
    p = subprocess.Popen(cmd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                         stderr=subprocess.STDOUT, start_new_session=True)
    try:
        raw, _ = p.communicate(timeout=t)
        return p.returncode, raw.decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        if os.name == "nt":
            subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True)
        else:
            os.killpg(p.pid, signal.SIGKILL)
        p.communicate()
        return "timeout", ""


def asan(env):
    """Set `env` to build and run under AddressSanitizer."""
    env["DZ_CFLAGS"] = "-fsanitize=address,undefined -fno-omit-frame-pointer -g"
    env["ASAN_OPTIONS"] = "detect_leaks=1"
    if os.name == "nt":
        # Leaks are not looked for on Windows, and the runtime is a DLL beside clang's libraries.
        env["ASAN_OPTIONS"] = "detect_leaks=0"
        r = subprocess.run(["clang", "--print-resource-dir"], capture_output=True, text=True)
        env["PATH"] = r.stdout.strip() + "/lib/windows" + os.pathsep + env["PATH"]


def one(seed, mode, cases, size, work):
    d = "%s/s%d_%s" % (work, seed, mode)
    os.makedirs(d + "/src", exist_ok=True)
    src, want = program(seed, cases, size)
    open(d + "/dazzle.toml", "w", encoding="utf-8", newline="\n").write(TOML)
    open(d + "/src/main.dz", "w", encoding="utf-8", newline="\n").write(src)
    env = dict(os.environ, DZ_CACHE_DIR=HERE + "/cache")
    sh([DZ, "fix", d], env, 120)
    code, out = sh([DZ, "check", d], env, 120)
    if code != 0:
        return seed, "refused", out
    args = [DZ, "run", d, "--cc", "clang"]
    if mode == "asan":
        asan(env)
    elif mode == "ubsan":
        env["DZ_CFLAGS"] = "-fsanitize=undefined -fno-sanitize-recover=all -g"
        args.append("--release")
    elif mode == "rel":
        args.append("--release")
    code, out = sh(args, env, 200)
    got = [l for l in out.splitlines() if l]
    if code != 0:
        return seed, "failed %s" % code, out
    # warnings go first; the program's own output starts at `== 0`
    if "== 0" in got:
        got = got[got.index("== 0"):]
    if got != want:
        for i, (a, b) in enumerate(zip(got + ["<end>"] * 9999, want + ["<end>"])):
            if a != b:
                return seed, "differs", "line %d\n got  %s\n want %s" % (i, a[:300], b[:300])
        return seed, "differs", "longer output"
    # A build is 8 MB: only a program that failed is kept.
    shutil.rmtree(d, ignore_errors=True)
    return seed, "ok", ""


def main():
    # What a program prints from memory it no longer has is no text.
    sys.stdout.reconfigure(errors="backslashreplace")
    global NOLEAVE, EXITS, EVERY
    opt = options("seed count cases size mode jobs work regions noleave exits all print lines")
    NOLEAVE = "noleave" in opt
    EXITS = "exits" in opt
    EVERY = "all" in opt
    if "regions" in opt:
        os.environ["DZ_REGIONS"] = opt["regions"]
    first, count = int(opt.get("seed", 1)), int(opt.get("count", 8))
    mode, jobs = opt.get("mode", "asan"), int(opt.get("jobs", 4))
    cases, size = int(opt.get("cases", 12)), int(opt.get("size", 14))
    work = opt.get("work", HERE + "/w")
    if "print" in opt:
        print(program(first, cases, size)[0])
        return
    tally = {}
    with ThreadPoolExecutor(jobs) as pool:
        for seed, what, out in pool.map(lambda s: one(s, mode, cases, size, work), range(first, first + count)):
            tally[what] = tally.get(what, 0) + 1
            if what != "ok":
                print("---- seed %d: %s" % (seed, what))
                print("\n".join(out.splitlines()[:int(opt.get("lines", 12))]))
    print(tally)


if __name__ == "__main__":
    main()
