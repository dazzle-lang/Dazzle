---
id: T-0911
title: a view assigned into a view struct's field or an array's element is not followed
milestone: M12
status: done
kind: bug
area: ownership
---

Found on 2026-12-22, doing T-0910. **Safe code reads freed memory**, in 0.5 as well:

```dazzle
let mut s = String("abc")
let mut h = Look{ text: "" }        // a view struct
h.text = s.as_str()
s.push_str("a long tail of text to move it")
println!("{}", h.text)              // freed: accepted, and prints garbage
```

So does `h[0] = s.as_str()` on a local array, and either of them with a value of an inner block. A tuple's part, `t.0 = …`, is followed.

## Where the code is

- `crates/dz_flow/src/ties/body.rs`, `stmt_inner`, `StmtKind::Assign`: a whole local and a tuple's part take the new value's views; any other target goes on to the kills and the views are dropped on the floor

**Done** (2026-12-22, r329): a local that can hold views keeps what is stored in any part of it: a view struct's field, an array's element, a field in either however deep, the target of a `&mut`, and what a call's `sends` hands it (`stored_in_part`, `hold`). `list.push(view)` was followed this way already, for a list alone. A view copied out of a part, `row[0]` or `outer.look.text`, points where the part's did: it was taken to point into the array or the struct, so a kill of the text did not end it.

A function that stores a view in its caller's view struct has to say so, `sends s to h`, as one that pushes to a caller's list does (`DZ0421`).

**What it refuses though it is right**: a view struct with two view fields holds what both hold together, so one field given something shorter-lived, then given something else, still ends the whole. Where only one field can hold a view, a new one replaces the old. Telling fields apart would take `parts` for structs, as tuples have.

Tests: `tests/errors/view_stored_in_a_part` (11 uses of freed memory, 1 missing `sends`), `tests/run/views_in_parts`. No project in the repository is refused, and nothing in `std` needed a change.
