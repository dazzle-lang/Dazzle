---
id: T-0985
title: A default left out of a call through a trait reference is missing in the C when the method has a body
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-23
---

Found by `tools/fuzz_mix.py` (T-0984): C that no compiler takes.

```dz
trait Holds {
    fn both(&self, times: i32 = 2) -> i32 {
        return times
    }
}

fn through(x: &Holds) -> i32 {
    return x.both()
}
```

A call through a `&Holds` looked for the defaults only where a method without a body keeps them, so with a
body the argument was missing from the C. And a default skipped by naming a later argument,
`x.repeat(times: 1)`, was "not built yet" through a trait reference, with a body or without.

**Done** (2026-12-23): the call finds them as a direct call does. Test: `tests/run/default_bodies`.

## Where the code is

| What | Where |
|---|---|
| a call through a trait reference | `dyn_call`, `crates/dz_c/src/lower.rs` |
| where a trait method's defaults are | `trait_body`, the same file |
