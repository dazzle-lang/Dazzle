---
id: T-0650
title: An edit that moves lines in a leaf module costs an incremental build 2.1 s where a constant's edit costs 0.6 s
milestone: none
status: open
kind: bug
area: incremental
---

Found while building T-0424 (2026-12-14), on the 100-module scale project
(`tools/bench_scale.py`), release `dz`, `dz build --debug`:

| the edit in `m099`, a leaf only the root imports | placement | ownership | emit C | total |
|---|---|---|---|---|
| a constant in `touch99`'s body | — | — | 12 ms | 0.63 s |
| a line added to `Part99_1::score`'s body (line 86), above `Shelf99<T>` | 208 ms | 418 ms | 645 ms | 2.10 s |
| a line added to `touch99`'s body (line 437), below every generic | — | 70 ms | 149 ms | 0.80 s |

Both edits are inside the body of a function that is not generic, so neither should reach
another module's C beyond its `#line`s. The second also moves every line below it, and
`Shelf99<T>` (line 391) is below it. A generic item's line is part of its module's interface
(`reuse.rs`'s `Interface::item`: `whole(item.span, true)`), because its `#line`s reach the C of
every module that instantiates it. So the interface changes and the root is affected. What it
costs is about a whole build's placement and ownership, though, not the root's alone, so
something more is redone, for example `Records::select` returning `None` (every module) when
what the placed modules answer, or `shared`, differs. A body that grows by a line is the most
common edit there is, so this is the incremental build's usual case, not its exception.

What to find out first is which modules the build places, checks and lowers again, and why
more than the root. Then the remedy is probably one of these:

- Leave a generic's line out of the interface and put its `#line`s into the instantiating
  modules' C as the pieces' texts. T-0424's layout already moves texts without lowering
  again.
- Count the line only for the modules that instantiate the generic.

Emit C has the same problem on its own, in a smaller way. T-0424's fast way puts only an
edit's texts into the files, but only when the pieces keep their names. A location constant
is named by a hash of what it says (`dz_c::Gen::location`: file, function, line, column), so
every location below a moved line gets a new name. The edit then puts the files together
whole: 149 ms instead of 12, all of the second row's extra cost. Naming a location by something its line is not part of
(its function and its place among that function's locations, say), with its value as its
text, would let such an edit put texts in too. Measure what it costs in constants, since
locations with the same value would no longer be one constant per file.

The edit corpus's `root_body_grows_again` (`crates/dz/tests/incremental.rs`) is this edit in
the root. It says `fast: None` because the edit does not put only its texts in today. Once the
edit lowers only its own module, make it `Some(true)`.

## Where the code is

| What | Where |
|---|---|
| What an interface holds, and the line of a positioned item | `crates/dz/src/reuse.rs`: `interface`, `Interface::item`, `Interface::whole` |
| Which modules an edit affects; `None` is every module | `crates/dz/src/reuse.rs`: `Records::select`, `depends_on_any` |
| The project and the edit | `tools/bench_scale.py`: `dz_module`; `Part{i}_1::score`, `Shelf{i}<T>` |
