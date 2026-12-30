#!/usr/bin/env python3
"""Compare the reference check there is with the one over simple instructions (T-1394).

    python tools/steps_compare.py DZ [corpus ...]

`DZ` is a `dz` whose `dz check --steps` says what both find. For each corpus, two numbers:

- bad and accepted: functions where the check there is finds a mistake of views, or a program that
  is known to be bad, and the new one says nothing;
- good and refused: programs the check there is accepts, and of which the new one says something.

Those that were judged safe, and run with the sanitizer, are counted apart: `SAFE` below.

In the corpora whose programs are each one mistake (`ONE_MISTAKE`), one that the new check tells of in
another function of the program is counted apart, "elsewhere".

Of a program that the check there is refuses, a function that only the new one says something of is
counted as "functions refused beside": it is a good one refused, or a mistake that was missed.

Where the check there is says only that it cannot follow (`DZ0436`), and the new one follows, is
counted apart, "to look at" where the new one says nothing of the whole program.

Mistakes that are another phase's (`DZ0439`, `DZ0562`, ...) are counted apart; so are those of where memory lives (§14.6), which
stay the placement's. With `--list`, each is named; with `--out DIR`, each
corpus's are written there. The corpora of programs outside the repository are the folders that
`--batches` and `--holes` name.
"""
import argparse
import collections
import importlib
import itertools
import os
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))

# What the new check answers for.
MINE = {"DZ0413", "DZ0414", "DZ0415", "DZ0420", "DZ0421", "DZ0436", "DZ0438"}
# And of what runs at the same time.
MINE |= {"DZ0424", "DZ0425", "DZ0426", "DZ0430", "DZ0433", "DZ0434", "DZ0441"}
# Said by the type checker, which the new check takes the place of nothing in. `DZ0568` is
# said of a closure by this check too, which `tests/steps` has; of a function given as a value, by that one alone.
OTHERS = {"DZ0439", "DZ0562", "DZ0568", "DZ0572", "DZ0573", "DZ0584", "DZ0909"}

# Judged to read no freed memory, and each run with the sanitizer (T-1394 has how each ended): the check there is refuses each for a rule that is wider
# than it need be. A program or a program and a function, each with why.
VIEW_IS_ITSELF = "a `&` of a text, a slice or a reference is that view itself (T-0449), so where it was kept may go"
ONE_LIST = "the loop holds an element of one component's list, and the other's is what changes"
SAFE = {
    "b38_a10 main": "moving an element out of the list is the mistake (DZ0402), and it does read freed memory if that is let through",
    "b4_a13 main": "the closure refers to the list, and finds its array again on each pass",
    "b40_a7 main": VIEW_IS_ITSELF,
    "b40_a21 main": VIEW_IS_ITSELF,
    "b40_a23 main": VIEW_IS_ITSELF,
    "b26_a4": "`a@home` of a reference, which owns nothing, is what the reference is",
    "result_in_two_homes": "`a@home` of a reference, which owns nothing, is what the reference is",
    "tuple_of_static_views_taken_apart through_a_pointer": "what a parameter points at is the caller's, and so are its views; `unsafe` answers for the pointer",
    "container_by_hand_clauses_cut_short Names::pop": "a text's bytes end for the caller with the memory it is in",
    "guard_handed_on by_a_value": "refused in its caller, at the value that is given",
    "list_kept_in_a_view_struct_changed its_own_element": VIEW_IS_ITSELF,
    "loop_kills_its_container rehash_while_walking": "the iterator refers to the map and an index in it, and finds the array again",
    "reference_to_a_view_handed_on": VIEW_IS_ITSELF,
}
SAFE.update({f"seed_{case}": ONE_LIST for case in (
    "3 case_25", "4 case_35", "11 case_31", "14 case_15", "19 case_3", "22 case_26", "23 case_37"
)})

# Each program is one mistake of a caller and what it calls. Which of the two is told differs with
# what a clause is read to say, and a program is refused either way.
ONE_MISTAKE = {"audit"}
# The generator knows which of its programs read freed memory: `bad_` ones do, `good_` ones do not.
KNOWN = {"nest", "held"}
# A `Cursor` keeps a reference to the list, and finds its array again at each read: one that is empty
# panics, and none reads freed memory: of 54 run with the sanitizer 21 ended clean and 33 in that panic (T-1394).
SAFE_WALKS = re.compile(r"_cursor_(fn|or|two)_")
# Writing over an `Rc`, in a tuple's part or a field's field as in a field, ends no view got through it: its
# guard keeps the value (spec §14.5). All 422 were run with the sanitizer, twice, and printed what they should.
SAFE_CLOSURES = re.compile(r"rc_(tuple|nested|lent_tuple)_")
CASES = {}  # Which case of `fuzz_closures` a function of a batch is.

TOML = '[module]\nname = "app"\nsources = ["src/**/*.dz"]\n\n[dependencies]\nstd = { open = true }\n'


def projects(folder):
    """Each project under `folder`, but those inside another."""
    found = []
    for at, folders, files in os.walk(folder):
        if "dazzle.toml" in files:
            found.append(at)
            folders.clear()
        folders[:] = [f for f in folders if f not in ("build", "target", ".git")]
    return sorted(found)


def tidy(text):
    """One statement to a line, where a batch has several."""

    def part(t):
        t = re.sub(r"(?<=[^ \n])  +(?=[^ ])", "\n", t)
        return re.sub(r"([})]) (?=(?!(?:else|or|kills|in|sends|as|into|to|tie)\b)[a-z_]\w*)", r"\1\n", t)

    pieces = re.split(r'("(?:[^"\\\n]|\\.)*"|//.*)', text)
    return "".join(x if i % 2 else part(x) for i, x in enumerate(pieces))


def batch(file):
    """The programs of a batch: `%%pre` starts what goes before each after it, `### name want` one."""
    out, pre, mode = [], "", None
    for line in open(file, encoding="utf-8"):
        if line.startswith("%%pre"):
            pre, mode = "", "pre"
        elif line.startswith("### "):
            _, name, *_ = line.rstrip("\n").split(" ", 2)
            out.append([f"{Path(file).stem}_{name}", pre])
            mode = "one"
        elif mode == "pre":
            pre += line
        elif mode == "one":
            out[-1][1] += line
    return [(name, tidy(text)) for name, text in out]


def nest():
    m = importlib.import_module("fuzz_nest")
    for valid in (False, True):
        for name, text in m.programs(3, valid).items():
            yield f"{'good' if valid else 'bad'}_{name}", text


def held():
    m = importlib.import_module("fuzz_held")
    for depth in (1, 2):
        for case in itertools.product(itertools.product(m.HOLDS, repeat=depth), m.VIEWS, m.GOT, m.WAYS):
            for bad in (True, False):
                text = m.program(*case, bad)
                if text is not None:
                    levels, view, got, way = case
                    yield "_".join(["bad" if bad else "good", *levels, view, got, way]), text


def walks():
    m = importlib.import_module("fuzz_walks")
    for place in m.PLACES:
        for way in ("bad", "other", "first"):
            text = m.HEAD
            for get, change in itertools.product(m.GETS, m.CHANGES):
                body = m.function(f"{way}_{place}_{get}_{change}", place, get, change, way)
                text += body or ""
            yield f"{way}_{place}", text + "on start() {}\n"


def ties():
    import random

    m = importlib.import_module("fuzz_ties")
    for seed in range(24):
        rng = random.Random(seed)
        yield f"seed_{seed}", m.program([(k, m.gen_case(rng, k)) for k in range(40)])


def views():
    return importlib.import_module("fuzz_views").programs(set())


def closures():
    m = importlib.import_module("fuzz_closures")
    cases = [c for f in m.FAMILIES.values() for c in f()]
    for i in range(0, len(cases), 40):
        for j, (name, *_) in enumerate(cases[i : i + 40]):
            CASES[f"cases_{i} case_{j}_"] = CASES[f"cases_{i} case_{j}_f"] = name
        yield f"cases_{i}", m.whole(cases[i : i + 40])


def corpora(o):
    """Each corpus: its name, whether its programs are written out here, and them."""
    b = Path(o.batches)
    files = lambda folder: [str(p) for p in sorted(folder.glob("*.dz"))]
    return {
        "errors": lambda: files(ROOT / "tests/errors"),
        "flow": lambda: files(ROOT / "tests/flow"),
        "matrix": lambda: [p for f in sorted(b.glob("m[0-9]*.txt")) for p in batch(f)],
        "audit": lambda: [p for f in sorted(b.glob("b[0-9]*.txt")) for p in batch(f)],
        "nest": nest,
        "held": held,
        "walks": walks,
        "ties": ties,
        "views": views,
        "closures": closures,
        "holes": lambda: files(Path(o.holes)) + projects(Path(o.holes)),
        "run": lambda: projects(ROOT / "tests/run"),
        "examples": lambda: projects(ROOT / "examples"),
        "bench": lambda: projects(ROOT / "tests/bench_programs"),
        "typed": lambda: projects(ROOT / "tests/workspace/typed"),
    }


def written(work, corpus, programs):
    """The programs as paths: those that are text are written, each a project of its own."""
    out = []
    for p in programs:
        if isinstance(p, str):
            out.append((Path(p).stem if p.endswith(".dz") else os.path.basename(p), p))
            continue
        name, text = p
        at = work / corpus / re.sub(r"[^\w.-]", "_", name)
        (at / "src").mkdir(parents=True, exist_ok=True)
        (at / "dazzle.toml").write_bytes(TOML.encode())
        src = at / "src/main.dz"
        if not src.exists() or src.read_bytes() != text.encode():
            src.write_bytes(text.encode())
        out.append((name, str(at)))
    return out


def ask(dz, work, paths, jobs):
    """What `dz check --steps` says of each path: `{path: (old, new, time)}`."""
    env = dict(os.environ, DZ_CACHE_DIR=str(work / "cache"), DZ_FIRST_CHECK="1")
    size = max(1, min(60, len(paths) // (jobs * 4) + 1))
    parts = [paths[i : i + size] for i in range(0, len(paths), size)]

    def one(numbered):
        n, part = numbered
        todo, text = part, ""
        # One that takes the compiler down is told, and the rest go on.
        while todo:
            at = work / f"list_{os.getpid()}_{n}.txt"
            at.write_text("\n".join(todo), encoding="utf-8")
            r = subprocess.run([dz, "check", "--steps", f"@{at}"], capture_output=True, env=env)
            said = r.stdout.decode("utf-8", "replace")
            text += said
            done = said.count("\n= ") + said.startswith("= ")
            if r.returncode in (0, 1) and done == len(todo):
                break
            text += f"= {todo[min(done, len(todo) - 1)]}\nnew CRASH ?:0 ? {r.stderr.decode('utf-8', 'replace')[-300:]!r}\n"
            todo = todo[done + 1 :]
        at.unlink()
        return text

    out = {}
    with ThreadPoolExecutor(jobs) as pool:
        for text in pool.map(one, enumerate(parts)):
            path = None
            for line in text.splitlines():
                if line.startswith("= "):
                    path = line[2:]
                    out.setdefault(path, ([], [], 0, []))
                elif path is None:
                    continue
                elif line.startswith("old "):
                    _, code, where, who = line.split(" ", 3)
                    out[path][0].append((code, where, who))
                elif line.startswith("new "):
                    _, code, where, who, *rest = line.split(" ", 4)
                    out[path][1].append((code, where, who, " ".join(rest)))
                elif line.startswith("std "):
                    out[path][3].append(line)
                elif line.startswith("time "):
                    old, new, _, std = out[path]
                    out[path] = (old, new, int(line[5:]), std)
    return out


def expected(path):
    """The codes a file of the repository says it is refused with."""
    if not path.endswith(".dz"):
        return set()
    text = Path(path).read_text(encoding="utf-8", errors="replace")
    return set(re.findall(r"DZ\d{4}", " ".join(re.findall(r"//\s*expect:(.*)", text))))


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("dz")
    a.add_argument("only", nargs="*", help="which corpora; all without")
    a.add_argument("--jobs", type=int, default=5)
    a.add_argument("--work", type=os.path.abspath, default=str(ROOT / "target/steps_compare"))
    a.add_argument("--batches", default="C:/dzt/audit/rv2")
    a.add_argument("--holes", default="C:/dzt/steps/holes")
    a.add_argument("--out", help="a folder for what each corpus's findings are")
    a.add_argument("--list", action="store_true")
    o = a.parse_args()
    sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)
    work = Path(o.work).resolve()
    work.mkdir(parents=True, exist_ok=True)
    every = corpora(o)
    print(f"{'corpus':10} {'programs':>8} {'bad':>6} {'accepted':>9} {'good':>6} {'refused':>8} {'lost':>5}  apart")
    for corpus in o.only or every:
        start = time.time()
        programs = written(work, corpus, list(every[corpus]()))
        said = ask(os.path.abspath(o.dz), work, [p for _, p in programs], o.jobs)
        bad, good, apart = 0, 0, collections.Counter()
        accepted, refused, look, lines_both, beside, lost = [], [], [], [], [], 0
        for name, path in programs:
            old, new, _, _ = said.get(path, ([], [("CRASH", "?:0", "?", "said nothing")], 0, []))
            codes = {c for c, _, _ in old}
            flagged = {who for _, _, who, _ in new}
            want = expected(path)
            if corpus == "holes":
                bad += 1
                if not new:
                    accepted.append((name, "?", "a hole, still open"))
                continue
            if corpus in KNOWN:
                if any(c not in MINE | OTHERS | {"home", "DZ0402"} for c in codes):
                    apart["not checked"] += 1
                elif name.startswith("bad"):
                    bad += 1
                    if not new:
                        accepted.append((name, "?", " ".join(sorted(codes)) or "both"))
                else:
                    good += 1
                    if new and codes:
                        apart["good, and refused by both"] += 1
                        lines_both.append((name, new))
                    elif new:
                        refused.append((name, new))
                        lost += all(c == "DZ0436" for c, _, _, _ in new)
                    elif codes:
                        apart["good, and refused before"] += 1
                continue
            if not codes:
                good += 1
                if want & MINE:
                    bad += 1
                    if not new:
                        accepted.append((name, "?", " ".join(sorted(want))))
                elif new:
                    refused.append((name, new))
                    lost += all(c == "DZ0436" for c, _, _, _ in new)
                continue
            by_function = collections.defaultdict(set)
            for code, where, who in old:
                by_function[who].add((code, where))
            # A function of a refused program that the check there is says nothing of.
            if "none" not in by_function and corpus not in ONE_MISTAKE:
                more = [n for n in new if n[2] not in by_function]
                apart["functions refused beside"] += len({who for _, _, who, _ in more})
                if more:
                    beside.append((name, more))
            for who, found in by_function.items():
                mine = sorted(f"{c}@{w}" for c, w in found if c in MINE)
                if not mine:
                    for c in {c for c, _ in found}:
                        apart["homes" if c == "home" else "others" if c in OTHERS else "not checked"] += 1
                    continue
                # What the check there is could not follow is no mistake for that, and the new one
                # may: only where it says nothing of all the program does someone have to look.
                if all(m.startswith("DZ0436") for m in mine) and who not in flagged:
                    if new:
                        apart["followed"] += 1
                        continue
                    if name in SAFE or f"{name} {who}" in SAFE:
                        apart["safe"] += 1
                        continue
                    apart["to look at"] += 1
                    look.append((name, who, " ".join(mine)))
                    continue
                bad += 1
                if who not in flagged:
                    is_safe = corpus == "walks" and bool(SAFE_WALKS.search(who))
                    is_safe |= bool(SAFE_CLOSURES.match(CASES.get(f"{name} {who}", "")))
                    if name in SAFE or f"{name} {who}" in SAFE or is_safe:
                        apart["safe"] += 1
                    elif corpus in ONE_MISTAKE and flagged:
                        apart["elsewhere"] += 1
                    else:
                        accepted.append((name, who, " ".join(mine)))
        told = " ".join(f"{k} {v}" for k, v in sorted(apart.items()) if v)
        print(
            f"{corpus:10} {len(programs):8} {bad:6} {len(accepted):9} {good:6} {len(refused):8} {lost:5}  {told}"
            f"  ({time.time() - start:.0f} s)"
        )
        lines = [f"ACCEPTED {n} {who} {what}" for n, who, what in accepted]
        lines += [f"LOOK {n} {who} {what}" for n, who, what in look]
        for kind, found in (("BOTH", lines_both), ("BESIDE", beside)):
            for name, new in found:
                lines += [f"{kind} {name} {c} {where} {who} {text}" for c, where, who, text in new]
        for name, new in refused:
            lines += [f"REFUSED {name} {c} {where} {who} {text}" for c, where, who, text in new]
        if o.list:
            print("\n".join(lines))
        if o.out:
            Path(o.out).mkdir(parents=True, exist_ok=True)
            (Path(o.out) / f"{corpus}.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
