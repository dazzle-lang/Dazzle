"""Numbers against a model: values behind variables, and the same as constants, folded.
gen_num.py SEED COUNT [--cfg=...]"""
import math, random, re, struct, sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
src = (HERE / "t.py").read_text(encoding="utf8").replace("\nmain()\n", "\n")
T = {"__file__": str(HERE / "t.py"), "__name__": "t"}
exec(compile(src, "t.py", "exec"), T)
T["CFG"]["clang0"] = (["--cc", "clang"], {"DZ_CFLAGS": "-Wall -Wextra -fsanitize=undefined -fno-sanitize-recover=undefined"})
INTS = {"i8": (8, 1), "i16": (16, 1), "i32": (32, 1), "i64": (64, 1), "u8": (8, 0), "u16": (16, 0), "u32": (32, 0), "u64": (64, 0)}


def rng(t):
    b, s = INTS[t]
    return (-(1 << (b - 1)), (1 << (b - 1)) - 1) if s else (0, (1 << b) - 1)


def wrap(t, v):
    b, s = INTS[t]
    v &= (1 << b) - 1
    return v - (1 << b) if s and v >> (b - 1) else v


def f32(x):
    try:
        return struct.unpack("f", struct.pack("f", x))[0]
    except OverflowError:
        return math.inf if x > 0 else -math.inf


def tdiv(a, b):
    q = abs(a) // abs(b)
    return q if (a < 0) == (b < 0) else -q


class G:
    def __init__(s, r):
        s.r = r; s.decl = []; s.n = 0

    def val(s, t):
        lo, hi = rng(t)
        c = s.r.randint(0, 5)
        if c == 0:
            return s.r.choice([lo, hi, lo + 1, hi - 1])
        if c <= 2:
            return s.r.randint(max(lo, -9), min(hi, 9))
        if c == 3:
            return wrap(t, 1 << s.r.randint(0, 63))
        return s.r.randint(lo, hi)

    def leaf(s, t):
        r = s.r
        if t == "bool":
            v = r.random() < 0.5
            s.n += 1; s.decl.append((f"b{s.n}", "bool", "true" if v else "false"))
            return f"b{s.n}", v
        if t in ("f32", "f64"):
            v = r.choice([0.0, 1.0, -1.5, 0.1, 3.75, 1e10, -1e20, 1e38, 7.0, -0.5, 255.0, 256.5, 2147483648.0, 1e-30])
            v2 = f32(v) if t == "f32" else v
            if r.random() < 0.3:
                return f"({v!r} as {t})" if v >= 0 else f"(({v!r}) as {t})", v2
            s.n += 1; s.decl.append((f"x{s.n}", t, repr(v)))
            return f"x{s.n}", v2
        v = s.val(t)
        if r.random() < 0.35 and not (v == rng(t)[0] and INTS[t][1]):
            return f"({v} as {t})", v
        s.n += 1; s.decl.append((f"v{s.n}", t, str(v)))
        return f"v{s.n}", v

    def ex(s, t, d):
        r = s.r
        if d == 0 or r.random() < 0.1:
            return s.leaf(t)
        if t == "bool":
            c = r.randint(0, 3)
            if c == 0:
                a, x = s.ex("bool", d - 1); b, y = s.ex("bool", d - 1)
                o = r.choice(["&&", "||", "==", "!="])
                return f"({a} {o} {b})", {"&&": x and y, "||": x or y, "==": x == y, "!=": x != y}[o]
            if c == 1:
                a, x = s.ex("bool", d - 1)
                return f"(!{a})", not x
            u = r.choice(list(INTS) + ["f32", "f64"])
            a, x = s.ex(u, d - 1); b, y = s.ex(u, d - 1)
            o = r.choice(["<", "<=", ">", ">=", "==", "!="])
            return f"({a} {o} {b})", {"<": x < y, "<=": x <= y, ">": x > y, ">=": x >= y, "==": x == y, "!=": x != y}[o]
        if t in ("f32", "f64"):
            c = r.randint(0, 5)
            fx = f32 if t == "f32" else (lambda q: q)
            if c <= 2:
                a, x = s.ex(t, d - 1); b, y = s.ex(t, d - 1)
                o = r.choice("+-*/%")
                try:
                    if o == "+": v = x + y
                    elif o == "-": v = x - y
                    elif o == "*": v = x * y
                    elif o == "/": v = x / y if y != 0 else (math.nan if x == 0 or x != x else math.copysign(math.inf, x) * math.copysign(1, y))
                    else: v = math.fmod(x, y) if y != 0 and not math.isinf(x) and x == x and y == y else math.nan
                except OverflowError:
                    v = math.inf
                return f"({a} {o} {b})", fx(v)
            if c == 3:
                a, x = s.ex(t, d - 1)
                return f"(-({a}))", -x
            u = r.choice(list(INTS) + ["f32", "f64"])
            a, x = s.ex(u, d - 1)
            if t == "f32" and u in ("i64", "u64", "i32", "u32"):
                return f"({a} as {t})", i2f32(x)
            return f"({a} as {t})", fx(float(x))
        c = r.randint(0, 13)
        b_, sg = INTS[t]
        if c <= 6:
            a, x = s.ex(t, d - 1); b, y = s.ex(t, d - 1)
            o = r.choice(["+", "-", "*", "/", "%", "&", "|", "^^"])
            if o in "/%" and y == 0:
                o = "+"
            if o in "/%" and re.match(r"^\(0 as", b):
                o = "+"
            v = {"+": lambda: x + y, "-": lambda: x - y, "*": lambda: x * y, "/": lambda: tdiv(x, y), "%": lambda: x - tdiv(x, y) * y,
                 "&": lambda: x & y, "|": lambda: x | y, "^^": lambda: x ^ y}[o]()
            return f"({a} {o} {b})", wrap(t, v)
        if c <= 8:
            a, x = s.ex(t, d - 1)
            u = t
            b, y = s.ex(u, d - 1)
            o = r.choice(["<<", ">>"])
            n = y & (b_ - 1)
            return f"({a} {o} {b})", wrap(t, x << n if o == "<<" else x >> n)
        if c == 9:
            a, x = s.ex(t, d - 1)
            if sg and r.random() < 0.5:
                return f"(-({a}))", wrap(t, -x)
            return f"(~({a}))", wrap(t, ~x)
        if c == 10:
            a, x = s.ex(t, d - 1); b, y = s.ex(t, d - 1); q, z = s.ex("bool", d - 1)
            return f"(if {q} {{ {a} }} else {{ {b} }})", x if z else y
        if c == 11:
            a, x = s.ex(t, d - 1); b, y = s.ex(t, d - 1)
            lo, hi = rng(t)
            m = r.choice(["saturating_add", "saturating_sub", "checked_add", "checked_sub", "min", "max", "checked_mul"])
            if m.startswith("sat"):
                v = {"add": x + y, "sub": x - y, "mul": x * y}[m[-3:]]
                return f"(({a}).{m}({b}))", max(lo, min(hi, v))
            if m.startswith("che"):
                v = {"add": x + y, "sub": x - y, "mul": x * y}[m[-3:]]
                return f"(({a}).{m}({b}) or {b})", v if lo <= v <= hi else y
            return f"(({a}).{m}({b}))", min(x, y) if m == "min" else max(x, y)
        u = r.choice(list(INTS) + ["f32", "f64"])
        a, x = s.ex(u, d - 1)
        if u[0] == "f":
            lo, hi = rng(t)
            v = 0 if x != x else (hi if x > hi else lo if x < lo else max(lo, min(hi, int(x)))) if not math.isinf(x) else (hi if x > 0 else lo)
            return f"({a} as {t})", v
        return f"({a} as {t})", wrap(t, x)


def i2f32(n):
    # correctly rounded integer to f32
    if n == 0: return 0.0
    s = -1 if n < 0 else 1; n = abs(n); b = n.bit_length()
    if b > 24:
        sh = b - 24; q = n >> sh; rem = n & ((1 << sh) - 1); half = 1 << (sh - 1)
        if rem > half or (rem == half and q & 1): q += 1
        n = q << sh
    return float(s * n)


def show(t, v):
    if t == "bool": return "true" if v else "false"
    if t in ("f32", "f64"):
        if v != v: return "nan"
        fmt = ">f" if t == "f32" else ">d"
        try: return str(int.from_bytes(struct.pack(fmt, v), "big"))
        except OverflowError: return "ovf"
    return str(v)


def program(seed, n=60):
    r = random.Random(seed)
    fs = []; exp = []; main = []
    for i in range(n):
        g = G(r)
        t = r.choice(list(INTS) + ["bool", "f32", "f64"])
        e, v = g.ex(t, r.randint(1, 4))
        ps = ", ".join(f"{a}: {b}" for a, b, _ in g.decl)
        out = f"bits(e)" if t in ("f32", "f64") else "e"
        pr = {"f32": "p32(e)", "f64": "p64(e)"}.get(t, 'println!("{}", e)')
        fs.append(f"fn f{i}({ps}) {{\n    let e: {t} = {e}\n    {pr}\n}}\n")
        fs.append(f"fn g{i}() {{\n" + "".join(f"    let {a}: {b} = {c}\n" for a, b, c in g.decl) + f"    let e: {t} = {e}\n    {pr}\n}}\n")
        main.append(f"    f{i}(" + ", ".join(c for _, _, c in g.decl) + f")\n    g{i}()\n")
        exp += [show(t, v)] * 2
    s = "fn p32(x: f32) { let p: ^f32 = &x; if x.is_nan() { println!(\"nan\") } else { println!(\"{}\", unsafe { (p as ^u32)^ }) } }\nfn p64(x: f64) { let p: ^f64 = &x; if x.is_nan() { println!(\"nan\") } else { println!(\"{}\", unsafe { (p as ^u64)^ }) } }\n"
    return s + "".join(fs) + "fn main() {\n" + "".join(main) + "}\n", exp


def one(seed, cfgs):
    s, exp = program(seed)
    out = []
    for c in cfgs:
        d = HERE / "w" / "num" / f"{seed}_{c}"
        T["project"](d, s)
        a, env = T["CFG"][c]
        rc, o = T["run"]([str(T["DZ"]), "run", str(d)] + a, env)
        lines = [l for l in o.replace("\r", "").splitlines()]
        got = lines[-len(exp):]
        T["shutil"].rmtree(d / "build", ignore_errors=True)
        w = [l for l in lines if re.search(r"warning: |warning C\d|error: |error C\d|runtime error|^error", l)]
        if rc or got != exp or w:
            bad = [(i // 2, "f" if i % 2 == 0 else "g", a, b) for i, (a, b) in enumerate(zip(exp, got)) if a != b] if not rc else []
            out.append((seed, c, rc, bad[:3], w[:3] or (o[-300:] if rc else ""), s))
        else:
            T["shutil"].rmtree(d, ignore_errors=True)
    return seed, out


if __name__ == "__main__":
    a = [x for x in sys.argv[1:] if not x.startswith("-")]
    cfgs = ["tcc", "clang0"]
    for x in sys.argv:
        if x.startswith("--cfg="): cfgs = x[6:].split(",")
    with ThreadPoolExecutor(5) as ex:
        for seed, bad in ex.map(lambda q: one(q, cfgs), range(int(a[0]), int(a[0]) + int(a[1]))):
            for sd, c, rc, b, w, s in bad:
                print("SEED", sd, c, "rc", rc, w)
                for i, k, e, g in b:
                    m = re.search(r"fn %s%d\(.*?\n}\n" % (k, i), s, re.S).group(0)
                    print(f"  want {e} got {g}\n    " + m[:700].replace("\n", "\n    "))
            if not bad: print("seed", seed, "ok")
            sys.stdout.flush()
