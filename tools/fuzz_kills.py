#!/usr/bin/env python3
"""Real programs, each with one line put in that ends memory, asked of both reference checks (T-1452).

    python tools/fuzz_kills.py DZ --count 4000 --seed 1

Each program of `tests/run`, `tests/flow`, `tests/steps` and `tests/bench_programs` that is one file gets, in a
function chosen at random, a statement after one of its own that clears, grows, writes over or moves a name in
scope there. Most are refused by both checks, or by another phase. One that `dz check` accepts and that the
check over the tree refuses (`DZ_FIRST_CHECK`) is built with everything on the heap and run under
AddressSanitizer: a report is a rule missing in the check over simple instructions. `--all` runs every mutant
that is accepted, which is slower, and asks of both.

A finding is written to `--work`/findings, the line that was put in marked `// PUT IN`. So is one that only the
check over the tree refuses and that has no `main` to run, to be read.
"""
import argparse
import collections
import os
import random
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LONG = '"text long enough to live on the heap rather than in the value itself"'

FN = re.compile(r"^( *)(?:pub )?(?:#\w+ )?fn \w+.*\{$")
LET = re.compile(r"^ *let mut (\w+)\b")
NAMES = re.compile(r"\b(\w+): &mut ")
LOOP = re.compile(r"^ *for .*&mut (\w+)\b.* in ")
IFLET = re.compile(r"if let &mut (\w+) =")
FIELD = r"\b%s((?:\.\w+|\[\w+\])+)"


def statements(name, rng, body):
    """What may end memory of `name`, or of something reached from it that the function names."""
    paths = [name]
    for m in re.finditer(FIELD % re.escape(name), body):
        path = name + m.group(1)
        paths.append(path)
        paths.append(path.rsplit(".", 1)[0] if "." in path else name)
    p = rng.choice(paths)
    return rng.choice([
        f"{p}.clear()",
        f"{p}.clear()",
        f"{p}.reserve(4000)",
        f"{p}.reserve(4000)",
        f"{p}.push_str({LONG})",
        f"{p} = String({LONG})",
        f"let _ = {p}.pop()",
        f"let _ = {p}.remove_at(0)",
        f"{p}.shrink_to_fit()",
        f"let _gone = {p}",
        f"{p} = none",
        f"let _old = {p}.take()",
    ])


def functions(lines):
    """Each function that is one: its first line, and its last."""
    out = []
    for i, line in enumerate(lines):
        m = FN.match(line)
        if not m:
            continue
        end = m.group(1) + "}"
        for j in range(i + 1, len(lines)):
            if lines[j] == end:
                out.append((i, j))
                break
    return out


def mutant(text, rng):
    lines = text.split("\n")
    fns = functions(lines)
    if not fns:
        return None
    first, last = rng.choice(fns)
    if last - first < 3:
        return None
    at = rng.randrange(first + 1, last)
    line = lines[at]
    # After a whole statement, or at the top of a block.
    if not line.strip() or line.strip().startswith(("//", "}", "case ", ".", "#")) or line.rstrip().endswith((",", "(", "[")):
        return None
    names = NAMES.findall(lines[first])
    depth = len(line) - len(line.lstrip())
    for i in range(first + 1, at + 1):
        inside = len(lines[i]) - len(lines[i].lstrip())
        opens = lines[i].rstrip().endswith("{")
        for r in (LET, LOOP, IFLET):
            m = r.search(lines[i])
            if m and inside <= depth and (r is LET or opens):
                names.append(m.group(1))
    if not names:
        return None
    if line.rstrip().endswith("{"):
        depth += 4
    put = statements(rng.choice(names), rng, "\n".join(lines[first:last]))
    changed = lines[: at + 1] + [" " * depth + put + "  // PUT IN"] + lines[at + 1:]
    # Whatever it ends, its clause says so, so that what is asked is what the body then reads.
    head = changed[first]
    if "&mut " in head and rng.random() < 0.8:
        taken = NAMES.findall(head)
        if "&mut self" in head:
            taken.append("self")
        head = re.sub(r" kills [^{]*?(?= sends | lends |\{)", " ", head)
        clause = " kills " + ", ".join(taken) + " "
        cut = head.find(" sends ")
        cut = cut if cut > 0 else head.rfind("{")
        changed[first] = head[:cut].rstrip() + clause + head[cut:].lstrip()
    return "\n".join(changed)


def ask(dz, work, files, first):
    """The errors of each file, by a `dz` that asks one check or both."""
    env = dict(os.environ)
    env.pop("DZ_FIRST_CHECK", None)
    if first:
        env["DZ_FIRST_CHECK"] = "1"
    at = work / f"ask-{files[0].stem}-{int(first)}.txt"
    at.write_bytes(("\n".join(f.as_posix() for f in files) + "\n").encode())
    r = subprocess.run([dz, "check", "--steps", f"@{at}"], capture_output=True, env=env)
    at.unlink()
    out, name = {}, None
    for line in r.stdout.decode("utf-8", "replace").splitlines():
        if line.startswith("= "):
            name = line[2:]
            out[name] = []
        elif name and line.startswith(("old ", "none")):
            out[name].append(line[4:])
    return out


MANIFEST = '''[module]
name    = "kills"
sources = ["src/**/*.dz"]

[dependencies]
std = { open = true }

[build]
output = "executable"
'''


def sanitizer_folder(cc):
    """Where the sanitizer's DLL is on Windows, which a program built with it needs on its PATH."""
    if os.name != "nt":
        return ""
    try:
        said = subprocess.run([cc, "-print-resource-dir"], capture_output=True, text=True).stdout.strip()
    except OSError:
        return ""
    return str(Path(said) / "lib" / "windows") if said else ""


def run(dz, file, cc):
    env = dict(os.environ, DZ_CC=cc, DZ_REGIONS="0", ASAN_OPTIONS="detect_leaks=0:detect_stack_use_after_return=1",
               DZ_CFLAGS="-fsanitize=address,undefined -g -O1")
    env["PATH"] = sanitizer_folder(cc) + os.pathsep + env["PATH"]
    env.pop("DZ_FIRST_CHECK", None)
    if not re.search(r"^on start\(", file.read_text(encoding="utf-8"), re.M):
        return "no main", "nothing to run"
    try:
        # `dz build` takes a project, not a file.
        at = file.parent / ("run-" + file.stem)
        (at / "src").mkdir(parents=True, exist_ok=True)
        (at / "src" / "main.dz").write_bytes(file.read_bytes())
        (at / "dazzle.toml").write_text(MANIFEST, encoding="utf-8")
        b = subprocess.run([dz, "build", str(at)], capture_output=True, env=env, timeout=300)
        if b.returncode:
            return "unbuilt", f"ended with {b.returncode}: " + " ".join(b.stderr.decode("utf-8", "replace").split())[-600:]
        made = re.search(r"built (.*)", b.stderr.decode("utf-8", "replace") + b.stdout.decode("utf-8", "replace"))
        r = subprocess.run([made.group(1).strip()], capture_output=True, env=env, timeout=60,
                           stdin=subprocess.DEVNULL, cwd=file.parent)
    except subprocess.TimeoutExpired:
        return "slow", ""
    said = r.stderr.decode("utf-8", "replace")
    for marker in ("ERROR: AddressSanitizer", "runtime error:"):
        if marker in said:
            return "report", next(x for x in said.splitlines() if marker in x)
    if r.returncode == 0:
        return "clean", ""
    # Not a word and a bad ending is no answer: on Windows, a sanitizer whose DLL was not found.
    return ("panic" if "panic" in said else "failed"), f"ended with {r.returncode}: " + " ".join(said.split())[-300:]


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("dz")
    a.add_argument("--count", type=int, default=2000)
    a.add_argument("--seed", type=int, default=1)
    a.add_argument("--jobs", type=int, default=6)
    a.add_argument("--cc", default="clang")
    a.add_argument("--all", action="store_true", help="run every mutant that is accepted")
    a.add_argument("--work", type=os.path.abspath, default=str(ROOT / "target/fuzz_kills"))
    o = a.parse_args()
    sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)
    dz = os.path.abspath(o.dz)
    work = Path(o.work).resolve()
    (work / "findings").mkdir(parents=True, exist_ok=True)
    texts = []
    for p in sorted([*ROOT.glob("tests/run/*/src"), *ROOT.glob("tests/bench_programs/*/src")]):
        inside = list(p.rglob("*.dz"))
        toml = p.parent / "dazzle.toml"
        plain = toml.is_file() and not re.search(r"cpp|git *=|path *=|flags", toml.read_text(encoding="utf-8"))
        if len(inside) == 1 and plain:
            texts.append((p.parent.name, inside[0].read_text(encoding="utf-8")))
    for p in sorted([*ROOT.glob("tests/flow/*.dz"), *ROOT.glob("tests/steps/*.dz")]):
        texts.append((p.stem, p.read_text(encoding="utf-8")))
    rng = random.Random(o.seed)
    files, seen = [], set()
    tries = 0
    while len(files) < o.count and tries < o.count * 30:
        tries += 1
        name, text = rng.choice(texts)
        made = mutant(text, rng)
        if made is None or made in seen:
            continue
        seen.add(made)
        # A folder each: `dz` builds beside the file.
        at = work / f"s{o.seed}" / f"m{len(files)}"
        at.mkdir(parents=True, exist_ok=True)
        f = at / f"{name}_{len(files)}.dz"
        f.write_bytes(made.encode())
        files.append(f)
    n = max(1, min(200, len(files) // o.jobs + 1))
    parts = [(files[i: i + n], first) for i in range(0, len(files), n) for first in (False, True)]
    said = [{}, {}]
    with ThreadPoolExecutor(o.jobs) as pool:
        for (_, first), out in zip(parts, pool.map(lambda p: ask(dz, work, *p), parts)):
            said[first].update(out)
    accepted, newly, lost, codes = [], [], 0, collections.Counter()
    for f in files:
        now, both = said[False].get(f.as_posix()), said[True].get(f.as_posix())
        if now is None or both is None:
            lost += 1
            print(f"no answer: {f}")
        elif not now:
            accepted.append(f)
            if both:
                newly.append(f)
                codes.update({x.split()[0] for x in both})
    todo = accepted if o.all else newly
    print(f"seed {o.seed}: {len(files)} programs, {len(accepted)} accepted, {len(newly)} of them refused by the check over "
          f"the tree {dict(codes)}; {lost} with no answer")
    tally = collections.Counter()
    with ThreadPoolExecutor(o.jobs) as pool:
        for f, (how, line) in zip(todo, pool.map(lambda f: run(dz, f, o.cc), todo)):
            tally[how] += 1
            if how in ("report", "unbuilt", "no main", "failed"):
                to = work / "findings" / f"{how}-{o.seed}-{f.name}"
                to.write_text(f"// {line.splitlines()[-1] if line else how}\n" + f.read_text(encoding="utf-8"), encoding="utf-8")
                print(f"{how}: {to}\n    {line.splitlines()[-1][:200] if line else ''}")
    print("run:", ", ".join(f"{k} {v}" for k, v in sorted(tally.items())) or "none")
    return 1 if tally["report"] or tally["unbuilt"] or tally["failed"] or lost else 0


if __name__ == "__main__":
    sys.exit(main())
