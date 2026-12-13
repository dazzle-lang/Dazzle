---
id: T-0617
title: An error message copied from another error changes once its slot is reused
milestone: none
status: done
kind: design
area: runtime
---

§9.2 keeps an error's formatted message in one of four static slots; the fifth error built
takes the oldest one's slot, and reading a message whose slot was reused panics, except in
shipping builds, which read whatever the slot now holds. Two holes:

- **A copied message is never checked.** "What is assigned to `message` is static text: …
  or another error's message", and "a message the program assigned is its own and is never
  checked against the slots". So a message copied from an error whose text is in a slot
  silently becomes another error's text, in every build, four errors later. That breaks §5.3's
  promise that a `&str` does not change.

  ```dz
  let e = parse(x) or { e -> e }      // its message is in a slot
  kept.message = e.message            // allowed, never checked again
  // four error(...) calls later, kept.message reads another error's text
  ```

- **The slots are per thread, and the spec does not say so.** The runtime's slots are
  `_Thread_local`, and the stale-read check compares only with the reading thread's own. An
  error a `parallel` worker made and another thread reads later is never checked, and reads a
  buffer the worker may be rewriting.

**The direction the user took, 2026-12-13, if it does not slow programs down meaningfully:**
an error's message is data like a `String`'s, placed in the error's home by the rules that
place any value (§14.6), with no slots. `Error` gets a drop and is no longer plain data, a
message is a view of its error that ties hold as they hold any field's, and an error handed
to another thread goes where a `String` handed over would. An error's location needs no slot
either: since T-0625 it is the address of `#location`'s constant. To measure before it is
settled: `bench_ab` over the bench suite, and a program that makes an error on most passes
of a hot loop (`parse_int(s) or 0` over mostly bad text), against the slots.

**Measured, 2026-12-13** (Linux, x86-64, optimised build, median of 7 alternating runs; not
measured on Windows). A loop of 5,000,000 passes, nine in ten making an error whose message
says which text was bad, the caller reading its length. The placed versions are written by
hand as a `Failure` struct owning a `String`, which `dz placements` puts in each pass's
region, as the design would place an error's message:

| Version | Time | Instructions | Peak |
|---|---|---|---|
| the four slots, as now | 70.7 ms | 1.95 G | 9.1 MiB |
| placed, the message built by `format!` | 137.6 ms (+95%) | 2.06 G | 9.1 MiB |
| placed, the message sized first and written once | 94.8 ms (+34%) | 1.86 G | 9.1 MiB |
| Rust, `Result<i64, Failure>` with a `format!`ed `String` (`malloc` each) | 98.0 ms | 2.28 G | 9.1 MiB |

The profile of the `format!` version: 20% in `ScopeArena::alloc_slow`, the first allocation
of the region each pass opens, and 12% in `Formatter::finish` and the frees of a `String`
that grows. `error(...)` would format into a block sized once, as the slots do, so the sized
row is what it would cost: about 5 ns more per error, the region a pass opens for its first
allocation. A program that makes no error pays nothing of this; the bench suite's two
programs with `!->`, `expr` and `json`, make errors only on bad input.

**Settled, 2026-12-13 (the user's call): build it.** The slots kept errors from being held in
a list at all, which placed messages allow, and an error is most often a one-time thing.

**Built, 2026-12-13 (r273).** `Error` is `std`'s struct `{ code: u32 = 0, message: String,
location: SourceLocation }` (`core/error.dz`), and its message is placed where the caller
keeps the error (§9.2, §14.6). The slots, their stamp check, the runtime's own formatter and
DZ0435 are gone; `error(...)` formats as `format!` does, so any `Format` argument goes. An
`Error` is 40 bytes on a 64-bit target. `docs/log/r258-findings.md` says how each stage
places, drops and lowers it.

Measured as above, with the real `error(...)`:

| Version | Time | Instructions | Peak |
|---|---|---|---|
| the four slots | 70.7 ms | 1.95 G | 9.2 MiB |
| `error(...)` as built, first | 133.5 ms (+89%) | 2.08 G | 9.2 MiB |
| and with `format!` of text alone skipping the `Formatter` | 84.7 ms (+20%) | 1.63 G | 9.2 MiB |
| and the message written by a cold function, as landed | 90.3 ms (+26%) | 1.71 G | 9.2 MiB |
| Rust, as above | 98.0 ms | 2.28 G | 9.2 MiB |

The `Formatter` was the cost: `format!` zeroed its 600 bytes and made three calls for each
message. A `format!` whose placeholders are all a `str` or a `String` with no spec now
reserves its text's length once and appends each piece, with no `Formatter`, for every such
`format!`, not only an error's. What placement adds is the 3 ns left, the first allocation of
the region each pass opens; the cold function that writes the message (`cold_text`) adds
one call, about 1 ns, and keeps the failing path out of the functions that may fail, which
`json` needs.

**`bench_ab --instructions`, 2026-12-13** (Linux, clang, median of 7 runs a side, against
d876e64d; not measured on Windows, whose pins CI holds):

| program | ms before | ms after | MiB before | MiB after | faults before | faults after | Minstr before | Minstr after | |
|---|---|---|---|---|---|---|---|---|---|
| astar | 302.0 | 303.0 | 9.7 | 9.7 | 4390 | 4391 | 3320.9 | 3320.9 | |
| double_buffer | 721.8 | 725.1 | 10.7 | 10.7 | 3903 | 3904 | 11057.8 | 11057.8 | |
| double_buffer run | 723.2 | 720.7 | 7.5 | 7.5 | 2373 | 2373 | 11056.4 | 11056.4 | |
| ecs | 121.2 | 121.3 | 1.9 | 1.9 | 134 | 135 | 3091.5 | 3091.5 | |
| ecs_frames | 225.6 | 227.4 | 11.0 | 10.8 | 2537 | 2537 | 4368.8 | 4368.8 | |
| ecs_frames fresh alone | 230.7 | 230.9 | 10.2 | 10.2 | 2290 | 2289 | 4317.9 | 4317.8 | |
| ecs_frames kept lent | 224.1 | 216.4 | 9.6 | 9.6 | 2162 | 2162 | 4237.1 | 4237.1 | |
| ecs_frames kept alone | 225.1 | 224.2 | 9.0 | 9.0 | 1996 | 1996 | 4234.9 | 4234.9 | |
| ecs_frames fresh buffered | 222.7 | 224.1 | 10.5 | 10.5 | 2362 | 2362 | 4187.6 | 4187.5 | |
| ecs_frames kept buffered | 222.2 | 221.3 | 10.5 | 10.6 | 2345 | 2346 | 4178.3 | 4178.2 | |
| expr | 93.0 | 92.2 | 86.5 | 87.4 | 3256 | 3512 | 1027.7 | 1033.7 | instructions worse |
| frame | 184.5 | 184.9 | 2.8 | 2.7 | 396 | 396 | 2815.3 | 2815.3 | |
| frame_systems | 3127.6 | 3125.1 | 21.2 | 21.2 | 6780 | 6779 | 39621.8 | 39621.8 | |
| frame_temps | 224.4 | 223.9 | 5.6 | 5.6 | 1921 | 1919 | 5116.2 | 5116.2 | |
| generics | 476.7 | 477.3 | 15.6 | 15.6 | 2160 | 2160 | 3842.0 | 3842.2 | |
| json | 126.1 | 125.9 | 151.0 | 151.1 | 5597 | 5597 | 1712.2 | 1700.8 | instructions better |
| load_once | 71.6 | 71.2 | 125.7 | 125.6 | 4615 | 4614 | 808.4 | 808.4 | |
| nbody | 254.7 | 258.3 | 2.2 | 2.1 | 246 | 247 | 27852.5 | 27852.5 | |
| parse_then_build | 174.0 | 174.2 | 171.9 | 171.2 | 35960 | 36004 | 2871.7 | 2871.7 | |
| raytrace | 466.4 | 467.8 | 3.2 | 3.4 | 483 | 481 | 5505.6 | 5505.6 | |
| short_threads | 378.4 | 377.6 | 2.0 | 1.9 | 110 | 111 | 330.2 | 330.3 | |
| words | 114.4 | 114.4 | 27.7 | 27.7 | 2267 | 2267 | 1624.0 | 1624.0 | |

- **`expr`, instructions +0.6%**, under the 1% that counts as worse: it fails some of its
  statements on purpose, and each failure now writes its message, "division by zero" past a
  `String`'s fifteen bytes, into memory, where the slots wrote it into static storage. Its
  time is unchanged. Its peak and faults are not worse: base and head alike land, run by run,
  on one of two modes, about 88.5 MiB with 3,255 faults or 90 MiB with 3,640 (`measure`, ten
  runs each), which the medians of seven caught differently; this system's pins already
  record the spread, 88524..90356 KiB and 3232..3688 faults.
- **`json`, instructions -0.7%**: `format!` of text alone skips the `Formatter`.
- `bench_pins`: no pins exist for Linux; Windows' are held by CI, and not measured here.

Found on 2026-12-12 by a review of the spec for safety holes, after a Reddit review of the
0.4 docs.

## Where the code is

| Where | |
|---|---|
| `crates/dz_project/src/std/core/error.dz` | the `Error` struct |
| `crates/dz_check/src/lib.rs`, `error_ty`, `lower_path_type` | `Error` named anywhere, a prelude declaration |
| `crates/dz_check/src/check.rs`, `error_call` | `error(...)` as a literal of `Error` |
| `crates/dz_check/src/check.rs`, `format_macro` | `format!` of text alone, with no `Formatter` |
| `crates/dz_flow/src/placement.rs`, `error_fate`, `both`, `holds_allocator`, `error_returned_at_once` | where a call that may fail is placed |
| `crates/dz_flow/src/ties/body.rs`, the `Or` and `Builtin` arms, `kept_each_pass` | the region check of an error |
| `crates/dz_c/src/lower.rs`, `or_expr`, `or_failure`, `drops_error`, `writes_local` | dropping an error an `or` does not keep |
| `crates/dz_c/src/lower.rs`, `rehome_error`; `std/core/passed_message.dz` | `or return` copying a message out of memory the body frees |
| `crates/dz_c/src/lower.rs`, `cold_text`, `self_contained` | an error's message written by a cold function |
| `crates/dz_c/src/glue.rs`, `default_value` | a location's default, `dz_loc_none` |
| `tests/run/error_ring`, `tests/run/error_owned` | errors kept, propagated, built and sent |
| `docs/spec/09-errors-and-absence.md`, §9.2 | the rule |
