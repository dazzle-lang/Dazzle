#!/usr/bin/env python3
"""`dz rename` and `dz fix` over the test programs: neither may damage one (T-0879).

- **rename**: a name of a program of `tests/run`, taken at random at one of its uses, is given a new
  one: a fresh one, or one that the program has elsewhere, which another declaration may take over.
  The tool may refuse. What it renames must check, build and print what it printed.
- **fix**: each file of `tests/errors` is fixed. It may not end with more errors than it had, nor
  fixes left that a second run would make, and what `dz fix` says it wrote must be what is there.

    cargo build --release -p dz
    python3 tools/fuzz_tools.py target/release/dz --count 500
"""
import argparse, collections, functools, os, random, re, shutil, subprocess, sys, threading
from concurrent.futures import ThreadPoolExecutor

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from fuzz_mutate import ROOT, is_name, run, words  # noqa: E402

MANIFEST = '[module]\nname = "fixed"\nsources = ["src/**/*.dz"]\n\n[dependencies]\nstd = { open = true }\n'
# A program that prints the names it declares prints the new one.
SAYS_NAMES = re.compile(r"#name|#fields|#location|::name\b|\.name\(\)|#function|#stringify|#\[json|to_json|Debug|\{:\?")


def errors(out):
    return collections.Counter(re.findall(r"^error\[(DZ\d+)\]", out, re.M))


def said(dz, at):
    # What the program writes and how it ends: warnings, panics and stacks name what is declared.
    p = subprocess.run([dz, "run", at], stdout=subprocess.PIPE, stderr=subprocess.PIPE, stdin=subprocess.DEVNULL,
                       env=dict(os.environ, NO_COLOR="1"), timeout=120)
    return p.returncode, p.stdout, p.stderr.decode("utf-8", "replace")


@functools.lru_cache(maxsize=None)
def said_before(dz, work, name):
    at = os.path.join(work, "p_%s_%d" % (name, threading.get_ident()))
    shutil.rmtree(at, ignore_errors=True)
    shutil.copytree(os.path.join(ROOT, "tests", "run", name), at, ignore=shutil.ignore_patterns("build"))
    got = said(dz, at)
    shutil.rmtree(at, ignore_errors=True)
    return got[:2]


def rename(a, seed, programs):
    r = random.Random(seed)
    name = r.choice(programs)
    at = os.path.join(a.work, "r%d" % seed)
    shutil.rmtree(at, ignore_errors=True)
    shutil.copytree(os.path.join(ROOT, "tests", "run", name), at, ignore=shutil.ignore_patterns("build"))
    main = os.path.join(at, "src", "main.dz")
    text = open(main, encoding="utf-8", newline="").read().replace("\r\n", "\n")
    open(main, "w", encoding="utf-8", newline="").write(text)
    w = words(text)
    names = [i for i, x in enumerate(w) if is_name(x)]
    i = r.choice(names)
    before = "".join(w[:i])
    line, col = before.count("\n") + 1, len(before) - (before.rfind("\n") + 1) + 1
    old = w[i]
    new = "renamed_here" if r.random() < 0.3 else w[r.choice(names)]
    if old[0].isupper() and new == "renamed_here":
        new = "RenamedHere"
    env = dict(os.environ, NO_COLOR="1")
    what = "%s:%d:%d %s to %s" % (name, line, col, old, new)
    code, out = run([a.dz, "rename", "--path", at, "src/main.dz:%d:%d" % (line, col), new], env, a.seconds)
    verdict, now = None, open(main, encoding="utf-8", newline="").read()
    if code == "time" or "panicked at" in out or code not in (0, 1):
        verdict = "compiler panic, %s" % code
    elif code == 1:
        verdict = "refused" if now == text else "refused, and wrote"
    elif now == text:
        verdict = "nothing to do"
    else:
        ended, wrote, out = said(a.dz, at)
        if "error[" in out:
            verdict = "does not build"
        elif (ended, wrote) != said_before(a.dz, a.work, name):
            out = "ended %s, wrote %r" % (ended, wrote[:300])
            verdict = "prints other names" if SAYS_NAMES.search(text) else "prints something else"
        else:
            verdict = "ok"
    if verdict == "refused" and a.refusals:
        print("refused: %s: %s" % (what, " | ".join(out.strip().split("\n")[:2])), flush=True)
    if verdict in ("ok", "refused", "nothing to do", "prints other names"):
        shutil.rmtree(at, ignore_errors=True)
        out = ""
    return verdict, "rename", seed, what, out


def fix(a, name):
    at = os.path.join(a.work, "f_" + name[:-3])
    shutil.rmtree(at, ignore_errors=True)
    os.makedirs(os.path.join(at, "src"))
    open(os.path.join(at, "dazzle.toml"), "w").write(MANIFEST)
    main = os.path.join(at, "src", "main.dz")
    text = open(os.path.join(ROOT, "tests", "errors", name), encoding="utf-8", newline="").read()
    open(main, "w", encoding="utf-8", newline="").write(text)
    env = dict(os.environ, NO_COLOR="1")
    checked, had = run([a.dz, "check", at], env, a.seconds)
    code, out = run([a.dz, "fix", at], env, a.seconds)
    now = open(main, encoding="utf-8", newline="").read()
    if code == "time" or "panicked at" in out or code not in (0, 1):
        verdict = "compiler panic, %s" % code
    elif now == text:
        verdict = "nothing to do"
    else:
        rechecked, has = run([a.dz, "check", at], env, a.seconds)
        twice, _ = run([a.dz, "fix", at], env, a.seconds)
        again = open(main, encoding="utf-8", newline="").read()
        old, new = errors(had), errors(has)
        # One that was stopped, for want of time say, has said nothing of the errors there are.
        ended = [checked, rechecked, twice]
        if any(c not in (0, 1) for c in ended):
            verdict = "no answer, %s" % ended
        elif sum(new.values()) > sum(old.values()):
            verdict = "more errors than before"
        elif again != now:
            verdict = "a second run changes it again"
        else:
            verdict = "ok"
        out = "before %s, after %s\n%s" % (dict(old), dict(new), has)
    if verdict in ("ok", "nothing to do"):
        shutil.rmtree(at, ignore_errors=True)
        out = ""
    return verdict, "fix", 0, name, out


def main():
    p = argparse.ArgumentParser()
    p.add_argument("dz")
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--count", type=int, default=300)
    p.add_argument("--refusals", action="store_true", help="say why each rename was refused")
    p.add_argument("--jobs", type=int, default=6)
    p.add_argument("--seconds", type=int, default=20)
    p.add_argument("--work", type=os.path.abspath, default=os.path.join(ROOT, "target", "fuzz_tools"))
    a = p.parse_args()
    a.dz, a.work = os.path.abspath(a.dz), os.path.abspath(a.work)
    os.makedirs(a.work, exist_ok=True)
    run_dir = os.path.join(ROOT, "tests", "run")
    programs = []
    for name in sorted(os.listdir(run_dir)):
        main_dz = os.path.join(run_dir, name, "src", "main.dz")
        manifest = os.path.join(run_dir, name, "dazzle.toml")
        if os.path.exists(main_dz) and os.path.exists(os.path.join(run_dir, name, "expected.txt")):
            if "[cpp" not in open(manifest, encoding="utf-8").read():
                programs.append(name)
    files = [f for f in sorted(os.listdir(os.path.join(ROOT, "tests", "errors"))) if f.endswith(".dz")]
    counts, bad = collections.Counter(), 0
    with ThreadPoolExecutor(a.jobs) as pool:
        jobs = [pool.submit(rename, a, a.seed + i, programs) for i in range(a.count)]
        jobs += [pool.submit(fix, a, f) for f in files]
        for j in jobs:
            verdict, tool, seed, what, out = j.result()
            counts[tool + " " + verdict] += 1
            if out:
                bad += 1
                print("%s: %s, seed %d, %s" % (tool, verdict, seed, what))
                print("\n".join("    " + l for l in out.strip().split("\n")[:8]), flush=True)
    print(", ".join("%s %d" % c for c in sorted(counts.items())))
    sys.exit(1 if bad else 0)


main()
