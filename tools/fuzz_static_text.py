#!/usr/bin/env python3
"""Text that dies, put where text that never does is promised (T-1519, T-1523).

Each case declares a place that holds a `const &str` inside a random type (an array, a tuple, an optional, a list,
a struct, one in another), takes it on through a few steps, each to a type that may have dropped the `const`
at any level (a reference, a slice, a copy, a call, a generic one, a closure, an arm), and through the last writes
text that is freed as the case ends. The place is then read as what it was declared to be, and kept.

What `dz check` refuses is taken out, and the rest is run: a promised text that says `DYING` is a hole, with no
sanitizer needed. Exits 1 if there is one, or if an accepted program does not build or run.

    python3 tools/fuzz_static_text.py DZ [--seed 1] [--count 2000] [--batch 100] [--jobs 6] [--work DIR]
"""
import argparse, collections, json, os, random, shutil, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TOML = '[module]\nname = "app"\nsources = ["src/**/*.dz"]\n\n[dependencies]\nstd = { open = true }\n'
HEAD = """view struct Hold<view T> {
    pub v: T
}

static KEPT: Mutex<List<const &str>> = Mutex<List<const &str>>(List<const &str>())

fn keep(t: const &str, n: i32) {
    KEPT.lock().get_mut().push(t)
    if t.starts_with("DYING") {
        println!("HOLE {}", n)
    }
}

fn put<view T>(at: &mut T, v: T) kills at sends v to at {
    at = v
}

fn same<view T>(t: T) -> T in t {
    return t
}

fn lent<view T>(t: &mut T) -> &mut T in t {
    return t
}

fn first<view T>(t: &mut []T) -> &mut T in t {
    return &mut t[0]
}

fn two<view T>(a: T, b: T) -> List<T> in (a, b) {
    let mut out = List<T>()
    out.push(a)
    out.push(b)
    return out
}

fn yes() -> bool {
    return KEPT.lock().get().len() < 1000000
}

"""
S = ("s", True)


def spell(t):
    k = t[0]
    if k == "s":
        return "const &str" if t[1] else "&str"
    if k == "ref":
        return "&mut " + spell(t[1])
    if k == "slice":
        return "&mut []" + spell(t[1])
    inner = spell(t[1])
    return {"arr": f"[2]{inner}", "tup": f"({inner}, i32)", "opt": f"({inner})?", "list": f"List<{inner}>",
            "hold": f"Hold<{inner}>"}[k]


def value(t, text):
    """An expression of the type, its text `text`."""
    k = t[0]
    if k in ("s", "opt"):
        return text if k == "s" else value(t[1], text)
    v = value(t[1], text)
    return {"arr": f"[{v}, {v}]", "tup": f"({v}, 7)", "list": f"two({v}, {v})",
            "hold": f"Hold<{spell(t[1])}>{{ v: {v} }}"}[k]


def weaken(t, r, chance):
    if t[0] == "s":
        return ("s", t[1] and r.random() >= chance)
    return (t[0], weaken(t[1], r, chance))


def pick(r, depth):
    t = S
    for _ in range(r.choice([0, 1, 1, 2, 2, 3][:depth + 3])):
        t = (r.choice(["arr", "tup", "list", "hold", "arr"] + ["opt"] * (t[0] != "opt")), t)
    return t


class Case:
    def __init__(self, seed, n):
        self.r = random.Random(f"{seed}:{n}")
        self.n, self.lines, self.names = n, [], 0
        r = self.r
        self.chance = r.choice([0, 0.15, 0.3, 0.6])
        t = pick(r, 2)
        self.add('let dying = String("DYING, a text long enough to be on the heap")')
        self.add(f"let mut p: {spell(t)} = {value(t, chr(34) + 'orc' + chr(34))}")
        self.add(f"let mut p2: {spell(t)} = {value(t, chr(34) + 'elf' + chr(34))}")
        at, now = "p", t
        self.open = 0
        for _ in range(r.choice([1, 1, 2, 2, 3])):
            at, now = self.step(at, now)
        self.write(at, now)
        while self.open:
            self.open -= 1
            self.add("}")
        for name in ("p", "p2"):
            self.read(name, t)

    def add(self, line):
        self.lines.append("    " + line)

    def name(self):
        self.names += 1
        return f"x{self.names}"

    def step(self, at, now):
        r, x = self.r, self.name()
        k = now[0]
        weak = lambda t: weaken(t, r, self.chance)
        ways = ["ref", "ref", "copy", "lent", "same", "arm", "closure"]
        if k in ("arr", "list"):
            ways += ["slice", "slice", "elem", "elem", "first"]
        if k == "slice":
            ways += ["elem", "elem", "first"]
        if k in ("tup", "hold", "opt"):
            ways += ["into", "into", "into"]
        if k == "ref":
            ways = ["copy", "same", "arm", "closure", "through", "through", "through"]
        way = r.choice(ways)
        if way == "through":
            return at, now[1]
        if way in ("ref", "lent"):
            want = ("ref", weak(now))
            f = f"&mut {at}" if way == "ref" else f"lent(&mut {at})"
        elif way == "copy":
            want, f = weak(now), at
        elif way == "same":
            want, f = weak(now), f"same({at})"
        elif way == "arm":
            other = "p2" if at == "p" else at
            want = ("ref", weak(now)) if k != "ref" else weak(now)
            f = f"if yes() {{ &mut {at} }} else {{ &mut {other} }}" if k != "ref" else f"if yes() {{ {at} }} else {{ {at} }}"
        elif way == "closure":
            given = weak(now) if k == "ref" else ("ref", weak(now))
            want = weak(given)
            f = f"fn(a: {spell(given)}) -> {spell(want)} {{ return a }}"
            self.add(f"let g{x} = {f}")
            f = f"g{x}({at if k == 'ref' else '&mut ' + at})"
        elif way == "slice":
            want, f = ("slice", weak(now[1])), r.choice([f"&mut {at}[..]", f"&mut {at}", f"{at}[..]"])
        elif way == "first":
            want, f = ("ref", weak(now[1])), f"first(&mut {at}[..])"
        elif way == "elem":
            want, f = ("ref", weak(now[1])), f"&mut {at}[0]"
        elif k == "opt":
            self.add(f"if let {x} = &mut {at} {{")
            self.open += 1
            return x, now[1]
        else:
            want, f = ("ref", weak(now[1])), f"&mut {at}{'.0' if k == 'tup' else '.v'}"
        # With no type written, what is worked out is what the next step starts from: told as the wanted one.
        said = "" if r.random() < 0.3 else f": {spell(want)}"
        self.add(f"let mut {x}{said} = {f}")
        return x, want

    def write(self, at, t):
        r, k = self.r, t[0]
        while k in ("ref", "arr", "slice", "list", "tup", "hold") and (k in ("ref", "slice") or r.random() < 0.7):
            at += {"ref": "", "tup": ".0", "hold": ".v"}.get(k, "[0]")
            t, k = t[1], t[1][0]
        new = value(t, "dying.as_str()")
        self.add(r.choice([f"{at} = {new}", f"put(&mut {at}, {new})"]))

    def read(self, at, t):
        shut = 0
        while t[0] != "s":
            if t[0] == "opt":
                x = self.name()
                self.add(f"if let {x} = {at} {{")
                shut, at = shut + 1, x
            else:
                at += {"tup": ".0", "hold": ".v"}.get(t[0], "[0]")
            t = t[1]
        self.add(f"keep({at}, {self.n})")
        for _ in range(shut):
            self.add("}")

    def text(self):
        return [f"fn case_{self.n}() {{"] + self.lines + ["}", ""]


def run(cmd, seconds):
    env = dict(os.environ, DZ_REGIONS="0")
    try:
        p = subprocess.run(cmd, capture_output=True, timeout=seconds, env=env)
        return p.returncode, p.stdout.decode("utf-8", "replace"), p.stderr.decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        return "timeout", "", ""


def batch(dz, work, seed, start, count):
    home = os.path.join(work, f"b{start}")
    shutil.rmtree(home, ignore_errors=True)
    os.makedirs(os.path.join(home, "src"))
    open(os.path.join(home, "dazzle.toml"), "w").write(TOML)
    cases = {n: Case(seed, n) for n in range(start, start + count)}
    why, bad, main = collections.Counter(), [], os.path.join(home, "src", "main.dz")
    for _ in range(12):
        lines, owner = HEAD.split("\n")[:-1], {}
        for n, c in cases.items():
            for line in c.text():
                lines.append(line)
                owner[len(lines)] = n
        lines += ["on start() {"] + [f"    case_{n}()" for n in cases] + ['    println!("end")', "}"]
        open(main, "w", newline="\n").write("\n".join(lines) + "\n")
        code, out, err = run([dz, "check", "--format=json", home], 100)
        wrong = {}
        try:
            told = json.loads(out)["diagnostics"]
        except ValueError:
            return why, 0, [f"{home}: dz check ended with {code}: {err[-300:]}"]
        for d in told:
            if d["severity"] == "error":
                if d["line"] not in owner:
                    return why, 0, [f"{home}: an error in no case: {d['code']} line {d['line']}"]
                wrong.setdefault(owner[d["line"]], d["code"])
        if not wrong:
            if code != 0:
                return why, 0, [f"{home}: dz check ended with {code}: {err[-300:]}"]
            break
        for n, c in wrong.items():
            why[c] += 1
            del cases[n]
    if not cases:
        return why, 0, bad
    code, out, err = run([dz, "run", home], 110)
    bad += [f"{home}: {line}\n" + "\n".join(cases[int(line.split()[1])].text())
            for line in sorted(set(out.splitlines())) if line.startswith("HOLE")]
    if code != 0 or not out.endswith("end\n") and not out.endswith("end\r\n"):
        bad.append(f"{home}: ended with {code}: {err[-500:]}")
    if not bad:
        shutil.rmtree(home, ignore_errors=True)
    return why, len(cases), bad


def main():
    a = argparse.ArgumentParser()
    a.add_argument("dz")
    a.add_argument("--seed", type=int, default=1)
    a.add_argument("--count", type=int, default=2000)
    a.add_argument("--batch", type=int, default=100)
    a.add_argument("--jobs", type=int, default=6)
    a.add_argument("--work", default=os.path.join(ROOT, "target", "fuzz_static_text"))
    o = a.parse_args()
    dz, work = os.path.abspath(o.dz), os.path.abspath(o.work)
    why, ran, bad = collections.Counter(), 0, []
    with ThreadPoolExecutor(o.jobs) as pool:
        starts = range(0, o.count, o.batch)
        for w, n, b in pool.map(lambda s: batch(dz, work, o.seed, s, min(o.batch, o.count - s)), starts):
            why, ran, bad = why + w, ran + n, bad + b
    for b in bad[:12]:
        print(b + "\n")
    print(f"seed {o.seed}: {o.count} cases, {ran} accepted and run, {len(bad)} wrong; refused: "
          + ", ".join(f"{c} {n}" for c, n in why.most_common()))
    sys.exit(1 if bad else 0)


main()
