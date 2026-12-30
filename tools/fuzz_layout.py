#!/usr/bin/env python3
"""Random C structs, held to C: their size, their alignment and their members, both ways.

A struct of a C header is C's in the generated C, but Dazzle has its own idea of it: `sizeof` and
`alignof`, a literal, a member read, a copy in an array, and a value given to a function and to a
callback. This writes headers of random structs, of numbers of every width, `bool`, `char`, enums,
text, arrays, bit-fields, structs inside structs and packed ones, and a program that makes each, asks
C whether it is what was written, and asks C for its size.

    cargo build --release -p dz
    python3 tools/fuzz_layout.py --count=20                    # the C compiler `dz` picks
    python3 tools/fuzz_layout.py --count=20 --cc=clang,gcc     # each of these
    python3 tools/fuzz_layout.py --seed=41 --print             # one program and its header

It prints each program that says anything but `done`, and leaves it in `target/fuzz_layout/<seed>/`.
"""
import argparse
import os
import random
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

EXE = ".exe" if os.name == "nt" else ""
ROOT = Path(__file__).resolve().parent.parent
MANIFEST = """[module]
name    = "layout"
sources = ["src/**/*.dz"]

[dependencies]
std = { open = true }
c   = { cpp = "c" }

[cpp.libs.c]
include_dirs = ["."]
import       = ["lib.h"]
sources      = ["lib.c"]
keeps        = []
thread_safe  = true
"""

# A C type, a value of it in Dazzle, and the same in C.
NUMBERS = [
    ("signed char", "-5", "-5"),
    ("unsigned char", "200", "200"),
    ("short", "-300", "-300"),
    ("unsigned short", "60000", "60000"),
    ("int", "-70000", "-70000"),
    ("unsigned", "4000000000", "4000000000u"),
    ("long long", "-5000000000", "-5000000000ll"),
    ("unsigned long long", "9223372036854775813", "9223372036854775813ull"),
    ("float", "1.5", "1.5f"),
    ("double", "-2.25", "-2.25"),
    ("char", "65", "65"),
    ("size_t", "77", "77"),
    ("long", "-9", "-9"),
    ("int32_t", "11", "11"),
    ("uint8_t", "12", "12"),
]
OTHERS = [("bool", "true", "true"), ("enum Col", "c::Col::RED", "RED"), ("const char *", '"hey"', None)]


def struct(rng, k, made):
    """The `k`th: its declaration, its members in a literal, what C checks and what Dazzle does."""
    packed = rng.choice([1, 2, 4]) if rng.random() < 0.2 else 0
    fields, given, in_c, in_dz = [], [], [], []
    for i in range(rng.randint(1, 6)):
        name, pick = f"m{i}", rng.random()
        if made and pick < 0.2:
            inner = rng.choice(made)
            fields.append(f"S{inner} {name};")
            given.append(f"{name}: v{inner}")
            in_c.append(f"same{inner}(s.{name})")
        elif pick < 0.35 and not packed:
            unsigned = rng.random() < 0.5
            base = rng.choice(["unsigned", "unsigned char", "unsigned long long"] if unsigned else ["int", "signed char"])
            width = rng.randint(1, 8 if "char" in base else 12)
            value = (1 << width) - 1 if unsigned else -(1 << (width - 1))
            fields.append(f"{base} {name} : {width};")
            given.append(f"{name}: {value}")
            in_c.append(f"s.{name} == ({value})")
            in_dz.append(f"r.{name} == {value}")
        elif pick < 0.5:
            c, dz, value = rng.choice(NUMBERS)
            length = rng.randint(1, 5)
            fields.append(f"{c} {name}[{length}];")
            given.append(f"{name}: [{', '.join([dz] * length)}]")
            in_c += [f"s.{name}[{j}] == ({value})" for j in range(length)]
            # A packed struct's array is no value of its own (spec §15.2).
            if not packed:
                in_dz.append(f"r.{name} == [{', '.join([dz] * length)}]")
        else:
            c, dz, value = rng.choice(NUMBERS + OTHERS)
            fields.append(f"{c} {name};")
            given.append(f"{name}: {dz}")
            in_c.append(f"s.{name} == ({value})" if value else f"s.{name}[1] == 'e'")
            if value:
                in_dz.append(f"r.{name} == {dz}")
    decl = f"typedef struct S{k} {{ {' '.join(fields)} }} S{k};"
    if packed:
        decl = f"#pragma pack(push, {packed})\n{decl}\n#pragma pack(pop)"
    return decl, given, in_c, in_dz


def program(seed, structs):
    rng = random.Random(seed)
    h = ["#ifndef LIB_H", "#define LIB_H", "#include <stdbool.h>", "#include <stddef.h>", "#include <stdint.h>"]
    h.append("enum Col { RED = -1, GREEN = 7, BLUE = 900 };")
    c = ['#include "lib.h"']
    fns, main = [], []
    for k in range(structs):
        decl, given, in_c, in_dz = struct(rng, k, list(range(k)))
        h.append(decl)
        h.append(f"size_t size{k}(void);\nsize_t align{k}(void);\nbool same{k}(S{k} s);\nbool at{k}(const S{k} *s);")
        h.append(f"bool among{k}(int a, S{k} s, double b);\nbool second{k}(const S{k} *s);")
        h.append(f"S{k} twice{k}(S{k} (*f)(S{k} s), S{k} s);")
        c.append(f"size_t size{k}(void) {{ return sizeof(S{k}); }}")
        c.append(f"struct A{k} {{ char c; S{k} s; }};\nsize_t align{k}(void) {{ return offsetof(struct A{k}, s); }}")
        c.append(f"bool same{k}(S{k} s) {{ return {' && '.join(in_c)}; }}")
        c.append(f"bool at{k}(const S{k} *s) {{ return same{k}(*s); }}")
        c.append(f"bool among{k}(int a, S{k} s, double b) {{ return a == 3 && b == 4.5 && same{k}(s); }}")
        c.append(f"bool second{k}(const S{k} *s) {{ return same{k}(s[1]); }}")
        c.append(f"S{k} twice{k}(S{k} (*f)(S{k} s), S{k} s) {{ return f(f(s)); }}")
        fns.append(f"fn back{k}(s: c::S{k}) -> c::S{k} {{\n    return s\n}}\n")
        read = f"\n    if !({' && '.join(in_dz)}) {{\n        println!(\"a member read in Dazzle: S{k}\")\n    }}" if in_dz else ""
        fns.append(
            f"fn check{k}(v: c::S{k}) {{\n"
            f"    if sizeof(c::S{k}) != c::size{k}() || alignof(c::S{k}) != c::align{k}() {{\n"
            f"        println!(\"the layout: S{k}, {{}} and {{}}, {{}} and {{}} in C\", sizeof(c::S{k}), alignof(c::S{k}), c::size{k}(), c::align{k}())\n    }}\n"
            f"    if !c::same{k}(v) || !c::at{k}(&v) || !c::among{k}(3, v, 4.5) {{\n        println!(\"a value given to C: S{k}\")\n    }}\n"
            f"    let two = [c::S{k}{{}}, v]\n"
            f"    if !c::second{k}(&two[0]) {{\n        println!(\"an element: S{k}\")\n    }}\n"
            f"    let r = c::twice{k}(back{k}, v)\n"
            f"    if !c::same{k}(r) {{\n        println!(\"through a callback: S{k}\")\n    }}{read}\n}}\n"
        )
        main.append(f"    let v{k} = c::S{k}{{ {', '.join(given)} }}\n    check{k}(v{k})")
    h.append("#endif")
    main = "on start() {\n" + "\n".join(main) + "\n    println!(\"done\")\n}\n"
    return "\n".join(h) + "\n", "\n".join(c) + "\n", "\n".join(fns) + "\n" + main


def run(args, seed):
    """What each compiler's program said that was not `done`, or nothing."""
    header, lib, text = program(seed, args.structs)
    dir = Path(args.work) / str(seed)
    shutil.rmtree(dir, ignore_errors=True)
    (dir / "src").mkdir(parents=True)
    for name, body in [("dazzle.toml", MANIFEST), ("lib.h", header), ("lib.c", lib), ("src/main.dz", text)]:
        (dir / name).write_bytes(body.encode("utf-8"))
    bad = []
    for cc in args.cc.split(",") if args.cc else [None]:
        for more in [[], ["--release"]]:
            cmd = [args.dz, "run", str(dir), *(["--cc", cc] if cc else []), *more]
            got = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            out = got.stdout.decode("utf-8", "replace").replace("\r\n", "\n")
            err = got.stderr.decode("utf-8", "replace")
            if got.returncode != 0 or out != "done\n" or "warning:" in err:
                bad.append(f"{seed}, {cc or 'the default compiler'} {' '.join(more)}: exit {got.returncode}\n{(out + err)[:2000]}")
    if not bad:
        shutil.rmtree(dir, ignore_errors=True)
    return bad


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--seed", type=int, default=1, help="the first program's")
    p.add_argument("--count", type=int, default=1, help="how many programs")
    p.add_argument("--structs", type=int, default=25, help="how many structs in each")
    p.add_argument("--cc", default="", help="C compilers, `clang,gcc,cl`; none is the one `dz` picks")
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--dz", default=str(ROOT / "target" / "release" / f"dz{EXE}"))
    p.add_argument("--work", type=os.path.abspath, default=str(ROOT / "target" / "fuzz_layout"))
    p.add_argument("--print", action="store_true", help="write the first program and its header, and run nothing")
    args = p.parse_args()
    args.dz = str(Path(args.dz).resolve())
    if args.print:
        header, lib, text = program(args.seed, args.structs)
        print(f"// lib.h\n{header}\n// lib.c\n{lib}\n// src/main.dz\n{text}")
        return 0
    failed = 0
    with ThreadPoolExecutor(args.jobs) as pool:
        for bad in pool.map(lambda s: run(args, s), range(args.seed, args.seed + args.count)):
            failed += bool(bad)
            for said in bad:
                print(said)
    print(f"{args.count} programs of {args.structs} structs, {failed} wrong")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
