#!/usr/bin/env python3
"""Random loops that replace their locals whole, which have two regions used in turn (T-0398).

Each case is a function with a few locals declared outside its loops. Its statements replace
them, take parts out of them in every way there is, keep those in other locals and lists, move one
into another, and read all of it back. What a part was taken out of is replaced again and
again after, so a part left in a region that was emptied prints something else, or 0xDD under
memory tracking. There is no model: the same program with everything on the heap says what is right.

    cargo build --release -p dz
    python3 tools/fuzz_turn.py --count=20                       # by Cranelift, memory tracked
    python3 tools/fuzz_turn.py --count=20 --flags=--release     # by the C compiler, optimised
    python3 tools/fuzz_turn.py --seed=7 --print=1               # one program, printed

Options: --seed, --count, --cases (functions in a program), --size (statements in one), --jobs,
--flags (of `dz run`, with commas between), --work (a folder). `DZ` names another compiler. It ends by
saying how many values were built in two regions and how many the check kept from them: a run where either
is 0 tests nothing.
"""
import os
import random
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

from options import options

EXE = ".exe" if os.name == "nt" else ""
ROOT = os.getcwd()          # run it from the repository's root
DZ = os.environ.get("DZ") or ROOT + "/target/release/dz" + EXE
WORK = ROOT + "/target/fuzz_turn"

PRELUDE = '''struct Doc {
    pub title: String
    pub lines: List<String>
    pub extra: String? = none
}

fn text(i: i32) -> String {
    return format!("a name long enough for the heap {}", i)
}

fn lines(i: i32, n: i32) -> List<String> {
    let mut xs = List<String>()
    for k in 0..n {
        xs.push(text(i * 10 + k))
    }
    return xs
}

fn doc(i: i32) -> Doc {
    return Doc{ title: text(i), lines: lines(i, i % 4), extra: if i % 3 == 0 { none } else { text(i + 5) } }
}

fn maybe(i: i32) !-> Doc {
    if i % 3 == 1 {
        return error("no page {}, in a message long enough for the heap", i)
    }
    return doc(i)
}

fn last(d: &mut Doc) -> String in d@home kills d.lines {
    return d.lines.pop() or String()
}

fn grown(d: Doc, i: i32) -> Doc in d@home {
    let mut out = d
    out.lines.push(text(i))
    return out
}

fn show_text(at: i32, s: &String) {
    println!("{} {}", at, s)
}

fn show_lines(at: i32, xs: &List<String>) {
    print!("{} {}", at, xs.len())
    for &x in xs {
        print!(" {}", x)
    }
    println!("")
}

fn show_doc(at: i32, d: &Doc) {
    show_text(at, &d.title)
    show_lines(at, &d.lines)
    if let &e = d.extra {
        show_text(at, &e)
    }
}

'''

KINDS = ("Doc", "String", "List<String>")
SHOW = {"Doc": "show_doc", "String": "show_text", "List<String>": "show_lines"}


class Case:
    def __init__(self, rng, name):
        self.r, self.name, self.n, self.at = rng, name, 0, 0
        self.scopes = [[]]          # (name, kind), innermost last
        self.loops = []             # the names of the loop variables around

    def num(self):
        base = self.r.choice(self.loops) if self.loops else "n"
        return "%s + %d" % (base, self.r.randrange(40))

    def fresh(self):
        self.n += 1
        return "v%d" % self.n

    def those(self, kind):
        return [n for s in self.scopes for n, k in s if k == kind]

    def part(self, kind):
        """An expression that takes a `kind` out of a local, or None."""
        docs, lists = self.those("Doc"), self.those("List<String>")
        ways = []
        if kind == "String":
            for d in docs:
                ways += ["last(&mut %s)" % d, "take(&mut %s.title)" % d, "(%s.lines.pop() or String())" % d,
                         "(replace(&mut %s.extra, none) or String())" % d,
                         "replace(&mut %s.title, text(%s))" % (d, self.num())]
            ways += ["(%s.pop() or String())" % x for x in lists]
        if kind == "List<String>":
            ways += ["take(&mut %s.lines)" % d for d in docs] + ["take(&mut %s)" % x for x in lists]
        return self.r.choice(ways) if ways else None

    def new(self, kind, depth=0):
        r = self.r
        if r.random() < 0.3:
            p = self.part(kind)
            if p:
                return p
        if kind == "String":
            same = self.those(kind)
            if same and r.random() < 0.2:
                return "%s.clone()" % r.choice(same)
            return "text(%s)" % self.num()
        if kind == "List<String>":
            return "lines(%s, %d)" % (self.num(), r.randrange(5))
        if depth < 2 and r.random() < 0.35:
            return "Doc{ title: %s, lines: %s }" % (self.new("String", depth + 1), self.new("List<String>", depth + 1))
        return "doc(%s)" % self.num()

    def block(self, ind, size, depth):
        self.scopes.append([])
        out = []
        for _ in range(size):
            out += self.stmt(ind, depth)
        self.scopes.pop()
        return out

    def stmt(self, ind, depth):
        r, p = self.r, "    " * ind
        every = [x for s in self.scopes for x in s]
        what = r.random()
        if what < 0.34:             # the whole of a local is replaced
            name, kind = r.choice(every)
            if kind == "Doc" and r.random() < 0.2:
                other = r.choice(self.those("Doc"))
                body = ["%s    e -> {" % p]
                if r.random() < 0.6:
                    body += ["%s        %s = doc(%s)" % (p, other, self.num()) for _ in range(r.randrange(1, 3))]
                body += ["%s        println!(\"{}\", e.message)" % p, "%s        doc(%s)" % (p, self.num()),
                         "%s    }" % p]
                return ["%s%s = maybe(%s) or {" % (p, name, self.num())] + body + ["%s}" % p]
            if kind == "Doc" and r.random() < 0.15:
                return ["%s%s = grown(%s, %s)" % (p, name, name, self.num())]
            if r.random() < 0.15:
                inner = ["%s    let was = %s" % (p, self.new(kind)),
                         "%s    %s = %s" % (p, name, self.new(kind)), "%s    was" % p]
                return ["%s%s = {" % (p, name)] + inner + ["%s}" % p]
            return ["%s%s = %s" % (p, name, self.new(kind))]
        if what < 0.50:             # a new local, sometimes moved from another, which is then replaced
            kind, name = r.choice(KINDS), self.fresh()
            same = self.those(kind)
            if same and r.random() < 0.35:
                old = r.choice(same)
                out = ["%slet mut %s = %s" % (p, name, old), "%s%s = %s" % (p, old, self.fallback(kind))]
            else:
                out = ["%slet mut %s = %s" % (p, name, self.new(kind))]
            self.scopes[-1].append((name, kind))
            return out
        if what < 0.60:             # one is moved into another, and replaced
            kind = r.choice(KINDS)
            same = self.those(kind)
            if len(same) > 1:
                a, b = r.sample(same, 2)
                return ["%s%s = %s" % (p, a, b), "%s%s = %s" % (p, b, self.fallback(kind))]
        if what < 0.72:             # something is kept in a list
            to = self.those("List<String>") + ["%s.lines" % d for d in self.those("Doc")]
            if to:
                return ["%s%s.push(%s)" % (p, r.choice(to), self.fallback("String") if r.random() < 0.5 else self.separate())]
        if what < 0.80 and depth < 3 and self.loops:
            i = self.fresh()
            self.loops.append(i)
            body = self.block(ind + 1, r.randrange(2, 6), depth + 1)
            self.loops.pop()
            return ["%sfor %s in 0..%d {" % (p, i, r.randrange(2, 5))] + body + ["%s}" % p]
        if what < 0.90 and depth < 4:
            test = "%s %% %d == %d" % (self.num().replace(" + ", " * 3 + "), r.randrange(2, 4), r.randrange(2))
            out = ["%sif %s {" % (p, test)] + self.block(ind + 1, r.randrange(1, 4), depth + 1)
            if self.loops and r.random() < 0.15:
                out.append("%s    %s" % (p, r.choice(["continue", "break"])))
            elif r.random() < 0.5:
                out += ["%s} else {" % p] + self.block(ind + 1, r.randrange(1, 4), depth + 1)
            return out + ["%s}" % p]
        name, kind = r.choice(every)
        self.at += 1
        return ["%s%s(%d, &%s)" % (p, SHOW[kind], self.at, name)]

    def fallback(self, kind):
        """A value made of nothing that a local holds."""
        return {"Doc": "doc(%s)", "String": "text(%s)", "List<String>": "lines(%s, 2)"}[kind] % self.num()

    def separate(self):
        """A text taken out of a local first, so that it may go into any list."""
        return self.part("String") or self.fallback("String")

    def source(self, size):
        r = self.r
        out = ["fn %s(n: i32) {" % self.name]
        for _ in range(r.randrange(2, 5)):
            kind, name = r.choice(KINDS), self.fresh()
            out.append("    let mut %s = %s" % (name, self.fallback(kind)))
            self.scopes[0].append((name, kind))
        i = self.fresh()
        self.loops.append(i)
        out.append("    for %s in 0..%d {" % (i, r.randrange(4, 9)))
        out += self.block(2, size, 1)
        out.append("    }")
        self.loops.pop()
        for name, kind in self.scopes[0]:
            self.at += 1
            out.append("    %s(%d, &%s)" % (SHOW[kind], self.at, name))
        return "\n".join(out + ["}", ""])


def program(seed, cases, size):
    rng = random.Random(seed)
    names = ["case_%d" % i for i in range(cases)]
    return [(n, Case(rng, n).source(rng.randrange(size // 2, size + 1))) for n in names]


def whole(functions):
    calls = "".join('    println!("%s")\n    %s(%d)\n' % (n, n, i) for i, (n, _) in enumerate(functions))
    return PRELUDE + "\n".join(f for _, f in functions) + "\non start() {\n" + calls + "}\n"


def dz(args, **env):
    done = subprocess.run([DZ] + args, env=dict(os.environ, **env), stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, timeout=300)
    return done.returncode, done.stdout, done.stderr.decode("utf-8", "replace")


def one(seed, opt):
    d = "%s/%d" % (opt["work"], seed)
    shutil.rmtree(d, ignore_errors=True)
    for way in ("turn", "heap"):
        os.makedirs("%s/%s/src" % (d, way))
        with open("%s/%s/dazzle.toml" % (d, way), "w") as f:
            f.write('[module]\nname = "turn"\nsources = ["src/**/*.dz"]\n\n[dependencies]\n'
                    'std = { open = true }\n\n[build]\noutput = "executable"\n')
    functions = program(seed, opt["cases"], opt["size"])
    # A function the checker refuses is left out: what it takes is not always there to take.
    refused = 0
    for _ in range(12):
        text = whole(functions)
        for way in ("turn", "heap"):
            with open("%s/%s/src/main.dz" % (d, way), "w", newline="\n") as f:
                f.write(text)
        code, out, err = dz(["check", "--format=json", d + "/turn"])
        if code == 0:
            break
        bad = set()
        marks = text.encode()
        starts = [(marks.index(("fn %s(" % n).encode()), n) for n, _ in functions]
        import json
        try:
            found = json.loads(out.decode("utf-8", "replace"))
        except ValueError:
            return seed, "refused", err[:600], 0, 0
        for diag in found if isinstance(found, list) else found.get("diagnostics", []):
            if "warning" in str(diag.get("severity", "")):
                continue
            at = offset_of(diag)
            before = [n for s, n in starts if at is not None and s <= at]
            bad.add(before[-1] if before else None)
        bad.discard(None)
        if not bad:
            return seed, "refused", err[:600] or out.decode("utf-8", "replace")[:600], 0, 0
        refused += len(bad)
        functions = [f for f in functions if f[0] not in bad]
        if not functions:
            return seed, "empty", "", 0, 0
    _, out, _ = dz(["placements", d + "/turn"])
    turned, kept = out.count(b"used in turn by"), out.count(b"as it is replaced")
    flags = [f for f in opt["flags"].split(",") if f]
    a = dz(["run"] + flags + [d + "/turn"])
    b = dz(["run"] + flags + [d + "/heap"], DZ_REGIONS="0")
    if b[0] != 0:
        return seed, "the heap's ended with %d" % b[0], b[2][-600:], turned, kept
    if a[0] != 0 or a[1] != b[1]:
        x, y = a[1].splitlines(), b[1].splitlines()
        where = next((i for i in range(min(len(x), len(y))) if x[i] != y[i]), min(len(x), len(y)))
        case = [l for l in y[:where + 1] if l.startswith(b"case_")][-1:]
        say = "ended with %d, in %s, line %d\n  heap %r\n  turn %r\n%s" % (
            a[0], case, where, y[where:where + 1], x[where:where + 1], a[2][-400:])
        return seed, "DIFFERENT", say, turned, kept
    shutil.rmtree(d, ignore_errors=True)
    return seed, "ok (%d functions)" % len(functions), "", turned, kept


def offset_of(diag):
    """Where a diagnostic's first label in the program starts, in bytes."""
    spans = [diag.get("span")] + [l.get("span", l) for l in diag.get("labels", [])] + [diag]
    for s in spans:
        if isinstance(s, dict):
            for key in ("start", "offset"):
                at = s.get(key)
                if isinstance(at, dict):
                    at = at.get("offset")
                if isinstance(at, int):
                    return at
    return None


def main():
    sys.stdout.reconfigure(errors="backslashreplace")
    opt = options("seed count cases size jobs flags work print")
    given = {"cases": int(opt.get("cases", 30)), "size": int(opt.get("size", 12)),
             "flags": opt.get("flags", "--track-memory"), "work": opt.get("work", WORK)}
    first, count = int(opt.get("seed", 1)), int(opt.get("count", 10))
    if "print" in opt:
        print(whole(program(first, given["cases"], given["size"])))
        return
    bad, turned, kept, ran = 0, 0, 0, 0
    with ThreadPoolExecutor(int(opt.get("jobs", 4))) as pool:
        for seed, what, say, t, k in pool.map(lambda s: one(s, given), range(first, first + count)):
            turned, kept, ran = turned + t, kept + k, ran + 1
            if not what.startswith("ok"):
                bad += 1
                print("seed %d: %s\n%s" % (seed, what, say))
    print("%d programs, %d wrong; %d values in two regions, %d kept from them by the check" % (ran, bad, turned, kept))
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
