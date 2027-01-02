#!/usr/bin/env python3
"""A constant expression has the value the same expression has when the program runs (spec §5.1, §5.3, §7.4).

Random expressions of every number type, `bool` and `char`, worked out here by the rules of §5.1 and §10.6, and by a
program in every place one may be: a `const`, a `static`, an array's length, an enum's value, a `case`, a field's and a
parameter's default, a local, and with each number read from a local nobody knows the value of. All must agree.
A sum its type does not hold is refused, `DZ0942`, and stops a debug build (§5.1), so one is written to wrap.

    python3 tools/fuzz_constants.py DZ [--seed 1] [--count 20] [--each 60] [--jobs 6] [--work DIR]

`DZ_CC` picks the C compiler. A program that is refused, does not build or prints something else is left in DIR.
"""
import argparse, math, os, random, re, shutil, struct, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

INTS = {"i8": (8, 1), "i16": (16, 1), "i32": (32, 1), "i64": (64, 1), "isize": (64, 1),
        "u8": (8, 0), "u16": (16, 0), "u32": (32, 0), "u64": (64, 0), "usize": (64, 0)}
FLOATS = ("f32", "f64")
TOML = '[module]\nname = "app"\nsources = ["src/**/*.dz"]\n\n[dependencies]\nstd = { open = true }\n'


def wrap(t, n):
    bits, signed = INTS[t]
    n &= (1 << bits) - 1
    return n - (1 << bits) if signed and n >> (bits - 1) else n


def limits(t):
    bits, signed = INTS[t]
    return (-(1 << (bits - 1)), (1 << (bits - 1)) - 1) if signed else (0, (1 << bits) - 1)


def f32(x):
    try:
        return struct.unpack("<f", struct.pack("<f", x))[0]
    except OverflowError:
        return math.copysign(math.inf, x)


def to_float(t, n):
    """An integer as a float, rounded once: by way of an f64 it would be twice."""
    if t == "f64":
        return float(n)
    m, e = abs(n), 0
    while m >> 30:
        m, e = (m >> 1) | (m & 1), e + 1
    return math.copysign(f32(float(m)) * 2.0 ** e, n) if n else 0.0


def cast(v, a, b):
    if a == "char":
        v = ord(v)
    elif a == "bool":
        v = int(v)
    if a in FLOATS:
        if b in FLOATS:
            return f32(v) if b == "f32" else v
        lo, hi = limits(b)
        return 0 if math.isnan(v) else hi if v >= hi else lo if v <= lo else int(v)
    if b in FLOATS:
        return to_float(b, v)
    return chr(v) if b == "char" else wrap(b, v)


def arith(op, t, a, b):
    if t in INTS:
        if op in "/%":
            q = abs(a) // abs(b) * (1 if (a < 0) == (b < 0) else -1)
            return wrap(t, q if op == "/" else a - q * b)
        n = b % INTS[t][0] if op in ("<<", ">>") else 0
        return wrap(t, {"+": a + b, "-": a - b, "*": a * b, "&": a & b, "|": a | b, "^^": a ^ b, "<<": a << n, ">>": a >> n}[op])
    if op == "/":
        if b == 0 or math.isnan(a) or math.isnan(b):
            sign = math.copysign(1, a) * math.copysign(1, b)
            r = math.nan if a == 0 or math.isnan(a) or math.isnan(b) else sign * math.inf
        else:
            r = a / b
    elif op == "%":
        bad = math.isnan(a) or math.isnan(b) or math.isinf(a) or b == 0
        r = math.nan if bad else math.fmod(a, b)
    else:
        r = a + b if op == "+" else a - b if op == "-" else a * b
    return f32(r) if t == "f32" else r


def fits(op, t, a, b):
    if t not in INTS or op not in "+-*/":
        return True
    lo, hi = limits(t)
    n = a + b if op == "+" else a - b if op == "-" else a * b if op == "*" else abs(a) // abs(b) * (1 if (a < 0) == (b < 0) else -1)
    return lo <= n <= hi


def written(op, t, a, b, x, y, r):
    """`x op y`, whose values are `a` and `b`, or the method that wraps where that does not fit and now and then."""
    if op in "+-*" and t in INTS and (not fits(op, t, a, b) or r.random() < 0.1):
        return f"({x}).wrapping_{ {'+': 'add', '-': 'sub', '*': 'mul'}[op] }({y})"
    return f"({x}).wrapping_neg()" if not fits(op, t, a, b) else f"({x} {op} {y})"


class Gen:
    def __init__(self, r):
        self.r, self.known, self.locals, self.n = r, [], [], 0

    def literal(self, t):
        """A literal, its value, and how it is written where nothing is known: a local's name."""
        r = self.r
        if t in INTS:
            lo, hi = limits(t)
            k = r.random()
            if k < 0.12:
                v, s = (hi, f"{t}::MAX") if r.random() < 0.5 else (lo, f"{t}::MIN")
            else:
                v = r.choice([0, 1, 2, 3, 5, 7, 31, 63, 100, hi, hi - 1, r.randint(0, hi), r.randint(0, 255) & hi])
                s = r.choice([f"{v}{t}", f"{v:#x}{t}", f"{v:#b}{t}" if v < 4096 else f"{v}{t}"])
                if lo and r.random() < 0.4:
                    v, s = -v, f"(-{s})"
        elif t in FLOATS:
            v = r.choice([0.0, 1.0, 0.1, 1.5, 2.0, 3.0, 1e10, 1e-10, 16777217.0, 1e30, 255.5, r.uniform(0, 300), r.uniform(0, 1) * 10.0 ** r.randint(-30, 30)])
            s = f"{v!r}{t}".replace("e+", "e")
            v = f32(v) if t == "f32" else v
            if r.random() < 0.4:
                v, s = -v, f"(-{s})"
        elif t == "bool":
            v = r.random() < 0.5
            s = "true" if v else "false"
        else:
            v = r.choice("aZ09 ~é漢") if r.random() < 0.8 else "\U0001f600"
            s = f"'{v}'"
        name = f"v{self.n}"
        self.n += 1
        self.locals.append((name, t, s))
        return s, name, v

    def expr(self, t, depth):
        """(as a constant, as it is when the program runs, its value)"""
        r = self.r
        if depth <= 0 or r.random() < 0.1:
            same = [k for k in self.known if k[0] == t]
            if same and r.random() < 0.35:
                _, c, l, v = r.choice(same)
                return c, l, v
            return self.literal(t)
        k = r.random()
        if k < 0.12:
            c, w, v = self.expr("bool", depth - 1)
            a, b = self.expr(t, depth - 1), self.expr(t, depth - 1)
            return (f"(if {c} {{ {a[0]} }} else {{ {b[0]} }})", f"(if {w} {{ {a[1]} }} else {{ {b[1]} }})", (a if v else b)[2])
        if t == "char":
            c, w, v = self.expr("u8", depth - 1)
            return f"({c} as char)", f"({w} as char)", chr(v)
        if t == "bool":
            if k < 0.45:
                op = r.choice(["&&", "||", "==", "!="])
                a, b = self.expr(t, depth - 1), self.expr(t, depth - 1)
                v = {"&&": a[2] and b[2], "||": a[2] or b[2], "==": a[2] == b[2], "!=": a[2] != b[2]}[op]
            elif k < 0.55:
                a = self.expr(t, depth - 1)
                return f"(!{a[0]})", f"(!{a[1]})", not a[2]
            else:
                u = r.choice(list(INTS) + list(FLOATS) + ["char"])
                op = r.choice(["<", "<=", ">", ">=", "==", "!="])
                a, b = self.expr(u, depth - 1), self.expr(u, depth - 1)
                x, y = a[2], b[2]
                v = {"<": x < y, "<=": x <= y, ">": x > y, ">=": x >= y, "==": x == y, "!=": x != y}[op]
            return f"({a[0]} {op} {b[0]})", f"({a[1]} {op} {b[1]})", v
        if k < 0.38:
            u = r.choice(list(INTS) + list(FLOATS) + (["char", "bool"] if t in INTS else []))
            c, w, v = self.expr(u, depth - 1)
            return f"({c} as {t})", f"({w} as {t})", cast(v, u, t)
        if k < 0.48:
            c, w, v = self.expr(t, depth - 1)
            # `-31usize` is a number that does not fit, `DZ0502`, and not a negation that wraps.
            if t in INTS and (r.random() < 0.5 or c[0].isdigit() and not INTS[t][1]):
                return f"(~{c})", f"(~{w})", wrap(t, ~v)
            if t in INTS and not fits("-", t, 0, v):
                return f"({c}).wrapping_neg()", f"({w}).wrapping_neg()", wrap(t, -v)
            return f"(-{c})", f"(-{w})", -v
        op = r.choice(["+", "-", "*", "/", "%"] + (["&", "|", "^^", "<<", ">>"] if t in INTS else []))
        a = self.expr(t, depth - 1)
        b = self.expr(t, depth - 1)
        while op in "/%" and t in INTS and b[2] == 0:  # a constant zero is refused, `DZ0580`
            b = self.literal(t)
        seen = r.getstate()
        c = written(op, t, a[2], b[2], a[0], b[0], r)
        r.setstate(seen)  # the same way in both
        return c, written(op, t, a[2], b[2], a[1], b[1], r), arith(op, t, a[2], b[2])


def shown(t, v):
    if t in FLOATS:
        return "nan" if math.isnan(v) else str(struct.unpack("<I" if t == "f32" else "<Q", struct.pack("<f" if t == "f32" else "<d", v))[0])
    return {True: "true", False: "false"}[v] if t == "bool" else str(ord(v)) if t == "char" else str(v)


def said(t, e):
    if t in FLOATS:
        return f'if ({e}).is_nan() {{ println!("nan") }} else {{ println!("{{}}", ({e}).to_bits()) }}'
    return f'println!("{{}}", ({e}) as u32)' if t == "char" else f'println!("{{}}", {e})'


def program(seed, each):
    r = random.Random(seed)
    top, fns, want, calls = [], [], [], []
    g = Gen(r)
    for i in range(each):
        t = r.choice(list(INTS) * 2 + list(FLOATS) * 2 + ["bool", "char"])
        g.locals = []
        inner = [k for k in g.known]
        c, w, v = g.expr(t, r.randint(1, 4))
        # Known already: a `const` by its name, which where nothing is known is a call.
        top.append(f"const K{i}: {t} = {c}")
        top.append(f"static S{i}: {t} = K{i}")
        fns.append(f"fn plain{i}() -> {t} {{ return {c} }}")
        lets = "".join(f"    let {n}: {u} = same_{u}({s})\n" for n, u, s in g.locals)
        fns.append(f"fn run{i}() -> {t} {{\n{lets}    return {w}\n}}")
        fns.append(f"struct D{i} {{ pub v: {t} = {c} }}")
        fns.append(f"fn given{i}(v: {t} = {c}) -> {t} {{ return v }}")
        text = shown(t, v)
        places = [f"K{i}", f"S{i}", f"plain{i}()", f"run{i}()", f"D{i}{{}}.v", f"given{i}()"]
        if t in INTS:
            fns.append(f"enum E{i} : {t} {{ V = {c} }}")
            places.append(f"E{i}::V as {t}")
            n = cast(v, t, "usize") % 97
            fns.append(f"fn length{i}() -> usize {{\n    let a: [({c} as usize) % 97usize]u8\n    return a.len\n}}")
            calls.append(f'    println!("{{}}", length{i}())')
            want.append((f"length of {i}: {c}", str(n)))
        if t in INTS or t in ("char", "bool"):
            fns.append(f"fn picked{i}(v: {t}) -> i32 {{\n    switch v {{\n        case K{i} {{ return 1 }}\n        default {{ return 0 }}\n    }}\n}}")
            calls.append(f'    println!("{{}}", picked{i}(run{i}()))')
            want.append((f"case of {i}: {c}", "1"))
        for p in places:
            calls.append("    " + said(t, p))
            want.append((f"{p} {t} = {c}", text))
        if t in INTS or t in FLOATS:
            # `x op= y` where `x` is a local, a field, an element, a tuple's part and behind a reference.
            op = r.choice(["+", "-", "*", "/", "%"] + (["&", "|", "^^", "<<", ">>"] if t in INTS else []))
            g.locals = []
            b = g.expr(t, 1)
            while op in "/%" and t in INTS and b[2] == 0:
                g.locals = []
                b = g.literal(t)
            lets = "".join(f"    let {n}: {u} = same_{u}({s})\n" for n, u, s in g.locals)
            fns.append(f"struct B{i} {{ pub a: u8 = 1  pub v: {t} }}")
            # A sum that does not fit is written to wrap, where the one that does is `a op= b`.
            by = b[1]
            to = (lambda x, y: f"{x} {op}= {y}") if fits(op, t, v, b[2]) else (lambda x, y: f"{x} = " + written(op, t, v, b[2], x, y, r))
            fns.append(f"fn through{i}(x: &mut {t}, y: {t}) {{ {to('x', 'y')} }}")
            fns.append(f"fn changed{i}(n: usize) -> {t} {{\n{lets}    let mut a = run{i}()\n    let mut s = B{i}{{ v: a }}\n"
                       f"    let mut xs: [3]{t} = [a, a, a]\n    let mut p = (true, a)\n    let mut q = a\n    let i = n % 3\n"
                       f"    {to('a', by)}\n    {to('s.v', by)}\n    {to('xs[i]', by)}\n    {to('p.1', by)}\n    through{i}(&mut q, {by})\n"
                       f"    return if n == 0 {{ a }} else if n == 1 {{ s.v }} else if n == 2 {{ xs[2] }} else if n == 3 {{ p.1 }} else {{ q }}\n}}")
            for n in range(5):
                calls.append("    " + said(t, f"changed{i}({n})"))
                want.append((f"changed{i}({n}) {t}: {c} {op}= {b[1]}", shown(t, arith(op, t, v, b[2]))))
        g.known = inner + [(t, f"K{i}", f"run{i}()", v)]
    head = "".join(f"fn same_{t}(x: {t}) -> {t} {{ return x }}\n" for t in [*INTS, *FLOATS, "bool", "char"])
    # One function of all the calls would be long for some compilers.
    groups = [calls[k:k + 40] for k in range(0, len(calls), 40)]
    said_in = "".join(("#[main_thread]\n" if any(re.search(r"\bS\d", x) for x in c) else "") + f"fn say{k}() {{\n" + "\n".join(c) + "\n}\n" for k, c in enumerate(groups))
    main = "on start() {\n" + "".join(f"    say{k}()\n" for k in range(len(groups))) + "}\n"
    return "\n".join([head, *top, *fns, said_in, main]), want


def one(dz, work, seed, each):
    d = os.path.join(work, f"c{seed}")
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(os.path.join(d, "src"))
    text, want = program(seed, each)
    open(os.path.join(d, "dazzle.toml"), "w", encoding="utf-8").write(TOML)
    open(os.path.join(d, "src", "main.dz"), "w", encoding="utf-8", newline="\n").write(text)
    p = subprocess.run([dz, "run", d], capture_output=True, timeout=600, env=dict(os.environ, NO_COLOR="1"))
    got = p.stdout.decode("utf-8", "replace").splitlines()
    if p.returncode:
        err = [l for l in p.stderr.decode("utf-8", "replace").splitlines() if "error" in l or "panic" in l]
        return seed, [f"exit {p.returncode}: " + " / ".join(err[:4])[:700]]
    bad = [f"{w[0][:400]}: wants {w[1]}, got {g}" for w, g in zip(want, got) if w[1] != g]
    if len(got) != len(want):
        bad.append(f"{len(got)} lines of {len(want)}")
    if not bad:
        shutil.rmtree(d, ignore_errors=True)
    return seed, bad


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("dz")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--count", type=int, default=20)
    ap.add_argument("--each", type=int, default=60)
    ap.add_argument("--jobs", type=int, default=6)
    ap.add_argument("--work", default="fuzz_constants")
    a = ap.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    os.makedirs(a.work, exist_ok=True)
    wrong = 0
    with ThreadPoolExecutor(a.jobs) as ex:
        for seed, bad in ex.map(lambda s: one(a.dz, a.work, s, a.each), range(a.seed, a.seed + a.count)):
            wrong += bool(bad)
            for b in bad[:5]:
                print(f"seed {seed}: {b}")
    print(f"{a.count} programs, {wrong} wrong")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
