#!/usr/bin/env python3
"""Projects of several modules edited at random: a build after an edit must be the build from nothing (T-1545).

`crates/dz/tests/incremental.rs` does this for edits written by hand. Here a project (each of `tests/run`,
`tests/bench_programs` and `examples` made of more than one module, and the ones `bench_scale.py` writes) is built,
and then edited, built again in place and built from nothing, many times over. The edits are those a person makes
(a line said in a body, a field or an argument added, an item moved, a type given a `drop`, a file added, an edit
undone) and those of `fuzz_mutate.py`, most of which do not compile. After each, the two builds must

- say the same, errors and warnings;
- write the same C, byte for byte;
- and, every few edits, make programs that print the same.

    cargo build --release -p dz
    python3 tools/fuzz_incremental.py target/release/dz --count 40 --jobs 6
    python3 tools/fuzz_incremental.py target/release/dz --seed 1234 --count 1 --keep   # one of them again
    python3 tools/fuzz_incremental.py target/release/dz --backend cranelift   # its object, in place of the C
    python3 tools/fuzz_incremental.py target/release/dz --hot   # the builds `dz dev` makes, whose programs are not run
    python3 tools/fuzz_incremental.py target/release/dz --kept  # the same, those in place all by one process, as it does

`--count` projects are edited `--edits` times each. Exits 1 if two builds differ, and leaves that project in
`--work`/findings: the folder as the last edit left it, the file that each edit wrote, in order, and what differed.
"""
import argparse, concurrent.futures, os, random, re, shutil, subprocess, sys, tempfile, threading, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fuzz_mutate as fm

ROOT = fm.ROOT


def programs():
    """Every program of more than one module, a C library it has in its folder being one, with nothing fetched: its
    folder, and its modules' folders."""
    out = []
    for group in ("tests/run", "tests/bench_programs", "examples"):
        for d in sorted(os.listdir(os.path.join(ROOT, group))):
            folder = os.path.join(ROOT, group, d)
            if not os.path.exists(os.path.join(folder, "dazzle.toml")):
                continue
            folders = fm.with_dependencies(folder, [], c=group == "tests/run")
            with_c = folders and any("cpp" in open(os.path.join(x, "dazzle.toml"), encoding="utf-8").read() for x in folders)
            if folders and (len(folders) > 1 or with_c):
                out.append(folders)
    return out


ITEM = re.compile(r"(?m)^(?:pub )?(?:fn|struct|enum|union|impl|trait|const|static)\b")


def items(text):
    """Where each item at the left margin starts and ends, its attributes and doc comment with it."""
    out = []
    for m in ITEM.finditer(text):
        start = m.start()
        while start > 0:
            line = text.rfind("\n", 0, start - 1) + 1
            if not text[line:start].startswith(("#[", "//")):
                break
            start = line
        end = re.compile(r"(?m)^[}\])].*$").search(text, m.start())
        line_end = text.find("\n", m.start())
        first = text[m.start():line_end if line_end >= 0 else len(text)]
        if end is None or not first.rstrip().endswith(("{", "[", "(")):
            stop = m.start() + len(first)
        else:
            stop = end.end()
        out.append((start, stop))
    return out


def edit(path, text, r, n):
    """One change a person makes: what it is, and the text after it."""
    how = r.choice(["say", "say", "say", "blank", "number", "field", "param", "drop", "inline", "last", "helper",
                    "private", "public", "random", "random", "random"])
    if how == "say":
        at = [m.end() for m in re.finditer(r"(?m)^ *(?:pub )?fn [^\n]*\{$", text)]
        if at:
            i = r.choice(at)
            return how, text[:i] + '\n        println!("edit %d")' % n + text[i:]
    if how == "blank":
        at = [m.start() for m in re.finditer(r"(?m)^", text)]
        i = r.choice(at)
        return how, text[:i] + r.choice(["\n", "// a note\n", "\n\n\n"]) + text[i:]
    if how == "number":
        at = [m for m in re.finditer(r"\b\d+\b", text)]
        if at:
            m = r.choice(at)
            return how, text[:m.start()] + str(int(m.group()) + r.choice([1, 1, 2, 7])) + text[m.end():]
    if how == "field":
        at = [m.end() for m in re.finditer(r"(?m)^(?:pub )?struct [^\n]*\{$", text)]
        if at:
            i = r.choice(at)
            kind = r.choice(["i64 = 4", "String = String()", "List<i32> = List<i32>()", "Rc<i32> = null", "u8 = 1"])
            return how, text[:i] + "\n    pub more%d: %s" % (n, kind) + text[i:]
    if how == "param":
        at = [m for m in re.finditer(r"(?m)^ *(?:pub )?fn \w+(?:<[^\n(]*>)?\(([^()\n]*)\)", text) if "main" not in m.group()]
        if at:
            m = r.choice(at)
            return how, text[:m.end(1)] + (", " if m.group(1) else "") + "k%d: i64 = %d" % (n, n) + text[m.end(1):]
    if how == "drop":
        names = re.findall(r"(?m)^(?:pub )?struct (\w+)(?=[ ]*(?:: \w+ )?\{)", text)
        names = [x for x in names if "impl Drop for %s" % x not in text]
        if names:
            x = r.choice(names)
            return how, text + '\nimpl Drop for %s {\n    fn drop(&mut self) {\n        println!("%s gone")\n    }\n}\n' % (x, x)
    if how == "inline":
        if "#[inline]" in text and r.random() < 0.5:
            at = [m for m in re.finditer(r"(?m)^ *#\[inline\]\n", text)]
            if at:
                m = r.choice(at)
                return how, text[:m.start()] + text[m.end():]
        at = [m for m in re.finditer(r"(?m)^( *)(?:pub )?fn ", text)]
        if at:
            m = r.choice(at)
            return how, text[:m.start()] + m.group(1) + "#[inline]\n" + text[m.start():]
    if how == "last":
        at = items(text)
        if len(at) > 1:
            a, b = r.choice(at)
            return how, text[:a] + text[b:].lstrip("\n") + "\n" + text[a:b] + "\n"
    if how == "helper":
        kind = r.choice([
            "pub fn made%d(n: i64) -> List<i64> {\n    let mut xs = List<i64>()\n    xs.push(n)\n    return xs\n}\n",
            "pub fn made%d<T: Clone>(x: &T) -> T {\n    return x.clone()\n}\n",
            "pub const MADE%d: i64 = 3\n",
            "pub struct Made%d {\n    pub v: String = String()\n}\n"])
        return how, text + "\n" + kind % n
    if how == "private":
        at = [m for m in re.finditer(r"(?m)^( *)pub ", text)]
        if at:
            m = r.choice(at)
            return how, text[:m.start()] + m.group(1) + text[m.end():]
    if how == "public":
        at = [m for m in re.finditer(r"(?m)^( *)(?=fn |struct |const )", text)]
        if at:
            m = r.choice(at)
            return how, text[:m.end()] + "pub " + text[m.end():]
    which, out = fm.mutate(text, r)
    return "random " + which, out


def read(path):
    with open(path, encoding="utf-8", newline="") as f:
        return f.read()


def write(path, text):
    with open(path, "w", encoding="utf-8", newline="") as f:
        f.write(text)


def generated(folder):
    out = {}
    # What Cranelift makes: the program's object.
    made = os.path.join(folder, "build", "clif", "obj", "program.o")
    if os.path.exists(made):
        with open(made, "rb") as h:
            out["program.o"] = h.read()
    # `dz dev`'s are under `build/dev`: a project is built the one way or the other, never both.
    for root in (os.path.join(folder, "build", "c"), os.path.join(folder, "build", "dev", "c")):
        for f in os.listdir(root) if os.path.isdir(root) else []:
            # Two of what `dz dev` builds are made once, and the next build takes their sources away.
            if f.endswith((".c", ".h")) and f not in ("dz_host.c", "dz_heap.c"):
                with open(os.path.join(root, f), "rb") as h:
                    out[f] = h.read()
    return out


def binary(folder):
    for made in ("c", "clif"):
        b = os.path.join(folder, "build", made, "bin")
        for f in sorted(os.listdir(b)) if os.path.isdir(b) else []:
            if f.endswith(".exe") or "." not in f:
                return os.path.join(b, f)
    return None


def threaded(top):
    """Whether a program has threads of its own, whose lines come in any order."""
    for home, _, names in os.walk(top):
        for n in names:
            if n.endswith((".dz", ".c", ".cpp")):
                with open(os.path.join(home, n), encoding="utf-8", errors="replace") as f:
                    if re.search(r"\bCreateThread\b|\bpthread_create\b|\bparallel\b|\bthread::", f.read()):
                        return True
    return False


def lines_of(ran, any_order):
    lines = re.sub(r"\d+ MiB( of \d+)?", "MiB", ran[1]).splitlines()
    return ran[0], sorted(lines) if any_order else lines


def moved(a, b):
    """Renames a folder, again for a moment where Windows says something in it is still open."""
    for _ in range(100):
        try:
            os.rename(a, b)
            return
        except FileNotFoundError:
            return
        except OSError:
            time.sleep(0.05)
    os.rename(a, b)


def said(out):
    """What a build said, but for how long it took and which C libraries it had to build."""
    lines = [l for l in out.replace("\r\n", "\n").split("\n") if not re.match(r"\s*(built|up to date|compiling|wrapping|linking)\b", l)]
    # The warnings of the modules an edit did not reach come after the others.
    return sorted(m.strip() for m in re.split(r"\n\n(?=\S)", "\n".join(lines).strip()))


def built(cmd, env, seconds):
    """Builds, again where something of the machine's still has the last program open."""
    for _ in range(20):
        out = fm.run(cmd, env, seconds)
        if out[0] == 0 or "Permission denied" not in out[1]:
            break
        time.sleep(0.25)
    return out


class Kept:
    """The compiler `dz dev` keeps, which makes each build in place: asked on its standard input, and answering with
    what the build said and a line of its own (`SAID` in `crates/dz/src/dev.rs`)."""

    def __init__(self, cmd, env, seconds):
        self.cmd, self.env, self.seconds, self.process = cmd, env, seconds, None

    def build(self):
        if self.process is None:
            self.process = subprocess.Popen(self.cmd, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
                                            stderr=subprocess.PIPE, env=self.env)
        p, said = self.process, b""
        stop = threading.Timer(self.seconds, p.kill)
        stop.start()
        try:
            p.stdin.write(b"build\n")
            p.stdin.flush()
            for line in p.stderr:
                at = line.find(b"\x01dz dev built ")
                said += line if at < 0 else line[:at]
                if at >= 0:
                    text = said.decode("utf-8", "replace")
                    # Its times are asked for only so that it answers when all it writes is written.
                    return (0 if line[at:].rstrip().endswith(b"yes") else 1), text.split("timings:\n")[0]
            self.process = None
            return p.wait(), said.decode("utf-8", "replace")
        finally:
            stop.cancel()

    def end(self):
        if self.process is not None:
            self.process.stdin.close()
            self.process.wait()
            self.process = None


def differs(a, b, one, two):
    if a[0] != b[0]:
        return "exit code %s in place, %s from nothing" % (a[0], b[0])
    if said(a[1]) != said(b[1]):
        return "what was said differs"
    if a[0] != 0:
        return None  # what it leaves of the C is nobody's
    for f in sorted(set(one) | set(two)):
        if one.get(f) != two.get(f):
            if f not in one or f not in two:
                return "%s is only %s" % (f, "in place" if f in one else "from nothing")
            if f.endswith(".o"):
                return "%s differs: %d bytes in place, %d from nothing" % (f, len(one[f]), len(two[f]))
            x, y = one[f].decode("utf-8", "replace").split("\n"), two[f].decode("utf-8", "replace").split("\n")
            i = next((i for i, (p, q) in enumerate(zip(x, y)) if p != q), min(len(x), len(y)))
            return "%s:%d differs\n  in place:     %s\n  from nothing: %s" % (
                f, i + 1, "".join(x[i:i + 1])[:300], "".join(y[i:i + 1])[:300])
    return None


def case(a, seed, all_programs):
    kept = []
    try:
        return edited(a, seed, all_programs, kept)
    finally:
        for k in kept:
            k.end()


def edited(a, seed, all_programs, kept):
    r = random.Random(seed)
    work = os.path.join(a.work, "p%d" % seed)
    shutil.rmtree(work, ignore_errors=True)
    if r.random() < 0.3:
        name = "scale"
        subprocess.run([sys.executable, os.path.join(ROOT, "tools", "bench_scale.py"), "generate", str(r.randint(2, 4)), work],
                       stdout=subprocess.DEVNULL, check=True)
        folder = os.path.join(work, "dazzle")
        folder = os.path.join(folder, "app") if os.path.isdir(os.path.join(folder, "app", "src")) and not os.path.exists(
            os.path.join(folder, "dazzle.toml")) else folder
        top = os.path.join(work, "dazzle")
    else:
        folders = r.choice(all_programs)
        common = os.path.commonpath(folders)
        name = os.path.relpath(folders[0], ROOT).replace("\\", "/")
        top = os.path.join(work, "p")
        for f in folders:
            shutil.copytree(f, os.path.join(top, os.path.relpath(f, common)), dirs_exist_ok=True,
                            ignore=shutil.ignore_patterns("build", "expected.txt"))
        folder = os.path.normpath(os.path.join(top, os.path.relpath(folders[0], common)))
    env = {k: v for k, v in os.environ.items() if not k.startswith("DZ_")}
    build = [a.dz] + (["dev", "--build"] if a.hot else ["build"]) + [folder] + (["--cc", a.cc] if a.cc else []) + ["--release"] * a.release
    build += ["--backend", a.backend] if a.backend else []
    in_place = lambda: built(build, env, a.seconds)
    if a.kept:
        kept.append(Kept([x if x != "--build" else "--builds" for x in build] + ["--timings"], env, max(a.seconds, 60)))
        in_place = kept[0].build
    files = fm.sources(top)
    history = {f: [read(f)] for f in files}
    counts = {"edits": 0, "built": 0, "refused": 0, "ran": 0}
    out = fm.run(build, env, max(a.seconds, 60))  # which makes its C++ libraries too
    if out[0] != 0:
        return counts, "%d %s: the program as it is does not build\n%s" % (seed, name, out[1][-600:])
    build_dir = os.path.join(folder, "build")
    aside = os.path.join(work, "aside")
    steps = []
    for n in range(a.edits):
        f = r.choice(files)
        before = read(f)
        crlf = "\r\n" in before
        if len(history[f]) > 1 and r.random() < 0.15:
            how, after = "undo", r.choice(history[f][:-1])
        else:
            how, after = edit(f, before.replace("\r\n", "\n"), r, n)
            if crlf:
                after = after.replace("\n", "\r\n")
        if after == before:
            continue
        counts["edits"] += 1
        write(f, after)
        one = in_place()
        steps.append((how, os.path.relpath(f, top), one[0], after))
        c1 = generated(folder)
        exe1 = binary(folder)
        ran1 = None
        runs = one[0] == 0 and exe1 and not a.hot and r.random() < 0.3
        if runs:
            ran1 = fm.run([exe1], env, a.seconds, folder)
        moved(build_dir, aside)
        two = built(build, env, a.seconds)
        c2 = generated(folder)
        why = None if "time" in (one[0], two[0]) else differs(one, two, c1, c2)
        if "panicked at" in one[1] or "panicked at" in two[1]:
            why = "the compiler panics"
        if why is None and runs and two[0] == 0:
            counts["ran"] += 1
            ran2 = fm.run([binary(folder)], env, a.seconds, folder)
            # A program whose threads print says its lines in no order: it is asked again first.
            again = ran1 != ran2 and [fm.run([binary(folder)], env, a.seconds, folder) for _ in range(5)]
            # Six runs may still agree on an order that the seventh does not: then the lines alone are asked.
            # Nor is what a process holds, which `region_stack` prints, the same each time.
            if again and lines_of(ran1, threaded(top)) == lines_of(ran2, threaded(top)):
                again = None
            if again and all(x == ran2 for x in again) and "time" not in (ran1[0], ran2[0]):
                why = "the programs differ: %s %r, %s %r" % (ran1[0], ran1[1][-200:], ran2[0], ran2[1][-200:])
        shutil.rmtree(build_dir, ignore_errors=True)
        moved(aside, build_dir)
        if why:
            at = os.path.join(a.work, "findings", "%d-%d" % (seed, n))
            shutil.rmtree(at, ignore_errors=True)
            shutil.copytree(top, os.path.join(at, "after"), ignore=shutil.ignore_patterns("build"))
            for i, (what, name_of, code, text) in enumerate(steps):
                write(os.path.join(at, "%d %s %s %s" % (i, what, "built" if code == 0 else "refused", name_of.replace(os.sep, "~"))), text)
            write(os.path.join(at, "why.txt"), "%s\nseed %d, edit %d (%s) of %s, program %s\n\nin place:\n%s\n\nfrom nothing:\n%s\n" % (
                why, seed, n, how, os.path.relpath(f, top), name, one[1], two[1]))
            return counts, "%d edit %d, %s in %s of %s: %s" % (seed, n, how, os.path.relpath(f, top), name, why)
        if one[0] == 0:
            counts["built"] += 1
            history[f].append(after)
        else:
            counts["refused"] += 1
            write(f, before)
    if not a.keep:
        shutil.rmtree(work, ignore_errors=True)
    return counts, None


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("dz")
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--count", type=int, default=40)
    p.add_argument("--edits", type=int, default=15)
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--seconds", type=float, default=60)
    p.add_argument("--cc", default="")
    p.add_argument("--backend", default="", help="cranelift, of a `dz` built with it")
    p.add_argument("--hot", action="store_true", help="the builds `dz dev` makes, of a library whose code can be swapped")
    p.add_argument("--kept", action="store_true", help="--hot, by one process that stays")
    p.add_argument("--release", action="store_true", help="optimised builds, which take several times as long")
    p.add_argument("--keep", action="store_true", help="leave the projects where they were built")
    p.add_argument("--work", default=os.path.join(tempfile.gettempdir(), "dz_incremental"))
    a = p.parse_args()
    a.hot = a.hot or a.kept
    a.dz, a.work = os.path.abspath(a.dz), os.path.abspath(a.work)
    os.makedirs(os.path.join(a.work, "findings"), exist_ok=True)
    all_programs = programs()
    total, bad, start = {}, 0, time.time()
    with concurrent.futures.ThreadPoolExecutor(a.jobs) as pool:
        for counts, why in pool.map(lambda s: case(a, s, all_programs), range(a.seed, a.seed + a.count)):
            for k, v in counts.items():
                total[k] = total.get(k, 0) + v
            if why:
                bad += 1
                print(why, flush=True)
    print("%d projects, %s, %d wrong, %.0f s" % (a.count, ", ".join("%s %d" % x for x in total.items()), bad, time.time() - start))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
