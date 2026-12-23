"""A view of a String deep in a nest of types, then the String or something round it ends.
gen_nest.py SEED COUNT [--notuple]: prints those that check clean though they must not."""
import random, re, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
HERE = Path(__file__).resolve().parent
NOTUP = "--notuple" in sys.argv


class G:
    def __init__(s, r):
        s.r = r; s.decl = []; s.n = 0

    def ty(s, d):
        """(type, constructor expression)"""
        r = s.r
        if d == 0:
            return "String", "big()", ("leaf",)
        k = r.choice(["st", "tup", "arr", "list", "opt", "box", "un", "map", "gen"])
        if NOTUP and k == "tup": k = "st"
        t, e, sh = s.ty(d - 1)
        s.n += 1; n = s.n
        if k == "st":
            s.decl.append(f"struct S{n} {{ pub a: {t}  pub b: i32 }}")
            return f"S{n}", f"S{n}{{ a: {e}, b: 1 }}", ("st", sh)
        if k == "gen":
            if not any("struct Ge<" in x for x in s.decl): s.decl.append("struct Ge<T> { pub g: T  pub b: i32 }")
            return f"Ge<{t}>", f"Ge<{t}>{{ g: {e}, b: 1 }}", ("gen", sh)
        if k == "tup": return f"({t}, i32)", f"({e}, 1)", ("tup", sh)
        if k == "arr": return f"[1]{t}", f"[{e}]", ("arr", sh)
        if k == "opt":
            if t.endswith("?") or t.startswith("Box<"): return t, e, sh
            return f"{t}?", e, ("opt", sh)
        if k == "box": return f"Box<{t}>", f"Box<{t}>({e})", ("box", sh)
        if k == "list":
            s.decl.append(f"fn li{n}() -> List<{t}> {{ let mut l = List<{t}>(); l.push({e}); return l }}")
            return f"List<{t}>", f"li{n}()", ("list", sh)
        if k == "map":
            s.decl.append(f"fn ma{n}() -> HashMap<i32, {t}> {{ let mut l = HashMap<i32, {t}>(); l.insert(1, {e}); return l }}")
            return f"HashMap<i32, {t}>", f"ma{n}()", ("map", sh)
        s.decl.append(f"union U{n} {{ A {{ a: {t} }} B {{}} }}")
        return f"U{n}", f"U{n}::A{{ a: {e} }}", ("un", sh)

    def walk(s, sh, path, ind, lines, places, tail):
        """opens what must be opened by a statement; calls tail at the leaf"""
        k = sh[0]
        p = "    " * ind
        if k == "leaf": return tail(path, lines, ind)
        s.n += 1; v = f"q{s.n}"
        nxt = {"st": ".a", "gen": ".g", "tup": ".0", "arr": "[0]", "list": "[0]"}.get(k)
        if nxt:
            places.append(path + nxt) if sh[1][0] != "leaf" else None
            return s.walk(sh[1], path + nxt, ind, lines, places, tail)
        places.append(None)
        if k in ("opt", "box"):
            lines.append(f"{p}if let &mut {v} = {path} {{")
        elif k == "map":
            lines.append(f"{p}if let &mut {v} = {path}.get_mut(&1) {{")
        else:
            lines.append(f"{p}switch {path} {{ case B {{}} case A(&mut {v}) {{")
            v += ".a"
        s.walk(sh[1], v, ind + 1, lines, places, tail)
        lines.append(p + ("}" if k != "un" else "} }"))


def program(seed):
    r = random.Random(seed); g = G(r)
    t, e, sh = g.ty(r.randint(1, 4))
    root = r.choice(["local", "ref", "self"])
    how = r.choice(["push", "take", "root", "replace", "fn", "clear"])
    lines = []
    name = {"local": "x", "ref": "x", "self": "x"}[root]
    def tail(path, lines, ind):
        p = "    " * ind
        lines.append(f"{p}let v = {path}.as_str()")
        lines.append(p + {"push": f"{path}.push_str(CS)", "take": f"eat(take(&mut {path}))", "root": f"{name} = {e}",
                          "replace": f"{path} = big()", "fn": f"grow(&mut {path})", "clear": f"{path} += CS"}[how])
        lines.append(f'{p}println!("{{}}", v)')
    g.walk(sh, name, 2 if root == "self" else 1, lines, [], tail)
    body = "\n".join(lines)
    s = 'const CS: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"\n'
    s += "fn big() -> String { let mut s = String(); for _ in 0..40 { s.push('b') }; return s }\nfn eat(s: String) { println!(\"{}\", s.byte_len()) }\n"
    s += "fn grow(s: &mut String) kills s { s.push_str(CS) }\n" + "\n".join(g.decl) + "\n"
    if root == "local": s += f"fn main() {{\n    let mut x: {t} = {e}\n{body}\n}}\n"
    elif root == "ref": s += f"fn f(x: &mut {t}) kills x {{\n{body}\n}}\nfn main() {{\n    let mut y: {t} = {e}\n    f(&mut y)\n}}\n"
    else: s += f"struct Se {{ pub x: {t} }}\nimpl Se {{\n    pub fn go(&mut self) kills self {{\n{body}\n    }}\n}}\nfn main() {{\n    let mut y = Se{{ x: {e} }}\n    y.go()\n}}\n"
    return s, (t, root, how)


def one(seed):
    s, info = program(seed)
    d = HERE / "w" / "nest" / str(seed)
    (d / "src").mkdir(parents=True, exist_ok=True)
    (d / "dazzle.toml").write_text((HERE / "p0" / "dazzle.toml").read_text())
    (d / "src" / "main.dz").write_text(s, encoding="utf8")
    try:
        o = subprocess.run([str(HERE / "bin" / "dz.exe"), "check", str(d)], capture_output=True, timeout=60)
    except subprocess.TimeoutExpired:
        return seed, info, "TIMEOUT", ""
    t = (o.stdout + o.stderr).decode("utf8", "replace")
    return seed, info, sorted(set(re.findall(r"error\[(DZ\d+)\]", t))), t


if __name__ == "__main__":
    a = [x for x in sys.argv[1:] if not x.startswith("-")]
    tie = {"DZ0413", "DZ0415", "DZ0407", "DZ0414", "DZ0436", "DZ0401"}
    n = {}
    with ThreadPoolExecutor(5) as ex:
        for seed, info, codes, t in ex.map(one, range(int(a[0]), int(a[0]) + int(a[1]))):
            if codes == "TIMEOUT": print(seed, "TIMEOUT"); continue
            k = "missed" if not codes else "caught" if set(codes) & tie else "other"
            n[k] = n.get(k, 0) + 1
            if k == "missed": print("MISSED", seed, *info)
            if k == "other": print("other", seed, *info, codes, re.search(r"error\[.*", t).group(0)[:120])
    print(n)
