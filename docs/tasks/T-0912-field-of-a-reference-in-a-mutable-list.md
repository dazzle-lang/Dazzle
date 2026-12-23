---
id: T-0912
title: assigning a `&str` through `v[0]` or a `&mut &str` is C that does not compile
milestone: M12
status: done
kind: bug
area: codegen
---

**What is left** (2026-12-22, after T-0916): `v[0] = text` on a `List<&str>`, and `h = s` in `fn put(h: &mut &str, s: &str) sends s to h`: "invalid type argument of unary `*`". A `&str` is `Ref { inner: Str }`, and a `&mut &str` becomes `Ref { mutable: true, inner: Str }`, which `c_ty` reads as the view itself, `dz_str`, and not a pointer to one; so do `index_mut`'s result and a `[]T` element's. It needs a `dz_str*` there, and every place that asks `is_view` of what a reference refers to has to ask it of a `&` only. The rest of this task, reading a field of a `&T` element, is fixed.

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

**Done** (2026-12-23): what was left is T-0815's fix, a `&mut` of a view being a pointer in C, and
`tests/run/view_places` runs both programs.
