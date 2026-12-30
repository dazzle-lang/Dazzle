#!/usr/bin/env python3
"""Every type where every other is wanted, in every place a value may change its type.

One function a case: a value of the type A put where a B is wanted, in a `let`, an argument, a result, a field, an
element, an `as` and more, and then read as a B. What `dz check` refuses is taken out, and the rest is built and run,
whose value has to read as it did before. The places are then compared: one that takes an A for a B where another that
takes a B refuses it is printed, since the rules are the same for all of them (spec §5.2, §9.1).

    python3 tools/fuzz_convert.py DZ [--deep] [--seed 1] [--count N] [--batch 4000] [--jobs 4] [--work DIR]

Plain, it asks every pair of the types one level deep, those of unlike bases in a `let` and an `as` alone. `--deep` takes pairs of types up to three deep at random, of one
base mostly, since no two others have much to do with each other.
"""
import argparse, collections, json, os, random, re, shutil, struct, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

ENV = dict(os.environ, NO_COLOR="1")
if os.environ.get("DZ_CC", "clang") in ("clang", "gcc"):
    ENV.update(DZ_CC=os.environ.get("DZ_CC", "clang"), DZ_CFLAGS="-Wall -Wextra " + ("-ferror-limit=0" if ENV.get("DZ_CC", "clang") == "clang" else ""))
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TOML = '[module]\nname = "app"\nsources = ["src/**/*.dz"]\n\n[dependencies]\nstd = { open = true }\n'
HEAD = """enum Kind : i32 {
    Zero = 0
    One = 1
}

struct Plain {
    pub v: i32 = 0
}

struct Low {
    pub v: i32 = 0
}

struct Mid : Low {
    pub w: u64 = 9
}

struct Virt {
    pub v: i32 = 0

    pub virtual fn get(&self) -> i32 {
        return v
    }
}

struct Over : Virt {
    pub w: u64 = 9

    override fn get(&self) -> i32 {
        return v
    }
}

struct Late : Low {
    pub w: u64 = 9

    pub virtual fn other(&self) -> i32 {
        return 5
    }
}

trait Say {
    fn said(&self) -> i32
}

impl Say for Plain {
    fn said(&self) -> i32 {
        return v
    }
}

impl Say for Over {
    fn said(&self) -> i32 {
        return v
    }
}

view struct Hold<view T> {
    pub v: T
}

fn two<view T>(a: T, b: T) -> List<T> in (a, b) {
    let mut out = List<T>()
    out.push(a)
    out.push(b)
    return out
}

fn yes(n: i32) -> bool {
    return n < 1000
}

"""
# A base type: how it is written, its two values, how one is read, and what is then printed.
SHOW = "println!('{n} {{}}', {x})".replace("'", chr(34))
FLOAT = "println!('{n} {{}}', ({x} * 4.0) as i64)".replace("'", chr(34))
FIELD = "println!('{n} {{}}', {x}.v)".replace("'", chr(34))
SAID = "println!('{n} {{}}', {x}.said())".replace("'", chr(34))
KIND = "println!('{n} {{}}', {x} as i32)".replace("'", chr(34))
TEXT = "println!('{n} {{}}', {x}.as_str())".replace("'", chr(34))
CTEXT = "println!('{n} {{}}', {x} as &str)".replace("'", chr(34))
RAW = "println!('{n} {{}}', unsafe {{ {x} as &str }})".replace("'", chr(34))
BASE = {
    "i32": ("i32", ["-70001", "12"], SHOW, ["-70001", "12"]),
    "i64": ("i64", ["5000000001", "-3"], SHOW, ["5000000001", "-3"]),
    "u8": ("u8", ["201", "4"], SHOW, ["201", "4"]),
    "u32": ("u32", ["4000000001", "4"], SHOW, ["4000000001", "4"]),
    "usize": ("usize", ["6000000007", "8"], SHOW, ["6000000007", "8"]),
    "f32": ("f32", ["1.5", "-2.25"], FLOAT, ["6", "-9"]),
    "f64": ("f64", ["1048577.25", "-2.5"], FLOAT, ["4194309", "-10"]),
    "bool": ("bool", ["true", "false"], SHOW, ["true", "false"]),
    "char": ("char", ["'Z'", "'q'"], SHOW, ["Z", "q"]),
    "kind": ("Kind", ["Kind::One", "Kind::Zero"], KIND, ["1", "0"]),
    "str": ("&str", ['{s}.as_str()[1..4]', '{s}.as_str()[4..6]'], SHOW, ["orc", "ab"]),
    "cstr0": ("const &str", ['"elf"', '"ox"'], SHOW, ["elf", "ox"]),
    "cs": ("&cstr", ['{s2}.as_cstr()', '{s3}.as_cstr()'], CTEXT, ["wolf", "bear"]),
    "ccs": ("const &cstr", ['"imp"', '"ant"'], CTEXT, ["imp", "ant"]),
    "rcs": ("^cstr", ['"wolf"', '"bear"'], RAW, ["wolf", "bear"]),
    "string": ("String", ['String("a longer text of its own, kept")', 'String("b")'], TEXT, ["a longer text of its own, kept", "b"]),
    "plain": ("Plain", ["Plain{{ v: 31 }}", "Plain{{ v: 32 }}"], FIELD, ["31", "32"]),
    "low": ("Low", ["Low{{ v: 41 }}", "Low{{ v: 42 }}"], FIELD, ["41", "42"]),
    "mid": ("Mid", ["Mid{{ v: 51 }}", "Mid{{ v: 52 }}"], FIELD, ["51", "52"]),
    "virt": ("Virt", ["Virt{{ v: 61 }}", "Virt{{ v: 62 }}"], FIELD, ["61", "62"]),
    "over": ("Over", ["Over{{ v: 71 }}", "Over{{ v: 72 }}"], FIELD, ["71", "72"]),
    "late": ("Late", ["Late{{ v: 81 }}", "Late{{ v: 82 }}"], FIELD, ["81", "82"]),
    "say": ("Say", None, SAID, None),
}
FAMILY = {b: f for f, bs in {"text": ["str", "cstr0", "string"], "ctext": ["cs", "ccs", "rcs", "cstr0"],
          "low": ["low", "mid", "late"], "virt": ["virt", "over", "say"], "say": ["plain", "say", "over"],
          "num": ["i32", "i64"]}.items() for b in bs}
WRAP = ["opt", "arr", "tup", "ref", "mut", "ptr", "pmut", "slice", "smut", "list", "box", "rc", "takes", "gives", "vgives", "ugives"]
BY = ("ref", "mut")


def fits(w, t):
    """Whether the type is one that can be written at all."""
    k = t[0]
    if t == ("say",):
        return w in ("ref", "mut", "ptr", "pmut", "box", "rc")
    if w in BY and (k in BY or k in ("slice", "smut", "str", "cstr0", "cs", "ccs", "rcs")):
        return False
    if w == "opt" and k in ("opt", "ptr", "pmut", "rcs", "box", "rc"):
        return False
    return not (w in ("ptr", "pmut", "box", "rc", "gives", "vgives", "ugives", "takes") and k in BY + ("slice", "smut", "str", "cs"))


def spell(t):
    if len(t) == 1:
        return BASE[t[0]][0]
    i = spell(t[1])
    return {"opt": f"({i})?", "arr": f"[2]{i}", "tup": f"({i}, i32)", "ref": f"&{i}", "mut": f"&mut {i}",
            "ptr": f"^{i}", "pmut": f"^mut {i}", "slice": f"&[]{i}", "smut": f"&mut []{i}", "list": f"List<{i}>",
            "box": f"Box<{i}>", "rc": f"Rc<{i}>", "takes": f"fn({i})", "gives": f"fn() -> {i}",
            "vgives": f"view fn() -> {i}", "ugives": f"unsafe fn() -> {i}"}[t[0]]


def views(t):
    return t[0] in ("ref", "mut", "slice", "smut", "str", "cs", "vgives") or len(t) > 1 and t[0] not in ("ptr", "pmut", "gives", "ugives", "takes") and views(t[1])


class Case:
    """The lines of one, and what each reading of it has to print."""

    def __init__(self, n, place, a, b):
        self.n, self.place, self.a, self.b = n, place, a, b
        self.lines, self.names, self.want = [], 0, []
        self.texts = False
        self.depth = 1

    def add(self, line):
        self.lines.append("    " * self.depth + line)

    def name(self):
        self.names += 1
        return f"x{self.names}"

    def value(self, t, i=0):
        """An expression of the type, and what reading it prints."""
        k = t[0]
        if len(t) == 1:
            text = BASE[k][1][i % 2]
            if "{s" in text and not self.texts:
                self.texts = True
                for x, v in (("_s", " orcab, and more text"), ("_s2", "wolf"), ("_s3", "bear")):
                    self.lines.insert(1, f'    let {x} = String("{v}")')
            text = text.format(s="_s", s2="_s2", s3="_s3")
            return text, [BASE[k][3][i % 2]]
        if k in ("gives", "vgives", "ugives"):
            had, self.lines, self.texts = (self.lines, self.texts), ["{"], False
            v, says = self.value(t[1], i)
            f = f"fn_{self.n}_{self.name()}"
            made, (self.lines, self.texts) = self.lines[1:], had
            self.outer.append([f"fn {f}() -> {spell(t[1])} {{"] + made + [f"    return {v}", "}", ""])
            return f, says
        if k == "takes":
            f = f"fn_{self.n}_{self.name()}"
            had, self.lines, self.texts, self.depth = (self.lines, self.texts, self.depth), ["{"], False, 1
            self.show(t[1], "a")
            made, (self.lines, self.texts, self.depth) = self.lines[1:], had
            self.outer.append([f"fn {f}(a: {spell(t[1])}) {{"] + made + ["}", ""])
            return f, [("takes", t[1])]
        if t[1] == ("say",):
            v, says = self.value(("over",) if self.b_is_over else ("plain",), i)
        else:
            v, says = self.value(t[1], i)
        if k == "opt":
            return v, says
        if k in ("arr", "slice", "smut", "list"):
            w, more = self.value(t[1], i + 1)
            if k == "arr":
                return f"[{v}, {w}]", says + more
            if k == "list":
                return f"two<{spell(t[1])}>({v}, {w})", says + more
            x = self.name()
            self.add(f"let mut {x}: [2]{spell(t[1])} = [{v}, {w}]")
            return ("&" if k == "slice" else "&mut ") + x + "[..]", says + more
        if k == "tup":
            return f"({v}, 7)", says + ["7"]
        if k in ("box", "rc"):
            of = spell(t[1]) if t[1] != ("say",) else ("Over" if self.b_is_over else "Plain")
            return f"{k.capitalize()}<{of}>({v})", says
        x = self.name()
        said = "" if t[1] == ("say",) else f": {spell(t[1])}"
        self.add(f"let mut {x}{said} = {v}")
        return ("&mut " if k in ("mut", "pmut") else "&") + x, says

    b_is_over = False

    def casts_read(self):
        a, b = self.a, self.b
        return (number(a) or a[0] in ("bool", "char", "kind")) and (number(b) or b[0] == "char")

    def show(self, t, x):
        k = t[0]
        if len(t) == 1:
            self.add(BASE[k][2].format(n=self.n, x=x))
        elif k in BY:
            self.show(t[1], x)
        elif k in ("ptr", "pmut"):
            y = self.name()
            self.add(f"let {y} = unsafe {{ {x} or panic!('null') }}".replace("'", chr(34)))
            self.show(t[1], y)
        elif k in ("arr", "slice", "smut", "list"):
            self.show(t[1], x + "[0]")
            self.show(t[1], x + "[1]")
        elif k == "tup":
            self.show(t[1], x + ".0")
            self.add(SHOW.format(n=self.n, x=x + ".1"))
        elif k == "opt":
            y = self.name()
            self.add(f"if let &{y} = {x} {{")
            self.depth += 1
            self.show(t[1], y)
            self.depth -= 1
            self.add("} else {")
            self.add(f'    println!("{self.n} none")')
            self.add("}")
        elif k in ("box", "rc"):
            y = self.name()
            self.add(f"if let &{y} = {x} {{")
            self.depth += 1
            self.show(t[1], y)
            self.depth -= 1
            self.add("}")
        elif k in ("gives", "vgives", "ugives"):
            y = self.name()
            self.add(f"let {y} = unsafe {{ {x}() }}" if k == "ugives" else f"let {y} = {x}()")
            self.show(t[1], y)
        else:
            v, _ = self.value(t[1], 1)
            self.add(f"{x}({v})")

    def said(self, says):
        # What reading them prints, a function that takes a value printing the one it is given.
        out = []
        for s in says:
            if isinstance(s, tuple):
                aside = Case(self.n, self.place, self.a, self.b)
                aside.lines, aside.outer, aside.b_is_over = ["{"], [], self.b_is_over
                out += self.said(aside.value(s[1], 1)[1])
            else:
                out.append(s)
        return out

    def text(self):
        self.outer = []
        a, b, n = spell(self.a), spell(self.b), self.n
        self.lines = [f"fn case_{n}() {{"]
        v, says = self.value(self.a)
        self.add(f"let mut a: {a} = {v}")
        p, at = self.place, "b"
        if p == "let":
            self.add(f"let b: {b} = a")
        elif p == "as":
            self.add(f"let b = unsafe {{ a as {b} }}")
            if not self.casts_read():
                # Only that it builds: what a pointer is cast to is not what is there.
                self.add("if yes(5000) {")
                self.show(self.b, "b")
                self.add("}")
                at = None
        elif p == "arg":
            self.add(f"take_{n}(a)")
            self.add("}")
            self.lines[-1] = "}"
            self.lines += ["", f"fn take_{n}(b: {b}) {{"]
        elif p == "ret":
            self.add(f"let b = give_{n}(a)")
            tie = " in a" if views(self.b) and views(self.a) else ""
            self.outer.append([f"fn give_{n}(a: {a}) -> {b}{tie} {{", "    return a", "}", ""])
        elif p == "field":
            self.add(f"let b = Hold<{b}>{{ v: a }}")
            at = "b.v"
        elif p == "assign":
            self.add(f"let mut b: ({b}, i32)? = none")
            self.add("b = (a, 7)")
            self.add("if let &c = b {")
            self.show(self.b, "c.0")
            self.add("}")
            at = None
        elif p == "push":
            self.add(f"let mut b = List<{b}>()")
            self.add("b.push(a)")
            at = "b[0]"
        elif p == "elem":
            self.add(f"let b: [1]{b} = [a]")
            at = "b[0]"
        elif p == "part":
            self.add(f"let b: ({b}, i32) = (a, 7)")
            at = "b.0"
        elif p == "some":
            self.add(f"let b: ({b})? = a")
            self.add("if let &c = b {")
            self.show(self.b, "c")
            self.add("}")
            at = None
        elif p == "arm":
            self.add(f"let b: {b} = if yes(3) {{ a }} else {{ panic!('no') }}".replace("'", chr(34)))
        elif p == "or":
            self.add(f"let o: ({a})? = a")
            self.add(f"let b: {b} = o or panic!('no')".replace("'", chr(34)))
        elif p == "closure":
            self.add(f"let f = fn(b: {b}) {{")
            self.depth += 1
            self.show(self.b, "b")
            self.depth -= 1
            self.add("}")
            self.add("f(a)")
            at = None
        if at:
            self.show(self.b, at)
        self.says = self.said(says)
        out = [l for f in self.outer for l in f]
        return out + self.lines + ["}", ""]


PLACES = ["let", "arg", "ret", "field", "assign", "push", "elem", "part", "some", "arm", "or", "closure"]


def run(cmd, seconds):
    try:
        p = subprocess.run(cmd, capture_output=True, timeout=seconds, env=ENV)
        return p.returncode, p.stdout.decode("utf-8", "replace"), p.stderr.decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        return "timeout", "", ""


def errors_of(err):
    keep = [l for l in err.splitlines() if l.strip()]
    at = next((i for i, l in enumerate(keep) if "error" in l), max(0, len(keep) - 15))
    return "\n".join(keep[at:at + 25])


def number(t):
    return len(t) == 1 and t[0] in ("i32", "i64", "u8", "u32", "usize", "f32", "f64")


def cast(a, b, v):
    """What `v`, a number of the type a as it was printed, prints as a b, or None where nothing here says."""
    if a[0] == "bool":
        x = int(v == "true")
    elif a[0] in ("f32", "f64"):
        x = int(v) / 4
    elif a[0] == "char":
        x = ord(v)
    else:
        x = int(v)
    if b[0] in ("f32", "f64"):
        x = float(x)
        return str(int((struct.unpack("f", struct.pack("f", x))[0] if b[0] == "f32" else x) * 4))
    if b[0] == "char":
        return chr(x)
    bits, signed = {"i32": (32, 1), "i64": (64, 1), "u8": (8, 0), "u32": (32, 0), "usize": (64, 0)}[b[0]]
    low, high = (-(1 << bits - 1), (1 << bits - 1) - 1) if signed else (0, (1 << bits) - 1)
    if isinstance(x, float):
        return str(max(low, min(high, int(x))))
    x &= (1 << bits) - 1
    return str(x - (1 << bits) if x > high else x)


def written(left):
    lines, owner = HEAD.split("\n")[:-1], {}
    for n, (c, text) in left.items():
        for line in text:
            lines.append(line)
            owner[len(lines)] = n
    return lines + ["on start() {"] + [f"    case_{n}()" for n in left] + ['    println!("end")', "}"], owner


def blame(err, owner, left):
    # Which cases the errors of the C compiler, or of `dz` as it makes the C, are in.
    out, last = {}, None
    for line in err.splitlines():
        told = re.match(r"error\[(DZ\d+)\]: (.*)", line)
        if told:
            last = " ".join(told.groups())
        at = re.search(r"main\.dz:(\d+)(?::\d+)?(?:: (?:fatal )?(error|warning): (.*))?", line)
        if at and owner.get(int(at[1])) in left:
            what = at[3] if at[2] else last
            if what:
                out.setdefault(owner[int(at[1])], re.sub(r"'[^']*'", "'..'", what))
    return out


def batch(dz, work, name, asked):
    home = os.path.join(work, name)
    shutil.rmtree(home, ignore_errors=True)
    os.makedirs(os.path.join(home, "src"))
    open(os.path.join(home, "dazzle.toml"), "w").write(TOML)
    cases, refused, bad = {}, {}, []
    for n, (place, a, b) in asked:
        c = Case(n, place, a, b)
        c.b_is_over = a[-1] == ("over",)
        cases[n] = (c, c.text())
    left, main = dict(cases), os.path.join(home, "src", "main.dz")
    for _ in range(15):
        lines, owner = written(left)
        open(main, "w", newline="\n", encoding="utf-8").write("\n".join(lines) + "\n")
        code, out, err = run([dz, "check", "--format=json", home], 200)
        try:
            told = json.loads(out)["diagnostics"]
        except ValueError:
            return {}, refused, [(None, "dz check", f"{home}: ended with {code}: {err[-500:]}")]
        errors = [d for d in told if d["severity"] == "error"]
        for d in errors:
            if d["line"] not in owner:
                return {}, refused, [(None, "an error in no case", f"{home}: {d['code']} line {d['line']}")]
            if refused.setdefault(owner[d["line"]], (d["code"], d["message"])):
                left.pop(owner[d["line"]], None)
        if not errors:
            break
    else:
        return {}, refused, [(None, "still refused after 15 rounds", home)]
    # A case the C is wrong for is set aside, and the rest is built again.
    for _ in range(60):
        if not left:
            break
        code, out, err = run([dz, "run", home], 400)
        said = collections.defaultdict(list)
        for line in out.splitlines():
            n, _, v = line.partition(" ")
            if n.isdigit():
                said[int(n)].append(v)
        if code == 0 and out.rstrip().endswith("end"):
            for n, (c, text) in left.items():
                want = c.says
                if c.place == "as":
                    want = [cast(c.a, c.b, want[0])] if c.casts_read() else []
                if said[n] != want:
                    bad.append((c, "reads as something else", f"said {said[n]}, not {want}"))
            break
        blamed = blame(err, owner, left)
        if not blamed and "crashed" in err and said:
            blamed = {list(said)[-1]: "crashes, in it or the one after"}
        if not blamed:
            return {}, refused, bad + [(None, "ended with %s" % code, f"{home}: {errors_of(err)}, after {out.splitlines()[-1:]}")]
        for n, what in blamed.items():
            bad.append((left.pop(n)[0], what, ""))
        lines, owner = written(left)
        open(main, "w", newline="\n", encoding="utf-8").write("\n".join(lines) + "\n")
    if not bad:
        shutil.rmtree(home, ignore_errors=True)
    return {n: True for n in left}, refused, bad


def grown(depth):
    types = [(b,) for b in BASE if b != "say"]
    last = [(b,) for b in BASE]
    for _ in range(depth):
        last = [(w, t) for t in last for w in WRAP if fits(w, t)]
        types += last
    return types


def base(t):
    return t[0] if len(t) == 1 else base(t[1])


def kin(t):
    return FAMILY.get(base(t), base(t))


def main():
    p = argparse.ArgumentParser()
    p.add_argument("dz")
    p.add_argument("--deep", action="store_true")
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--count", type=int, default=0)
    p.add_argument("--batch", type=int, default=4000)
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--show", type=int, default=12)
    p.add_argument("--own", action="store_true", help="say which types each place refuses a value of its own type for")
    p.add_argument("--work", default=os.path.join(ROOT, "target", "fuzz_convert"))
    o = p.parse_args()
    dz, work, r = os.path.abspath(o.dz), os.path.abspath(o.work), random.Random(o.seed)
    if o.deep:
        types = [t for t in grown(3) if len(t) > 1]
        like = collections.defaultdict(list)
        for t in types:
            like[kin(t)].append(t)
        pairs = set()
        while len(pairs) < (o.count or 3000):
            a = r.choice(types)
            b = r.choice(like[kin(a)])
            pairs.add((a, b if r.random() < 0.7 else near(r, a)))
        pairs = sorted(pairs)
    else:
        types = grown(1)
        pairs = [(a, b) for a in types for b in types]
        r.shuffle(pairs)
        pairs = pairs[: o.count] if o.count else pairs
    types = sorted({t for ab in pairs for t in ab})
    asked = [(q, a, b) for a, b in pairs for q in (PLACES + ["as"] if kin(a) == kin(b) else ["let", "as"])] + [(q, t, t) for t in types for q in PLACES]
    asked = list(enumerate(dict.fromkeys(asked), 1))
    r.shuffle(asked)
    parts = [asked[i:i + o.batch] for i in range(0, len(asked), o.batch)]
    took, refused, bad = {}, {}, []
    with ThreadPoolExecutor(o.jobs) as pool:
        for t, f, b in pool.map(lambda i: batch(dz, work, f"c{i}", parts[i]), range(len(parts))):
            took.update(t)
            refused.update(f)
            bad += b
    by = {ask: n for n, ask in asked}
    apart = collections.defaultdict(list)
    for a, b in pairs:
        if a == b or kin(a) != kin(b):
            continue
        # Only the places a B can be in at all, and an A.
        of = [q for q in PLACES if by[q, b, b] in took and by["let", a, a] in took]
        yes = [q for q in of if by[q, a, b] in took]
        if yes and len(yes) != len(of):
            no = [q for q in of if q not in yes]
            codes = sorted({refused[by[q, a, b]][0] for q in no if by[q, a, b] in refused})
            apart[(tuple(no) if len(no) <= len(yes) else ("only",) + tuple(yes)), tuple(codes)].append((a, b))
    by_what = collections.defaultdict(list)
    for c, what, more in bad:
        by_what[what].append((c, more))
    for what, which in sorted(by_what.items(), key=lambda x: -len(x[1])):
        print(f"WRONG, {len(which)}: {what}")
        for c, more in which[: o.show]:
            print(f"    {c.place}: {spell(c.a)} to {spell(c.b)} {more}" if c else "    " + more)
    for (no, codes), which in sorted(apart.items(), key=lambda x: -len(x[1])):
        print(f"{len(which)} pairs, {'' if no[0] == 'only' else 'refused in '}{' '.join(no)}, {' '.join(codes)}: "
              + "; ".join(f"{spell(a)} to {spell(b)}" for a, b in which[:6]))
    own = collections.Counter(q for q in PLACES for t in types if by[q, t, t] not in took)
    for q in PLACES if o.own else []:
        print(q + " refuses: " + "; ".join(f"{spell(t)} {refused.get(by[q, t, t], chr(63))[0]}" for t in types if by[q, t, t] not in took))
    print("types of their own refused in: " + ", ".join(f"{q} {n}" for q, n in own.items()))
    print(f"seed {o.seed}: {len(types)} types, {len(pairs)} pairs, {len(asked)} cases, {len(took)} accepted and run, "
          f"{len(bad)} wrong, {sum(map(len, apart.values()))} pairs the places do not agree on")
    sys.exit(1 if bad else 0)


def near(r, t):
    """A type one change away from it."""
    if len(t) == 1:
        kin = [b for b in BASE if FAMILY.get(b, b) == FAMILY.get(t[0], t[0])]
        return (r.choice(kin),)
    if r.random() < 0.5:
        for _ in range(20):
            i = near(r, t[1])
            if fits(t[0], i):
                return (t[0], i)
        return t
    if r.random() < 0.3 and t[1] != ("say",):
        return t[1]
    return next((w, t[1]) for w in r.sample(WRAP, len(WRAP)) if fits(w, t[1]))


if __name__ == "__main__":
    main()
