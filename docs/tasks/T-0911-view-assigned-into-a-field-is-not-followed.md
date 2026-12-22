---
id: T-0911
title: a view assigned into a view struct's field or an array's element is not followed
milestone: M12
status: open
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
