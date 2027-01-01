#!/usr/bin/env python3
"""The test programs with one thing changed at random: what is still accepted must build and run.

Every other fuzzer writes programs of the shapes it knows. This one takes the ones in `tests/run`,
changes a word, a line or two, and asks three things of each that `dz check` still accepts (T-0878,
T-0877):

- **its C compiles**, with every warning an error: a C error is a bug of the compiler's;
- **AddressSanitizer finds nothing** when it runs, where it has no `unsafe` and no C;
- **it ends as a program may**: with its own exit or a panic at a line of its own, not at
  'reached code marked unreachable', and not by a signal.

And of each that is refused: no panic of the compiler, and an answer in ten seconds.

How long the C compiler takes is not one of them: with AddressSanitizer a big program takes minutes on a
busy machine, whatever is changed in it. So a build that takes long is held to three times what the
program takes unchanged.

A seed stands for the same program and the same change of it whatever is added to `tests/run`, but for
the few seeds that the new program itself takes.

    cargo build --release -p dz
    python3 tools/fuzz_mutate.py target/release/dz --count 500
    python3 tools/fuzz_mutate.py target/release/dz --seed 41 --count 1 --keep

With `--big` the programs are the benchmarks' and the examples' instead, some of several modules and
thousands of lines, and what changes is in any file of theirs (T-1533). Those with `unsafe` in them
are not held to the sanitizer.
"""
import argparse, collections, hashlib, os, random, re, shutil, signal, subprocess, sys, threading, time
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WORD = re.compile(r'"(?:[^"\\]|\\.)*"|//[^\n]*|[A-Za-z_]\w*|\d[\w.]*|->|::|&&|\|\||[-+*/%<>=!]=|\.\.|\s+|.', re.S)
SWAPS = [("&", "&mut"), ("+", "-"), ("<", "<="), ("&&", "||"), ("true", "false"), ("i32", "i64"),
         ("i32", "u8"), ("String", "&str"), ("f32", "f64"), ("break", "continue"), ("return", "break"),
         ("let", "let mut"), ("if", "while"), ("i32", "String"), ("i32", "f32"), ("usize", "i32"),
         ("List", "Deque"), ("List", "HashSet"), ("Rc", "Box"), ("struct", "union"), (".", "?.")]


def words(text):
    return WORD.findall(text)


def is_name(w):
    return re.match(r"[A-Za-z_]\w*$", w) is not None


def place(w, i):
    before = w[i - 1] if i else ""
    after = w[i + 1] if i + 1 < len(w) else ""
    return before in (".", "::", "&", "^"), after if after in ("(", "::", "<", "{", ":", "!") else "", w[i][0].isupper()


def mutate(text, r):
    how = r.choice(["name", "name", "name", "swap", "swap", "delete", "line", "line2", "move", "insert",
                    "type", "number", "arg", "wrap"])
    w = words(text)
    lines = text.split("\n")
    body = [i for i, l in enumerate(lines) if l.strip() and not l.strip().startswith("//")]
    names = [i for i, x in enumerate(w) if is_name(x)]
    if not body or not names:
        return how, text  # the first change of two left nothing to change
    if how == "name":
        # Most often one that stands as this one does: a field for a field, a call for a call.
        i = r.choice(names)
        of = [j for j in names if place(w, j) == place(w, i) and w[j] != w[i]]
        w[i] = w[r.choice(of if of and r.random() < 0.8 else names)]
        return how, "".join(w)
    if how == "swap":
        a, b = r.choice(SWAPS)
        if r.random() < 0.5:
            a, b = b, a
        at = [i for i, x in enumerate(w) if x == a.split()[0]]
        if not at:
            return how, text
        w[r.choice(at)] = b
        return how, "".join(w)
    if how == "delete":
        i = r.choice([i for i, x in enumerate(w) if x.strip()])
        del w[i]
        return how, "".join(w)
    if how in ("line", "line2"):
        i = r.choice(body)
        del lines[i:i + (1 if how == "line" else r.randint(2, 4))]
        return how, "\n".join(lines)
    if how == "move":
        i, j = r.choice(body), r.choice(body)
        lines[i], lines[j] = lines[j], lines[i]
        return how, "\n".join(lines)
    if how == "insert":
        i, j = r.choice(body), r.choice(body)
        lines.insert(j, lines[i])
        return how, "\n".join(lines)
    if how == "type":
        # A type said after a `:` or `->`, put where another is.
        types = [(m.start(1), m.end(1)) for m in re.finditer(r"(?:: |-> )([&\w\[\]<>?, ]*[\w\]>?])", text)]
        if len(types) < 2:
            return how, text
        a, b = r.choice(types), r.choice(types)
        return how, text[:a[0]] + text[b[0]:b[1]] + text[a[1]:]
    if how == "number":
        at = [i for i, x in enumerate(w) if x[0].isdigit()]
        if not at:
            return how, text
        w[r.choice(at)] = r.choice(["0", "1", "-1", "2147483647", "4294967296", "0.5", "255", "1e300", "none"])
        return how, "".join(w)
    calls = [m for m in re.finditer(r"\(([^()\n]+)\)", text)]
    if len(calls) < 2:
        return how, text
    a, b = r.choice(calls), r.choice(calls)
    if how == "arg":
        return how, text[:a.start(1)] + b.group(1) + text[a.end(1):]
    wrap = r.choice(["{}.clone()", "&{}", "&mut {}", "({}, 1)", "[{}]", "some({})", "{} or return", "*{}",
                     "{} as i32", "Rc({})", "Box({})", "move({})", "{}[0]", "{}.0"])
    return how, text[:a.start(1)] + wrap.format(a.group(1)) + text[a.end(1):]


# What is kept of what a program prints. One with a line in an endless loop printed 4.6 GB in its ten
# seconds, and CI's machine has 16 in all (T-1603).
MOST = 64 << 20


def stop(p):
    """Ends a program and those it started: a C compiler left running would go on beside the next."""
    if os.name == "nt":
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], stdout=subprocess.DEVNULL,
                       stderr=subprocess.DEVNULL)
    else:
        try:
            os.killpg(p.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
    p.kill()
    p.wait()


def run(cmd, env, seconds, cwd=None):
    """What a command ended with and what it said, or "time" of one that did not end or would not stop talking."""
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, env=env,
                         cwd=cwd, start_new_session=os.name != "nt")
    said, until = bytearray(), time.monotonic() + seconds

    def read():
        while len(said) < MOST:
            some = p.stdout.read1(1 << 16)
            if not some:
                return
            said.extend(some)

    reader = threading.Thread(target=read, daemon=True)
    reader.start()
    reader.join(seconds)
    ended = not reader.is_alive() and len(said) < MOST
    if ended:
        try:
            p.wait(max(0.1, until - time.monotonic()))
        except subprocess.TimeoutExpired:
            ended = False
    if not ended:
        stop(p)
        reader.join(5)
    if not reader.is_alive():
        p.stdout.close()
    out = bytes(said).decode("utf-8", "replace")
    if not ended:
        return "time", out
    # Windows may refuse a program its start when it is busy: 0xC0000142.
    if p.returncode & 0xFFFFFFFF == 0xC0000142:
        return run(cmd, env, seconds, cwd)
    return p.returncode, out


def with_dependencies(folder, seen, c=False):
    """The program's folder and those of its path dependencies, or None where one is from elsewhere, or has a C
    library, but for one in its own folder where `c`."""
    folder = os.path.normpath(folder)
    if folder in seen:
        return seen
    seen.append(folder)
    toml = re.sub(r"(?m)^\s*#.*$", "", open(os.path.join(folder, "dazzle.toml"), encoding="utf-8").read())
    if re.search(r"\b(git|cmake|pkg_config|dlls?)\b" if c else r"\bgit\b|cpp|\bextern\b|\[native", toml):
        return None
    for path in re.findall(r'\bpath\s*=\s*"([^"]+)"', toml):
        if with_dependencies(os.path.join(folder, path), seen, c) is None:
            return None
    return seen


def sources(folder):
    return sorted(os.path.join(d, f) for d, _, fs in os.walk(folder) for f in fs
                  if f.endswith(".dz") and "build" not in os.path.relpath(d, folder).split(os.sep))


def big_programs():
    """Each benchmark and example with no C library: its name, and the folders it is made of."""
    out = []
    for group in ("tests/bench_programs", "examples"):
        for d in sorted(os.listdir(os.path.join(ROOT, group))):
            folder = os.path.join(ROOT, group, d)
            if not os.path.exists(os.path.join(folder, "dazzle.toml")):
                continue
            folders = with_dependencies(folder, [])
            if folders is None:
                continue
            text = "".join(open(f, encoding="utf-8").read() for x in folders for f in sources(x))
            if not re.search(r"extern|import c", text):
                out.append((group + "/" + d, folders))
    return out


def program_of(seed, programs):
    """The program whose name and the seed give the greatest hash, so that one more program changes what a
    seed stands for only where that one is it."""
    def weight(program):
        name = program if isinstance(program, str) else program[0]
        return hashlib.sha256(("%d %s" % (seed, name)).encode()).digest()
    return max(programs, key=weight)


def copied(a, program, root):
    """Copies a program into `root`, and says where its project is there."""
    shutil.rmtree(root, ignore_errors=True)
    no_build = shutil.ignore_patterns("build")
    if not a.big:
        shutil.copytree(os.path.join(ROOT, "tests", "run", program), root, ignore=no_build)
        return root
    # Each folder where it is in the repository, so the paths between them hold.
    for f in program[1]:
        shutil.copytree(f, os.path.join(root, os.path.relpath(f, ROOT)), ignore=no_build, dirs_exist_ok=True)
    return os.path.join(root, os.path.relpath(program[1][0], ROOT))


def build(a, program, at, env):
    """Builds the changed program at `at`. One that takes long is held to three times what it takes
    unchanged, built now, beside the same work: what may take longer is the compiler's fault, not the C
    compiler's."""
    code, out = run([a.dz, "build", at], env, 12 * a.seconds)
    if code != "time":
        return code, out
    beside = at + "_unchanged"
    start = time.monotonic()
    run([a.dz, "build", copied(a, program, beside)], env, 120 * a.seconds)
    took = time.monotonic() - start
    shutil.rmtree(beside, ignore_errors=True)
    return run([a.dz, "build", at], env, max(3 * took, 12 * a.seconds))


def case(a, seed, programs):
    r = random.Random(seed)
    program = program_of(seed, programs)
    root = os.path.join(a.work, "m%d" % seed)
    at = copied(a, program, root)
    if a.big:
        name = program[0]
        every = sources(root)
        main = r.choice(every)
        name += " " + os.path.relpath(main, root)
        is_unsafe = any("unsafe" in open(f, encoding="utf-8").read() for f in every)
    else:
        name, is_unsafe = program, False
        main = os.path.join(at, "src", "main.dz")
    text = open(main, encoding="utf-8", newline="").read().replace("\r\n", "\n")
    how, new = [], text
    for _ in range(r.choice([1, 1, 1, 2])):
        h, new = mutate(new, r)
        how.append(h)
    if new == text:
        shutil.rmtree(root, ignore_errors=True)
        return "same", seed, name, how, ""
    open(main, "w", encoding="utf-8", newline="").write(new)
    env = dict(os.environ, NO_COLOR="1")
    code, out = run([a.dz, "check", at], env, a.seconds)
    verdict = None
    if code == "time":
        verdict = "check takes long"
    elif "panicked at" in out or "internal" in out and "compiler" in out or code not in (0, 1):
        verdict = "compiler panic, %s" % code
    elif code == 1 and "error" not in out:
        verdict = "refused with no error"
    elif "DZ0804" in out:
        verdict = "a mistake with no message"
    elif code == 0 and a.check_only:
        verdict = "ok"
    elif code == 0:
        # More memory than there is, is for the program to say, not the sanitizer.
        env.update(ASAN_OPTIONS="allocator_may_return_null=1")
        env.update(DZ_CC=a.cc, DZ_REGIONS="0" if seed % 2 else "1",
                   DZ_CFLAGS="-g -O1 -Werror" + ("" if a.plain or is_unsafe else " -fsanitize=address"))
        code, out = build(a, program, at, env)
        if code == "time":
            verdict = "build takes long"
        elif "DZ0802" in out:
            verdict = "refused"  # no `main`, which only a build asks for
        elif code != 0:
            verdict = "accepted, does not build"
        else:
            exe = [os.path.join(d, f) for d, _, fs in os.walk(os.path.join(at, "build")) for f in fs
                   if f.endswith(".exe") or "." not in f and os.access(os.path.join(d, f), os.X_OK)]
            exe = [e for e in exe if os.path.basename(os.path.dirname(e)) != "c"][:1]
            code, out = run(exe, env, 4 if a.big else 10, at) if exe else ("none", "")
            if "AddressSanitizer" in out and "stack-overflow" not in out:
                verdict = "sanitizer"
            elif "marked unreachable" in out and "unreachable" not in text:
                verdict = "unreachable reached"
            elif isinstance(code, int) and code not in (0, 1) and "panic" not in out \
                    and "stack-overflow" not in out and "exit" not in new and not is_unsafe:
                verdict = "ended with %s" % code
            else:
                verdict = "ok" if code != "time" else "endless"
    else:
        verdict = "refused"
    if verdict in ("ok", "refused", "endless") and not a.keep:
        shutil.rmtree(root, ignore_errors=True)
    return verdict, seed, name, how, out


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("dz")
    p.add_argument("--count", type=int, default=200)
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--jobs", type=int, default=6)
    p.add_argument("--work", type=os.path.abspath, default=os.path.join(ROOT, "target", "mutate"))
    p.add_argument("--seconds", type=int, default=10, help="for `dz check`; more on a busy machine")
    p.add_argument("--cc", default="clang")
    p.add_argument("--check-only", action="store_true", help="ask `dz check` alone, which is many times faster")
    p.add_argument("--plain", action="store_true", help="with no AddressSanitizer")
    p.add_argument("--unsafe", action="store_true", help="the programs with `unsafe` too")
    p.add_argument("--big", action="store_true", help="the benchmarks and examples rather than `tests/run`")
    p.add_argument("--keep", action="store_true")
    a = p.parse_args()
    a.dz = os.path.abspath(a.dz)
    os.makedirs(a.work, exist_ok=True)
    programs = big_programs() if a.big else []
    for d in [] if a.big else sorted(os.listdir(os.path.join(ROOT, "tests", "run"))):
        f = os.path.join(ROOT, "tests", "run", d, "src", "main.dz")
        if not os.path.exists(f):
            continue
        text = open(f, encoding="utf-8").read()
        toml = open(os.path.join(ROOT, "tests", "run", d, "dazzle.toml"), encoding="utf-8").read()
        if re.search(r"extern|import c", text + toml) or "cpp" in toml or "git" in toml:
            continue
        if "unsafe" in text and not a.unsafe:
            continue
        programs.append(d)
    seen, bad = collections.Counter(), 0
    with ThreadPoolExecutor(a.jobs) as pool:
        for verdict, seed, name, how, out in pool.map(
                lambda s: case(a, s, programs), range(a.seed, a.seed + a.count)):
            seen[verdict] += 1
            if verdict not in ("ok", "refused", "same", "endless"):
                bad += 1
                shown = [l for l in out.split("\n") if re.search("error|ERROR|panic|warning", l)][:3]
                print("%s: seed %d, %s, %s\n    %s" % (verdict, seed, name, "+".join(how), "\n    ".join(shown)),
                      flush=True)
    print(", ".join("%s %d" % x for x in seen.most_common()))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
