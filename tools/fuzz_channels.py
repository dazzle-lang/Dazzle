#!/usr/bin/env python3
"""Random threads joined by channels, whose ends go at every moment (T-1619, spec §22.14).

Each case is a few threads, one of them the program's own. Some make items; some receive, change and send
on; some only receive. What goes through a channel is an item by itself or inside something else: a `Box`, a
list, a union, a request with the sender of its answer, a receiver with items left in it, a clone of the
sender of the same channel. Senders are cloned, replaced, moved into a struct, shared by a `parallel for`,
and given up at the start, half way or at the end; a receiver may stop after some items, and what is queued
is then dropped, a request's sender too.

What must hold however the threads run is worked out here and compared with what the program prints: how many items each
thread received, their sum where nothing was dropped, how many requests were answered, that items come in the
order they were sent, that `send` says `false` for good once it has, and that nothing is left alive. A program that never
ends is a failure: a wake-up that was lost.

    cargo build -p dz
    python3 tools/fuzz_channels.py --count=20                      # by Cranelift, memory tracked
    python3 tools/fuzz_channels.py --count=20 --flags=--release    # by the C compiler, optimised
    python3 tools/fuzz_channels.py --seed=7 --print=1              # one program, printed

Options: --seed, --count, --cases (in a program), --runs (of each program), --wait (seconds), --jobs, --flags (of `dz build`, with
commas between), --work (a folder). `DZ` names another compiler.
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
DZ = os.environ.get("DZ") or ROOT + "/target/debug/dz" + EXE
WORK = ROOT + "/target/fuzz_channels"

PRELUDE = '''static LIVE: Atomic<i64> = Atomic<i64>(0)

static ANSWERED: Atomic<i64> = Atomic<i64>(0)

static WRONG: Atomic<i64> = Atomic<i64>(0)

struct Part {
    pub name: String
}

impl Drop for Part {
    fn drop(&mut self) {
        LIVE.add(-1)
    }
}

fn part(i: i64) -> Part {
    LIVE.add(1)
    return Part{ name: format!("a name long enough for the heap {}", i) }
}

struct Item {
    pub from: i32
    pub seq:  i64
    pub n:    i64
    pub body: Part
}

fn item(from: i32, seq: i64, n: i64) -> Item {
    return Item{ from: from, seq: seq, n: n, body: part(n) }
}

/// What a `Box` or a union holds is read where it is.
fn copy(it: &Item) -> Item {
    return Item{ from: it.from, seq: it.seq, n: it.n, body: part(it.n) }
}

union Job {
    One { it: Item }
    Two { it: Item, more: Part }
}

struct Ask {
    pub it:    Item
    pub reply: Sender<i64>
}

struct Hop {
    pub it:   Item
    pub back: Sender<Hop>?
}

struct Held<T> {
    pub end:  Sender<T>
    pub name: String
}

struct Seen {
    pub node:  i32
    pub count: i64
    pub sum:   i64
}

// How an item goes into each kind of channel: whether it was sent.

fn put_item(to: &Sender<Item>, it: Item) -> bool {
    return to.send(it)
}

fn put_box(to: &Sender<Box<Item>>, it: Item) -> bool {
    return to.send(Box<Item>(it))
}

fn put_maybe(to: &Sender<Item?>, it: Item) -> bool {
    return to.send(it)
}

fn put_pair(to: &Sender<(Item, Part)>, it: Item) -> bool {
    return to.send((it, part(0)))
}

fn put_list(to: &Sender<List<Item>>, it: Item) -> bool {
    let mut xs = List<Item>()
    for i in 0..it.n % 4 {
        xs.push(item(-1, i, i))
    }
    xs.push(it)
    return to.send(xs)
}

fn put_job(to: &Sender<Job>, it: Item) -> bool {
    if it.n % 2 == 0 {
        return to.send(Job::One{ it: it })
    }
    return to.send(Job::Two{ it: it, more: part(1) })
}

fn put_ask(to: &Sender<Ask>, it: Item) -> bool {
    let n = it.n
    let (reply, answer) = channel<i64>()
    let sent = to.send(Ask{ it: it, reply: reply })
    if let a = answer.recv() {
        ANSWERED.add(1)
        if a != n * 2 || !sent {
            WRONG.add(1)
        }
    }
    return sent
}

fn put_stream(to: &Sender<Receiver<Item>>, it: Item) -> bool {
    let (tx, rx) = channel<Item>()
    tx.send(it)
    tx.send(item(-1, 0, 0))
    return to.send(rx)
}

fn put_hop(to: &Sender<Hop>, it: Item) -> bool {
    let back: Sender<Hop>? = if it.n % 3 == 0 { none } else { to.clone() }
    return to.send(Hop{ it: it, back: back })
}

// How it comes out.

fn open_item(got: Item, _seen: i64) -> Item? in got@home {
    return got
}

fn open_box(got: Box<Item>, _seen: i64) -> Item? {
    if let &it = got {
        return copy(it)
    }
    return none
}

fn open_maybe(got: Item?, _seen: i64) -> Item? in got@home {
    return got
}

fn open_pair(got: (Item, Part), _seen: i64) -> Item? in got@home {
    let (it, _more) = got
    return it
}

fn open_list(got: List<Item>, _seen: i64) -> Item? in got@home {
    let mut xs = got
    return xs.pop()
}

fn open_job(got: Job, _seen: i64) -> Item? {
    return switch got {
        case One(&o) { copy(&o.it) }
        case Two(&t) { copy(&t.it) }
    }
}

fn open_ask(got: Ask, seen: i64) -> Item? in got@home {
    let n = got.it.n
    if seen % 3 != 2 {
        if !got.reply.send(n * 2) {
            WRONG.add(1)
        }
    }
    return got.it
}

fn open_stream(got: Receiver<Item>, _seen: i64) -> Item? {
    return got.recv()
}

fn open_hop(got: Hop, _seen: i64) -> Item? in got@home {
    return got.it
}

/// Takes an end and lets it go.
fn end<T>(_it: T) {
}

/// Whether items come from each thread in the order it sent them.
fn in_order(last: &mut List<i64>, it: &Item) {
    if it.from < 0 {
        return
    }
    let at = it.from as usize
    if it.seq <= last[at] || it.body.name.len() < 10 {
        WRONG.add(1)
    }
    last[at] = it.seq
}

'''

TYPES = {"item": "Item", "box": "Box<Item>", "maybe": "Item?", "pair": "(Item, Part)", "list": "List<Item>",
         "job": "Job", "ask": "Ask", "stream": "Receiver<Item>", "hop": "Hop"}


class Case:
    def __init__(self, rng, name):
        r = self.r = rng
        self.name = name
        n = r.randrange(2, 7)
        self.source = [i == 0 or (i < n - 1 and r.random() < 0.35) for i in range(n)]
        self.kind = [r.choice(list(TYPES)) for _ in range(n)]
        self.outs = [[] for _ in range(n)]
        inner = [i for i in range(n) if not self.source[i]]
        for i in inner:
            ways = list(range(i))
            for j in r.sample(ways, min(len(ways), r.randrange(1, 4))):
                self.outs[j].append(i)
        for i in range(n):          # each that makes items sends them somewhere
            later = [j for j in inner if j > i]
            if self.source[i] and not self.outs[i]:
                self.outs[i].append(r.choice(later))
            r.shuffle(self.outs[i])
        self.makes = [r.choice([0, 1, 2, 7, 40, 300]) for _ in range(n)]
        self.stops = [None if s or r.random() < 0.65 else r.choice([0, 1, 3, 20]) for s in self.source]
        self.shared = [self.source[i] and len(self.outs[i]) == 1 and r.random() < 0.25 for i in range(n)]
        self.half = [not self.shared[i] and len(self.outs[i]) > 1 and self.source[i] and r.random() < 0.5
                     for i in range(n)]
        self.here = r.randrange(n)  # the one the program's own thread runs
        self.model()

    def model(self):
        n = len(self.source)
        came, self.count = [0] * n, [0] * n
        self.answered, self.whole = 0, True
        for i in range(n):
            if self.source[i]:
                self.count[i] = self.makes[i]
            else:
                stop = self.stops[i]
                self.count[i] = came[i] if stop is None else min(stop, came[i])
                self.whole = self.whole and stop is None
                if self.kind[i] == "ask":
                    self.answered += sum(1 for s in range(self.count[i]) if s % 3 != 2)
            outs = self.outs[i]
            for s in range(self.count[i]):
                if outs:
                    live = outs[1:] if self.half[i] and s >= self.count[i] // 2 else outs
                    came[live[s % len(live)]] += 1
        # An item keeps its number on its way, so all that were made arrive where none sends on.
        self.sum = sum(sum(i * 1000 + s for s in range(self.makes[i])) for i in range(n) if self.source[i])

    def send(self, ind, i, outs, it):
        """The statements that send `it` to one of `outs`, by `s`."""
        p, out = "    " * ind, []
        for k, j in enumerate(outs):
            put = "put_%s(&%s, %s)" % (self.kind[j], self.handle(i, j), it)
            test = "%sif !%s {" % (p, put)
            body = [test, "%s    no%d = true" % (p, j), "%s} else if no%d {" % (p, j),
                    "%s    WRONG.add(1)" % p, "%s}" % p]
            if len(outs) > 1:
                head = ("%sif s %% %d == %d {" if k == 0 else "%s} else if s %% %d == %d {") % (p, len(outs), k)
                if k == len(outs) - 1:
                    head = "%s} else {" % p
                out += [head] + ["    " + b for b in body]
            else:
                out += body
        return out + (["%s}" % p] if len(outs) > 1 else [])

    def handle(self, i, j):
        return "held%d.end" % j if (i, j) in self.held else "to%d" % j

    def node(self, i):
        r, outs = self.r, self.outs[i]
        self.held = set((i, j) for j in outs if r.random() < 0.2)
        ps = ([] if self.source[i] else ["inbox: Receiver<%s>" % TYPES[self.kind[i]]])
        ps += ["to%d: Sender<%s>" % (j, TYPES[self.kind[j]]) for j in outs] + ["report: Sender<Seen>"]
        out = ["fn %s_%d(%s) {" % (self.name, i, ", ".join(ps))]
        for j in outs:
            if (i, j) in self.held:
                out.append('    let held%d = Held<%s>{ end: to%d, name: String("held by a struct of its own") }' % (j, TYPES[self.kind[j]], j))
            if not self.shared[i]:
                out.append("    let mut no%d = false" % j)
        out += ["    let mut sum: i64 = 0", "    let mut count: i64 = 0"]
        if self.source[i]:
            base = "%d + s" % (i * 1000)
            if self.shared[i]:
                j = outs[0]
                out += ["    parallel for s in 0..%d as i64 {" % self.makes[i],
                        "        put_%s(&%s, item(-1, s, %s))" % (self.kind[j], self.handle(i, j), base), "    }",
                        "    count = %d" % self.makes[i]]
            else:
                halves = [(0, self.makes[i], outs)]
                if self.half[i]:
                    m = self.makes[i] // 2
                    halves = [(0, m, outs), (m, self.makes[i], outs[1:])]
                for k, (a, b, to) in enumerate(halves):
                    if k == 1:
                        j = outs[0]
                        out.append("    end(%s)" % ("held%d" % j if (i, j) in self.held else "to%d" % j))
                    if b > a:
                        out += ["    for s in %d..%d as i64 {" % (a, b)]
                        out += self.send(2, i, to, "item(%d, s, %s)" % (i, base)) + ["        count += 1", "    }"]
            out.append("    sum = 0")
        else:
            stop = self.stops[i]
            out += ["    let mut last = List<i64>()", "    last.resize(%d)" % len(self.source), "    last.fill(-1)"]
            p = "    "
            if stop is not None:
                out.append("    while count < %d {" % stop)
            else:
                out.append("    loop {")
            how = r.random()
            if how < 0.6:
                out.append("        let got = inbox.recv() or break")
            elif how < 0.8:
                out.append("        let got = inbox.try_recv() or inbox.recv() or break")
            else:
                out += ["        let now = inbox.try_recv()", "        let got = now or inbox.recv() or break"]
            out += ["        let s = count", "        let mut it = open_%s(got, s) or break" % self.kind[i],
                    "        in_order(&mut last, &it)", "        count += 1", "        sum += it.n"]
            if outs:
                out += ["        it.from = %d" % i, "        it.seq = s"] + self.send(2, i, outs, "it")
            out.append("    }")
        ends = []
        if not self.source[i] and r.random() < 0.4:
            ends.append("    end(inbox)")
        for j in outs:
            if r.random() < 0.4 and not (self.half[i] and j == outs[0]):
                ends.append("    end(%s)" % ("held%d" % j if (i, j) in self.held else "to%d" % j))
        r.shuffle(ends)
        out += ends + ["    report.send(Seen{ node: %d, count: count, sum: sum })" % i, "}", ""]
        return "\n".join(out)

    def source_text(self):
        r, n = self.r, len(self.source)
        nodes = "\n".join(self.node(i) for i in range(n))
        out = ["fn %s() {" % self.name]
        inner = [i for i in range(n) if not self.source[i]]
        for i in inner:
            out.append("    let (tx%d, rx%d) = channel<%s>()" % (i, i, TYPES[self.kind[i]]))
        out += ["    let (report, reports) = channel<Seen>()", "    let mut threads = List<Thread>()"]
        order = [i for i in range(n) if i != self.here]
        r.shuffle(order)
        # The sender made with the channel goes to whoever is started last with it, or is given up.
        uses = {j: [i for i in order + [self.here] if j in self.outs[i]] for j in inner}
        keeps = {j: r.random() < 0.3 for j in inner}
        def args(i):
            a = [] if self.source[i] else ["rx%d" % i]
            for j in self.outs[i]:
                a.append("tx%d" % j if uses[j][-1] == i and not keeps[j] else "tx%d.clone()" % j)
            return a
        for i in order:
            out.append("    threads.push(spawn(%s_%d, %s))" % (self.name, i, ", ".join(args(i) + ["report.clone()"])))
            for j in self.outs[i]:
                if keeps[j] and uses[j][-1] == i:
                    out.append("    end(tx%d)" % j)
        mine = [j for j in self.outs[self.here] if keeps[j] and uses[j][-1] == self.here]
        a = args(self.here)
        for j in mine:              # its own clone goes in, and the first is given up before it runs
            out.append("    let again%d = tx%d.clone()" % (j, j))
            out.append("    end(tx%d)" % j)
            a = ["again%d" % j if x == "tx%d.clone()" % j else x for x in a]
        out.append("    %s_%d(%s)" % (self.name, self.here, ", ".join(a + ["report"])))
        joins = ["    for &mut t in threads {", "        t.join()", "    }"]
        early = r.random() < 0.5
        if early:
            out += joins
        out += ["    let mut counts = [%s]" % ", ".join(["-1 as i64"] * n), "    let mut sums = [%s]" % ", ".join(["0 as i64"] * n),
                "    loop {", "        let it = reports.recv() or break", "        counts[it.node as usize] = it.count",
                "        sums[it.node as usize] = it.sum", "    }"]
        if not early:
            out += joins
        out += ['    print!("%s")' % self.name, "    for &c in counts {", '        print!(" {}", c)', "    }"]
        ends = [i for i in inner if not self.outs[i]]
        if self.whole:
            out.append('    print!(" sum {}", %s)' % " + ".join("sums[%d]" % i for i in ends))
        out += ['    println!(" answered {}", ANSWERED.swap(0))', "}", ""]
        return nodes + "\n" + "\n".join(out)

    def expected(self):
        line = self.name + "".join(" %d" % c for c in self.count)
        if self.whole:
            line += " sum %d" % self.sum
        return line + " answered %d" % self.answered


def program(seed, cases):
    rng = random.Random(seed)
    made = [Case(rng, "case_%d" % i) for i in range(cases)]
    text = PRELUDE + "\n".join(c.source_text() for c in made) + "\non start() {\n"
    want = []
    for c in made:
        text += '    %s()\n    println!("  live {} wrong {}", LIVE.load(), WRONG.load())\n' % c.name
        want += [c.expected(), "  live 0 wrong 0"]
    return text + "}\n", want


def one(seed, opt):
    d = "%s/%d" % (opt["work"], seed)
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(d + "/src")
    with open(d + "/dazzle.toml", "w") as f:
        f.write('[module]\nname = "channels"\nsources = ["src/**/*.dz"]\n\n[dependencies]\n'
                'std = { open = true }\n\n[build]\noutput = "executable"\n')
    text, want = program(seed, opt["cases"])
    with open(d + "/src/main.dz", "w", newline="\n") as f:
        f.write(text)
    flags = [f for f in opt["flags"].split(",") if f]
    built = subprocess.run([DZ, "build"] + flags + [d], stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=300)
    if built.returncode != 0:
        said = (built.stderr + built.stdout).decode("utf-8", "replace")
        return seed, "not built", said[:1500]
    exe = next((os.path.join(r, f) for r, _, fs in os.walk(d + "/build") for f in fs if f == "channels" + EXE), None)
    for _ in range(opt["runs"]):
        try:
            ran = subprocess.run([os.path.abspath(exe)], stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=opt["wait"])
        except subprocess.TimeoutExpired as e:
            return seed, "never ended", (e.stdout or b"").decode("utf-8", "replace")[-300:]
        got = ran.stdout.decode("utf-8", "replace").splitlines()
        if ran.returncode != 0 or got != want:
            at = next((i for i in range(min(len(got), len(want))) if got[i] != want[i]), min(len(got), len(want)))
            return seed, "WRONG", "ended with %d, line %d\n  want %r\n  got  %r\n%s" % (
                ran.returncode, at, want[at:at + 1], got[at:at + 1], ran.stderr.decode("utf-8", "replace")[-800:])
    shutil.rmtree(d, ignore_errors=True)
    return seed, "ok", ""


def main():
    sys.stdout.reconfigure(errors="backslashreplace")
    opt = options("seed count cases runs wait jobs flags work print")
    given = {"cases": int(opt.get("cases", 12)), "runs": int(opt.get("runs", 10)),
             "wait": int(opt.get("wait", 60)), "flags": opt.get("flags", "--track-memory"), "work": opt.get("work", WORK)}
    first, count = int(opt.get("seed", 1)), int(opt.get("count", 10))
    if "print" in opt:
        print(program(first, given["cases"])[0])
        return
    bad = 0
    with ThreadPoolExecutor(int(opt.get("jobs", 4))) as pool:
        for seed, what, say in pool.map(lambda s: one(s, given), range(first, first + count)):
            if what != "ok":
                bad += 1
                print("seed %d: %s\n%s" % (seed, what, say))
    print("%d programs of %d cases, %d runs each: %d wrong" % (count, given["cases"], given["runs"], bad))
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
