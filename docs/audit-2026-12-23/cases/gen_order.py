"""Evaluation order and value differential: random expressions with side effects, against a model.
gen_order.py SEED COUNT [--cfg=tcc,clang0,gcc,cl] [--no-defaults]"""
import random, sys, re
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor

sys.argv_saved = sys.argv
import importlib.util
HERE = Path(__file__).resolve().parent
src = (HERE / "t.py").read_text(encoding="utf8").replace("\nmain()\n", "\n")
T = {"__file__": str(HERE / "t.py"), "__name__": "t"}
exec(compile(src, "t.py", "exec"), T)
T["CFG"]["clang0"] = (["--cc", "clang"], {"DZ_CFLAGS": "-Wall -Wextra"})

NODEF = "--no-defaults" in sys.argv

PRE = """
static OUT: Atomic<i32> = Atomic<i32>(0)

fn l(k: i32) -> i32 {
    print!("{} ", k)
    return k
}

fn bump(n: &mut i32, d: i32) -> i32 {
    n += d
    print!("b{} ", n)
    return n
}

fn rd(n: &i32, d: i32) -> i32 {
    return n * 3 + d
}

fn f3(a: i32, b: i32 = l(91), c: i32 = l(92)) -> i32 {
    return a * 3 + b * 5 + c * 7
}

fn vsum(xs: ..i32) -> i32 {
    let mut t = 1
    for x in xs {
        t = t * 3 + x
    }
    return t
}

struct S {
    pub a: i32 = l(81)
    pub b: i32 = 2
    pub c: i32 = l(83)
    pub fn sum(&self, k: i32 = l(84), m: i32 = l(85)) -> i32 {
        return a * 3 + b * 5 + c * 7 + k * 11 + m * 13
    }
    pub fn hit(&mut self, k: i32) -> i32 {
        a += k
        print!("h{} ", a)
        return a
    }
}

struct K {
    m_v: i32
    pub K(a: i32, b: i32 = l(71)) {
        m_v = a * 3 + b
    }
    pub fn add(&self, a: i32, b: i32 = l(72)) -> i32 {
        return m_v + a * 5 + b * 7
    }
}

union U {
    A { x: i32, y: i32 = l(61) }
    B { z: i32 }
    pub fn sum(&self) -> i32 {
        return switch self {
            case A(a) { a.x * 3 + a.y }
            case B(b) { b.z * 2 }
        }
    }
}

fn opt(a: i32) -> i32? {
    if a % 2 == 0 {
        return none
    }
    return a
}

fn fal(a: i32) !-> i32 {
    if a % 2 == 0 {
        return error("even {}", a)
    }
    return a
}

fn pair(a: i32, b: i32) -> (i32, i32) {
    return (a * 2, b * 3)
}

fn set(xs: &mut List<i32>, i: i32, v: i32) -> i32 {
    xs[(i & 3) as usize] = v
    print!("s{} ", v)
    return v
}

fn gen2<A: Clone, B: Clone>(a: A, b: B, f: fn(A, B) -> i32) -> i32 {
    return f(a, b)
}

fn cp(a: i32) -> i32 { return a }
fn cpp(a: S) -> S { return a }
fn cpys(a: [4]i32) -> [4]i32 { return a }

fn g2(a: i32, b: i32) -> i32 {
    return a * 2 - b
}

fn spread<..T>(f: fn(..T) -> i32, args: ..T) -> i32 {
    return f(..args)
}

fn three(a: i32, b: i32, c: i32) -> i32 {
    return a * 3 + b * 5 + c * 7
}
"""


def w(x):
    x &= 0xFFFFFFFF
    return x - (1 << 32) if x >> 31 else x


class M:
    def __init__(s, r):
        s.r = r
        s.n = 0

    # each gen returns (text, thunk(env) -> int)
    def lit(s):
        k = s.r.randint(1, 9)
        return str(k), lambda e: k

    def ex(s, d):
        r = s.r
        if d <= 0:
            c = r.randint(0, 5)
            if c <= 1:
                k = r.randint(1, 60)
                return f"l({k})", lambda e: (e.log(k), k)[1]
            if c == 2:
                return "n", lambda e: e.n
            if c == 3:
                return "p.a", lambda e: e.p[0]
            if c == 4:
                i = r.randint(0, 3)
                return f"xs[{i}]", lambda e: e.xs[i]
            return s.lit()
        k = r.choice(FORMS)
        return getattr(s, "x_" + k)(d - 1)

    def cp(s, x):
        if "--raw" in sys.argv:
            return x
        return f"{'cp' if x == 'n' else 'cp' + x}({x})"

    def arg(s, d):
        """an argument of a call: one with no call in it is wrapped in one, to step round the known
        faults (F7, F8) unless --raw"""
        a, f = s.ex(d)
        if "--raw" not in sys.argv and not re.search(r"\b(?!if\b|switch\b)[a-z]\w*!?\(", a) and not a.isdigit():
            a = f"cp({a})"
        return a, f

    def x_bump(s, d):
        a, fa = s.arg(d)
        if s.r.random() < 0.5:
            def g(e):
                v = fa(e)
                e.n = w(e.n + v); e.log(f"b{e.n}"); return e.n
            return f"bump(&mut n, {a})", g
        def g(e):
            v = fa(e)
            e.p[0] = w(e.p[0] + v); e.log(f"b{e.p[0]}"); return e.p[0]
        return f"bump(&mut p.a, {a})", g

    def x_hit(s, d):
        a, fa = s.arg(d)
        def g(e):
            v = fa(e)
            e.p[0] = w(e.p[0] + v); e.log(f"h{e.p[0]}"); return e.p[0]
        return f"p.hit({a})", g

    def x_rd(s, d):
        a, fa = s.arg(d)
        def g(e):
            v = fa(e)
            return w(e.n * 3 + v)
        return f"rd(&n, {a})", g

    def x_bin(s, d):
        a, fa = s.ex(d); b, fb = s.ex(d)
        o = s.r.choice(["+", "-", "*", "^^", "&", "|"])
        def g(e):
            x = fa(e); y = fb(e)
            return w({"+": x + y, "-": x - y, "*": x * y, "^^": x ^ y, "&": x & y, "|": x | y}[o])
        return f"({a} {o} {b})", g

    def args(s, d, names, defaults, must):
        """random positional prefix + named rest; returns text, evaluator -> dict"""
        r = s.r
        pos = r.randint(0, len(names))
        given = list(names[:pos])
        rest = [x for x in names[pos:]]
        named = [x for x in rest if x in must or NODEF or r.random() < 0.6]
        r.shuffle(named)
        parts = []; fs = []
        for x in given:
            t, f = s.arg(d); parts.append(t); fs.append((x, f))
        for x in named:
            t, f = s.arg(d); parts.append(f"{x}: {t}"); fs.append((x, f))
        left = [x for x in names if x not in given and x not in named]
        def g(e):
            v = {}
            for x, f in fs:
                v[x] = f(e)
            for x in left:
                k, lg = defaults[x]
                if lg:
                    e.log(k)
                v[x] = k
            return v
        return ", ".join(parts), g

    def x_f3(s, d):
        t, g = s.args(d, ["a", "b", "c"], {"b": (91, 1), "c": (92, 1)}, {"a"})
        def h(e):
            v = g(e); return w(v["a"] * 3 + v["b"] * 5 + v["c"] * 7)
        return f"f3({t})", h

    def x_vsum(s, d):
        k = s.r.randint(0, 3)
        xs = [s.arg(d) for _ in range(k)]
        def g(e):
            vs = [f(e) for _, f in xs]
            t = 1
            for v in vs:
                t = w(t * 3 + v)
            return t
        return f"vsum({', '.join(t for t, _ in xs)})", g

    def slit(s, d, names, defaults, must):
        r = s.r
        named = [x for x in names if x in must or r.random() < 0.6 or (NODEF)]
        r.shuffle(named)
        fs = [(x,) + s.ex(d) for x in named]
        left = [x for x in names if x not in named]
        def g(e):
            v = {}
            for x, _, f in fs:
                v[x] = f(e)
            for x in left:
                k, lg = defaults[x]
                if lg:
                    e.log(k)
                v[x] = k
            return v
        return ", ".join(f"{x}: {t}" for x, t, _ in fs), g

    def x_struct(s, d):
        t, g = s.slit(d, ["a", "b", "c"], {"a": (81, 1), "b": (2, 0), "c": (83, 1)}, set())
        t2, g2 = s.args(d, ["k", "m"], {"k": (84, 1), "m": (85, 1)}, set())
        def h(e):
            v = g(e); q = g2(e)
            return w(v["a"] * 3 + v["b"] * 5 + v["c"] * 7 + q["k"] * 11 + q["m"] * 13)
        return f"(S{{ {t} }}).sum({t2})", h

    def x_union(s, d):
        t, g = s.slit(d, ["x", "y"], {"y": (61, 1)}, {"x"})
        return f"(U::A{{ {t} }}).sum()", lambda e: (lambda v: w(v["x"] * 3 + v["y"]))(g(e))

    def x_ctor(s, d):
        t, g = s.args(d, ["a", "b"], {"b": (71, 1)}, {"a"})
        t2, g2 = s.args(d, ["a", "b"], {"b": (72, 1)}, {"a"})
        def h(e):
            v = g(e); q = g2(e)
            return w(v["a"] * 3 + v["b"] + q["a"] * 5 + q["b"] * 7)
        return f"K({t}).add({t2})", h

    def x_tuple(s, d):
        xs = [s.ex(d) for _ in range(3)]
        i = s.r.randint(0, 2)
        return f"({', '.join(t for t, _ in xs)}).{i}", lambda e: [f(e) for _, f in xs][i]

    def x_array(s, d):
        xs = [s.ex(d) for _ in range(4)]
        a, fa = s.ex(d)
        def g(e):
            vs = [f(e) for _, f in xs]
            return vs[fa(e) & 3]
        s.n += 1; return f"{{ let ar{s.n} = [{', '.join(t for t, _ in xs)}]; ar{s.n}[({a} & 3) as usize] }}", g

    def x_xs(s, d):
        a, fa = s.ex(d)
        return f"xs[({a} & 3) as usize]", lambda e: e.xs[fa(e) & 3]

    def x_ys(s, d):
        a, fa = s.ex(d)
        return f"ys[({a} & 3) as usize]", lambda e: e.ys[fa(e) & 3]

    def x_set(s, d):
        a, fa = s.arg(d); b, fb = s.arg(d)
        def g(e):
            i = fa(e) & 3; v = fb(e)
            e.xs[i] = v; e.log(f"s{v}"); return v
        return f"set(&mut xs, {a}, {b})", g

    def x_if(s, d):
        a, fa = s.ex(d); b, fb = s.ex(d); c, fc = s.ex(d); q, fq = s.ex(d)
        o = s.r.choice(["<", "==", ">=", "!="])
        def g(e):
            x = fa(e); y = fb(e)
            r = {"<": x < y, "==": x == y, ">=": x >= y, "!=": x != y}[o]
            return fc(e) if r else fq(e)
        return f"(if {a} {o} {b} {{ {c} }} else {{ {q} }})", g

    def x_logic(s, d):
        a, fa = s.ex(d); b, fb = s.ex(d); c, fc = s.ex(d)
        o = s.r.choice(["&&", "||"])
        def g(e):
            x = fa(e) > 3
            if o == "&&":
                r = x and (fb(e) > 5)
            else:
                r = x or (fb(e) > 5)
            return w(fc(e) + 1) if r else 4
        return f"(if ({a}) > 3 {o} ({b}) > 5 {{ {c} + 1 }} else {{ 4 }})", g

    def x_switch(s, d):
        a, fa = s.ex(d); b, fb = s.ex(d); c, fc = s.ex(d); q, fq = s.ex(d)
        def g(e):
            k = fa(e) & 3
            return fb(e) if k == 0 else fc(e) if k in (1, 2) else fq(e)
        return f"(switch {a} & 3 {{ case 0 {{ {b} }} case 1, 2 {{ {c} }} default {{ {q} }} }})", g

    def x_block(s, d):
        a, fa = s.ex(d); b, fb = s.ex(d)
        s.n += 1
        t = f"t{s.n}"
        def g(e):
            x = fa(e); return w(x * 2 + fb(e))
        return f"{{ let {t} = {a}; {t} * 2 + {b} }}", g

    def x_opt(s, d):
        a, fa = s.arg(d); b, fb = s.arg(d)
        fn = s.r.choice(["opt", "fal"])
        form = s.r.choice(["{}", "{{ {} }}"])
        def g(e):
            x = fa(e); return x if x % 2 else fb(e)
        return f"({fn}({a}) or {form.format(b)})", g

    def x_fmt(s, d):
        a, fa = s.arg(d); b, fb = s.arg(d)
        return f"(format!(\"{{}}{{}}\", {a}, {b}).byte_len() as i32)", lambda e: len(f"{fa(e)}{fb(e)}")

    def x_closure(s, d):
        a, fa = s.arg(d); b, fb = s.arg(d)
        return f"cl({a}, {b})", lambda e: (lambda x: w(x - 2 * fb(e) + e.n))(fa(e)) if False else s._cl(e, fa, fb)

    def _cl(s, e, fa, fb):
        x = fa(e); y = fb(e)
        return w(x - 2 * y + e.n)

    def x_spread(s, d):
        xs = [s.arg(d) for _ in range(3)]
        def g(e):
            a, b, c = [f(e) for _, f in xs]
            return w(a * 3 + b * 5 + c * 7)
        if s.r.random() < 0.5:
            return f"spread(three, {', '.join(t for t, _ in xs)})", g
        s.n += 1
        return f"{{ let q{s.n} = ({', '.join(t for t, _ in xs)}); three(..q{s.n}) }}", g

    def x_gen(s, d):
        a, fa = s.arg(d); b, fb = s.arg(d)
        def g(e):
            x = fa(e); return w(x * 2 - fb(e))
        return f"gen2({a}, {b}, g2)", g

    def x_pair(s, d):
        a, fa = s.arg(d); b, fb = s.arg(d)
        i = s.r.randint(0, 1)
        def g(e):
            x = fa(e); y = fb(e)
            return w([x * 2, y * 3][i])
        return f"pair({a}, {b}).{i}", g

    def x_neg(s, d):
        a, fa = s.ex(d)
        return f"(-{a})" if a[0] not in "-0123456789" else f"(0 - {a})", lambda e: w(-fa(e))

    def x_cast(s, d):
        a, fa = s.ex(d)
        return f"({a} as i64 as i32)", fa

    def x_ptup(s, d):
        a, fa = s.arg(d)
        def g(e):
            v = (e.n, fa(e), e.n)
            return w(v[0] * 3 + v[1] * 5 + v[2] * 7)
        return f"three({s.cp('n')}, {a}, {s.cp('n')})", g

    def x_pstruct(s, d):
        # a whole struct by value, then something that changes it
        a, fa = s.arg(d)
        def g(e):
            v = list(e.p); x = fa(e)
            return w(v[0] * 3 + v[1] * 5 + v[2] * 7 + x)
        return f"bys({s.cp('p')}, {a})", g

    def x_arrv(s, d):
        a, fa = s.arg(d)
        def g(e):
            v = list(e.ys); x = fa(e)
            return w(sum(v) + x)
        return f"bya({s.cp('ys')}, {a})", g

    def x_ysset(s, d):
        a, fa = s.arg(d); b, fb = s.arg(d)
        def g(e):
            i = fa(e) & 3
            v = fb(e)
            e.ys[i] = w(e.ys[i] + v); e.log(f"b{e.ys[i]}"); return e.ys[i]
        return f"bump(&mut ys[({a} & 3) as usize], {b})", g

    # statements
    def st(s, d, ind):
        r = s.r
        c = r.randint(0, 9)
        a, fa = s.ex(d)
        if c <= 2:
            def g(e):
                e.log("v" + str(fa(e)))
            return f"{ind}v({a})\n", g
        if c == 3:
            o = r.choice(["+", "-", "*"])
            def g(e):
                v = fa(e); e.n = w({"+": e.n + v, "-": e.n - v, "*": e.n * v}[o])
            return f"{ind}n {o}= {a}\n", g
        if c == 4:
            b, fb = s.ex(d)
            def g(e):
                v = fa(e); i = fb(e) & 3; e.xs[i] = v
            return f"{ind}xs[({b} & 3) as usize] = {a}\n", g
        if c == 5:
            b, fb = s.ex(d)
            def g(e):
                v = fa(e); i = fb(e) & 3; e.ys[i] = w(e.ys[i] + v)
            return f"{ind}ys[({b} & 3) as usize] += {a}\n", g
        if c == 6:
            def g(e):
                v = fa(e); e.p[0] = w(e.p[0] - v)
            return f"{ind}p.a -= {a}\n", g
        if c == 7:
            t, g0 = s.slit(d, ["a", "b", "c"], {"a": (81, 1), "b": (2, 0), "c": (83, 1)}, set())
            def g(e):
                v = g0(e); e.p = [v["a"], v["b"], v["c"]]
            return f"{ind}p = S{{ {t} }}\n", g
        if c == 8:
            xs = [s.ex(d) for _ in range(4)]
            def g(e):
                e.ys = [f(e) for _, f in xs]
            return f"{ind}ys = [{', '.join(t for t, _ in xs)}]\n", g
        def g(e):
            e.log("p" + str(e.n)); e.log("p" + str(w(fa(e)))) if False else None
            return None
        b, fb = s.ex(d)
        def g(e):
            x = fa(e); y = fb(e)
            e.log(f"[{x},{y}]")
        return f"{ind}print!(\"[{{}},{{}}] \", {a}, {b})\n", g


FORMS = [m[2:] for m in dir(M) if m.startswith("x_")]


class E:
    def __init__(s):
        s.n = 3; s.p = [1, 2, 3]; s.xs = [10, 20, 30, 40]; s.ys = [5, 6, 7, 8]; s.out = []

    def log(s, x):
        s.out.append(str(x))


NF = 14; DEPTH = 3; NST = 4
for x in sys.argv:
    if x.startswith('--nf='):
        NF = int(x[5:])
    if x.startswith('--depth='):
        DEPTH = int(x[8:])
    if x.startswith('--nst='):
        NST = int(x[6:])


def program(seed, nf=None):
    nf = nf or NF
    r = random.Random(seed)
    m = M(r)
    body = ["fn v(x: i32) {\n    print!(\"v{} \", x)\n}\n",
            "fn bys(s: S, x: i32) -> i32 {\n    return s.a * 3 + s.b * 5 + s.c * 7 + x\n}\n",
            "fn bya(s: [4]i32, x: i32) -> i32 {\n    return s[0] + s[1] + s[2] + s[3] + x\n}\n"]
    exp = []
    calls = []
    for i in range(nf):
        e = E()
        txt = f"fn case{i}() {{\n    let mut n = 3\n    let mut p = S{{ a: 1, b: 2, c: 3 }}\n    let mut xs = List<i32>()\n    for i in 1..5 {{\n        xs.push(i * 10)\n    }}\n    let mut ys = [5, 6, 7, 8]\n"
        sts = [m.st(r.randint(1, DEPTH), "    ") for _ in range(NST)]
        use_cl = any("cl(" in t for t, _ in sts)
        if use_cl:
            txt += "    let cl = fn(a: i32, b: i32) -> i32 { return a - 2 * b + n }\n"
        for t, _ in sts:
            txt += t
        txt += "    println!(\" ={} {} {} {} | {} {} {}\", n, p.a, xs[0] + xs[1] + xs[2] + xs[3], ys[0] - ys[1] + ys[2] - ys[3], p.b, p.c, ys[2])\n}\n"
        for _, g in sts:
            g(e)
        y = e.ys
        exp.append(" ".join(e.out) + (" " if e.out else "") + f" ={e.n} {e.p[0]} {w(sum(e.xs))} {w(y[0]-y[1]+y[2]-y[3])} | {e.p[1]} {e.p[2]} {y[2]}")
        body.append(txt)
        calls.append(f"    case{i}()\n")
    return PRE + "\n".join(body) + "\nfn main() {\n" + "".join(calls) + "}\n", exp


def brief(o):
    out = []
    ls = o.splitlines()
    for i, l in enumerate(ls):
        if re.match(r"error|warning: |panic|\S*: (error|fatal)", l) or " error:" in l:
            out.append(l[:200])
            for k in range(i + 1, min(i + 9, len(ls))):
                if "^" in ls[k]:
                    c = ls[k].index("^"); n = ls[k].count("^")
                    out.append("      " + ls[k - 1][max(0, c - 40): c + n + 40][:200] + "   -- " + ls[k][c + n:][:80])
                    break
        if len(out) > 8:
            break
    return "\n    ".join(out) or o[-300:]


def one(seed, cfgs):
    src, exp = program(seed)
    out = []
    root = HERE / "w" / "order" / str(seed)
    for c in cfgs:
        d = Path(str(root) + "_" + c)
        T["project"](d, src)
        a, env = T["CFG"][c]
        rc, o, err = T["run"]([str(T["DZ"]), "run", str(d)] + a, env, split=True)
        o2 = o if not rc else o + err
        cw = [l for l in err.splitlines() if re.search(r"warning: |warning C\d", l)]
        if cw:
            out.append((seed, c, "C WARNING", [], "\n".join(cw[:4])))
        got = o.splitlines()
        T["shutil"].rmtree(d / "build", ignore_errors=True)
        if got != exp or rc != 0:
            bad = [(i, a, b) for i, (a, b) in enumerate(zip(exp, got)) if a != b] if len(got) >= len(exp) or not rc else []
            out.append((seed, c, rc, [(i, a, b, re.search(r'fn case%d\(.*?\n}\n' % i, src, re.S).group(0)) for i, a, b in bad[:3]], brief(o2) if rc else ""))
        else:
            T["shutil"].rmtree(d, ignore_errors=True)
    return seed, out


if __name__ == "__main__":
    a = [x for x in sys.argv[1:] if not x.startswith("-")]
    cfgs = ["tcc", "clang0"]
    for x in sys.argv:
        if x.startswith("--cfg="):
            cfgs = x[6:].split(",")
    s0, n = int(a[0]), int(a[1])
    with ThreadPoolExecutor(5) as ex:
        for seed, bad in ex.map(lambda s: one(s, cfgs), range(s0, s0 + n)):
            if bad:
                for b in bad:
                    print("SEED", b[0], b[1], "exit", b[2])
                    for i, e, g, fsrc in b[3]:
                        print(f"  case{i}\n   want {e}\n   got  {g}")
                        print("     " + "\n     ".join(fsrc.splitlines()[8:-2]))
                    if b[4]:
                        print("   ", b[4])
            else:
                print("seed", seed, "ok")
            sys.stdout.flush()
