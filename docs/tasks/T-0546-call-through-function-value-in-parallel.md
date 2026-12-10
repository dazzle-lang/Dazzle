---
id: T-0546
title: A call through a function value in a parallel block checks clean, then the C backend refuses it
milestone: M19
status: open
kind: bug
area: backend
---

**Needs no input.** Found on 2026-12-10. §22.12 gives a list of systems typed `fn(w: &mut
World) lends w`, and a function value of that type is a call like any other, so a block
may run one:

```dz
fn run_both(f: fn(w: &mut World) lends w, w1: &mut World, w2: &mut World) lends (w1, w2) {
    parallel {
        f(w1)
        f(w2)
    }
}
```

`dz check` accepts it; `dz run` stops with

```
error[DZ0801]: a call in a `parallel` block other than of a function: the C backend does not build this yet
 = help: this is a gap in the compiler, not a mistake in the program: please report it
```

with no location at all. Two faults:

- **The gap.** `parallel` in the lowering matches only a call it can name; a call through a
  local of function type falls to `unsupported`. Build it as a call by name is: the
  function pointer is one more value evaluated before the block (§22.3: "every argument is
  evaluated first"), copied into the job with the arguments. A call through a `view fn` (a
  closure) the same way, with its captures.
- **The missing span.** A DZ0801 has no label, so a user cannot find the line. It should point
  at the call (`unsupported` is given no span here; give it the call's).

Test: a run test calling a list of systems, some lending, some not, each in a block, and a
`view fn` given to a block's call and called there; and the program above.

## Where the code is

| What | Where |
|---|---|
| The block's lowering, and the `unsupported` it falls to | `parallel`, `crates/dz_c/src/lower.rs` (~6727, ~6745) |
| How a call through a function value is lowered elsewhere | `crates/dz_c/src/lower.rs`, `Expr::Call` with a non-named callee |
| The rule | spec §22.3, §22.12 (function types carrying `lends`) |
| A run test to extend | `tests/run/parallel_systems/` |
