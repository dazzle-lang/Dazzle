---
id: T-0912
title: a field of `v[0]`, for a `mut` list of references, is C that does not compile
milestone: M12
status: open
kind: bug
area: codegen
---

Found on 2026-12-22, doing T-0910. Valid code, a C error in what `dz` writes:

```dazzle
let k = Name{ text: String("k") }
let mut v = List<&Name>()
v.push(&k)
println!("{}", v[0].text)
```

GCC: "`…index_mut(…)` is a pointer to pointer; did you mean to dereference it". `index_mut` gives `&mut &Name`, two pointers, and the field is read through one. Without `mut` it is `index`, and compiles.

Assigning through such a pair of pointers fails the same way: `v[0] = text` on a `List<&str>`, and `h = s` in `fn put(h: &mut &str, s: &str) sends s to h`: "invalid type argument of unary `*`".

## Where the code is

- `crates/dz_c/src/lower.rs`: `field`, and `index` for a container's `index_mut`; `ref_to_ref` is how `Deref` tells the case
