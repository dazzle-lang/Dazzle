---
id: T-1363
title: A method that returns a reference through a view struct in a view struct ties its result to nothing
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

**Critical.** Found 2026-12-26 by an outside review of the project. Safe code, accepted, that reads freed memory: `-7` for `42`.

```dz
view struct Cursor { pub items: &List<i32> }
view struct Reader {
    pub cur: Cursor
    pub fn first(&self) -> &i32 in self.cur.items@items { return &cur.items[0] }
}
let n = r.first()
xs.clear()
xs.shrink_to_fit()
println!("{}", n)
```

The first field a clause names was taken for what the view struct views, and the rest of the path put after the list: `xs.items@items`, a place that
does not exist, so nothing ended it. The clause is the one `dz fix` writes. A free function with the same clause was refused, and so was every other way
to keep the inner one but by value. 0.5.0 has it too.

## Built

- The steps through what is held by value, a view struct, a tuple, an optional or a container, are taken off until the path is at a reference or a slice.
- Through a reference to a view struct, the path goes on into what that one views, as a kill does.
- `tools/fuzz_held.py`: view structs kept in others, in eight ways and to any depth. The other generators keep none in another, which is why none found it.

## Where the code is

| What | Where |
|---|---|
| a clause through a view struct's field | `through_view_field` in `crates/dz_flow/src/ties/body/views.rs` |
| the tests | `tests/errors/view_struct_in_a_view_struct.dz`, `tests/run/methods_of_kept_view_structs`, `tools/fuzz_held.py` |
