---
id: T-0650
title: An edit that moves lines in a leaf module costs an incremental build 2.1 s where a constant's edit costs 0.6 s
milestone: none
status: done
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

## Done (2026-12-14)

Three things were redone, each for every module:

- **Every module counted as changed.** The hash of every generic body's placement
  (`templates`) held each site's span, so a moved line changed it. `BodyPlacement::fingerprint`
  leaves spans out: the C reads a site by its call, and lines reach the C through the sources
  and the interface.
- **Every body was placed.** `Records::plan` placed everything once any interface changed.
  An interface now has three hashes (`Hashed`): `declared`, its text without lines, which must
  match for a plan at all; `positioned`, with the lines of what may reach any module's C (a
  macro, a `#if` among a type's members), which reaches every module above; and `copied`, the
  lines of what is lowered into instances (generic items, traits, default arguments, field
  defaults, a type's constants). `Records::following` works out who follows from those, once,
  for planning and choosing.
- **Every module above was lowered.** A `copied` change reaches only the modules whose own
  functions reach that module's instances in the last build's pieces (`Pieces::cites`, one
  walk by strongly connected components over all modules, done only when such a line moved,
  with the store it reads handed on to the build).

A location is now named by its C function and its place among that function's locations, not
its line, so a line that moves locations below it changes their texts alone. A location named
again in one function stays one constant; one that would clash with another value is named by
its value. `root_body_grows_again` stays `fast: None`, and its comment says why. This task
expected otherwise, but its edit adds a `%`, which has a location of its own, and the
constructor's temporaries are numbered again: both change the constructor's shape, whatever
locations are named by. `root_body_grows_a_comment` is the edit that moves lines and adds
nothing, held to `Some(true)`, and `defaults_move` moves a default argument, a field default and
a type's constant that each have a location. With `cites` ignored, the three scenarios with a
generic that moves fail.

Measured on Linux, release `dz`, `dz build --debug`, the 100-module project, against `a6ef1a69`
(the machine busy; medians of five, alternating). Not measured on Windows.

| build | before | after |
|---|---|---|
| a line added in `m099`'s `Part99_1::score`, above `Shelf99<T>` | 2.04 s | 0.83 s |
| the same in `m000`, which every module imports | 2.05 s | 0.85 s |
| a comment line added there (emit C) | 2.04 s (636 ms) | 0.71 s (16 ms) |
| a constant in `m099` | 0.81 s | 0.82 s |
| whole, no records | 2.03 s | 2.05 s |

The whole build's `dz c` runs 16.339 G instructions before and 16.346 G after (the roguelike's:
7.125 and 7.128 G). Naming locations by function costs about 0.6% of that; the rest of the
change gives it back. There are more location constants, as a generic's instances no longer
share theirs: 1747 to 1922 in the roguelike (C 0.3% larger) and 13905 to 16412 in the
100-module project (C 0.8% larger). What is left of a line's edit is placement's 120 ms, the
store read and `cites` walked, and the root's own work.

## Where the code is

| What | Where |
|---|---|
| What an interface holds, its three hashes, and which lines are copied | `crates/dz/src/reuse.rs`: `interface`, `Hashed`, `At`, `Interface::item`, `members`, `signature`, `copied_only` |
| Which modules an interface's change reaches | `crates/dz/src/reuse.rs`: `Records::following`, used by `Records::plan` and `Records::select` |
| Which modules reach which modules' instances, in the last build's pieces | `crates/dz_c/src/pieces.rs`: `Pieces::cites`, `Sccs`, `Reach` |
| A body's placement, compared without its spans | `crates/dz_flow/src/placement.rs`: `BodyPlacement::fingerprint` |
| A location's name | `crates/dz_c/src/lib.rs`: `Gen::location`; `crates/dz_c/src/lower.rs`: `Lower::location` |
| The edit corpus's scenarios for it | `crates/dz/tests/incremental.rs`: `root_body_grows_again`, `root_body_grows_a_comment`, `defaults_move` |
| The project and the edit | `tools/bench_scale.py`: `dz_module`; `Part{i}_1::score`, `Shelf{i}<T>` |
