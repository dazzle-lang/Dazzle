---
id: T-1484
title: A constructor's first assignment of a field dropped a value that was never there
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-27
---

Found 2026-12-27 by the audit of large programs: a widget tree that counts what is alive ended at -12.

```dz
struct Handle {
    pub id: i32

    pub Handle(id: i32) { self.id = id }
}

impl Drop for Handle {
    fn drop(&mut self) { println!("close {}", id) }
}

struct Window {
    pub handle: Handle

    pub Window() { handle = Handle(7) }          // printed "close 0"
}
```

`Handle` has no default, so §6.2 has the constructor assign the field before anything reads it, and no `Handle` was there to
drop. Its `drop` ran on zeros all the same: a handle 0 closed, a count one too low. So for a tuple, an array and a struct that hold
one, a field of a base with no constructor, and a `T` given such a type. T-0263 left out such a field's default only where the
default runs code the program can see, and a type with no default has none.

**Done** (2026-12-27): the first assignment of a field whose type has no default builds it, whatever is before that statement,
and what other parts of the field would have as defaults is not built first either.

**Not done:** where a branch before it assigns the field too, `if a { handle = Handle(1) }` and then `handle = Handle(2)`, that
first `drop` of zeros still runs: a value may be there or not, and telling needs a flag. A `clone` has the same question, T-1485.

## Where the code is

| What | Where |
|---|---|
| the fields | `ctor_first` in `crates/dz_c/src/lower/calls.rs`, beside `ctor_opening` |
| used | the constructor's start in `crates/dz_c/src/lower.rs`, `ctor_init_targets`; the assignment in `lower/assign.rs` |
| what has no default | `TypeTable::missing_default` in `crates/dz_check/src/lib.rs` |
| the test | `tests/run/constructor_builds_once` |
