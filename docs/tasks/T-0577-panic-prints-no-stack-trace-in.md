---
id: T-0577
title: A panic prints no stack trace in a debug build, as §9.8 and §16.4 say it does
milestone: none
status: done
kind: feature
area: runtime
---

Spec §9.8 and §16.4 say a panic prints a stack trace in a debug build. `dz run` prints the
message and the location, then aborts; the runtime's `dz_panic_at` has no trace. Either build
it or take the promise out of the spec.

**Built (2026-12-13).** A shadow stack, a debug build's only: each lowered function, closures
included, links a `dz_trace_frame` (its `dz_trace_site`, Dazzle name and file, and its line)
on the thread-local `dz_trace_top` at entry and unlinks it at each way out, through the
profiler's exit-finding, now `wrap_exits`; each Dazzle statement stores its line. `dz_abort`,
which every panic ends in, prints the chain, innermost first, 64 frames and a count of the
rest. Portable to every C compiler, TCC included, with no debug information or symbolizer,
which `backtrace()` and `CaptureStackBackTrace` would need and which give C names. A value's
body has no frame, and the C functions lifted out of a body (a cold panic block, a text
builder, a parallel pass) write no lines, having no frame of their own. An optimised build
emits none of it. `run.rs`'s `a_debug_panic_prints_each_function_and_its_line` holds it.

| Where | |
|---|---|
| `crates/dz_c/src/runtime.rs` | `dz_trace_frame`, `dz_trace_top`, `dz_write_trace`, `dz_abort` |
| `crates/dz_c/src/lower.rs` | `Lower::trace`, `line_of`, `wrap_exits` (and `time_body` over it), the frame in `function` |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

**Settled (2026-12-13, the user):** build it. A debug build's panic prints the stack, each
frame by its Dazzle function and line, always, as §9.8 and §16.4 say (Rust prints one only
with `RUST_BACKTRACE=1`).
