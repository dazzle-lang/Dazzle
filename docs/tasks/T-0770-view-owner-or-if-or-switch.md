---
id: T-0770
title: A view of an owner an `or`, an `if` or a `switch` hands on is kept past its statement
milestone: M3
status: done
kind: bug
area: flow
---

Found 2026-12-21 by the session that built T-0088, and accepted by `dz check`:

```dz
let v = (maybe() or String("c")).as_str()
println!("{}", v)      // the `String` was dropped at the end of the line above
```

`viewed_temporary`, which refuses a kept view of a temporary (`DZ0407`, spec §6.5), listed a
call, a literal and a tuple as what a statement makes, and not the expressions that hand an
owner on. The same list, for `&` (T-0767), had missed `format!`: `kept.push(&format!(…))` in an
inner block, read after it.

## Done (2026-12-21, r306)

Both lists have them. A branch whose value is a reference, `(map.get(k) or &other).len()`, is
no owner and is as it was. Tests: `tests/errors/view_of_a_branch_kept.dz` and
`tests/errors/temporary_format_kept.dz`.

## Where the code is

| What | Where |
|---|---|
| a kept view of a temporary | `crates/dz_flow/src/lib.rs`, `kept_view`, `viewed_temporary` |
| what `&` holds to the end of its block | `crates/dz_flow/src/ties/held.rs`, `made` |
