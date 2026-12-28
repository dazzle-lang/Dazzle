---
id: T-1526
title: Three sanitizer builds of a fuzzer failed once, and not again
milestone: M12
status: done
kind: bug
area: testing
filed: 2026-12-28
---

`tools/fuzz_kills.py --count 400 --seed 122901`, run on Windows beside two other fuzzers by a compiler built a minute before, said `unbuilt` of all
three programs it builds with `-fsanitize=address,undefined`. Each builds and runs by itself, and the message was cut to a blank line, so
what failed is not known.

**What was tried, with no failure:** the same three fuzzers together again, twice; `dz build` four at a time, 184 times with new C flags and 20
with the sanitizers'; with an empty cache folder each round, 164 builds and 1,068 checks; and the fuzzer alone, six times.

**What it was, as far as can be told:** the run had been given 115 s with `timeout`, which on Windows ends the compilers a script started before the
script, and the script then takes what they left for an answer. `tools/fuzz_tools.py` cut off at 55 s said a program was damaged (seed 236) that a
whole run finds nothing wrong with. The failure of `fuzz_kills.py` itself was not made again.

**What was done.** `fuzz_kills.py` says the exit code and the end of what was written. `fuzz_tools.py` no longer takes a `dz check` that was
stopped for one that found no errors.
