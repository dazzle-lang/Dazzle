---
id: T-1656
title: a view struct's method cannot give back a view of its own list with in self@*
milestone: none
status: open
kind: bug
area: flow
filed: 2027-01-02
---

Valid code refused, in 0.6.0 too. Found 2027-01-01 while writing other programs.

```dz
view struct Order {
    pub xs: List<i32>
    pub by: view fn() -> i32

    pub fn items(&self) -> &[]i32 in self@* {
        return xs[..]
    }
}
```

```
error[DZ0414]: this points into `self.xs@items`, and the signature says `in self@*`
  = help: … write `in self@*` to say that it is anywhere under `self` (spec §6.7)
```

The help says to write what is written. `@*` is anywhere under a place, what it owns included (§6.7), and `self.xs@items` is under `self`.
The same struct without the view field, a plain `struct`, is accepted. It is refused with a `&i32` or a slice for the view field as well, with
`&xs[0]` or `xs.as_slice()` for `xs[..]`, and for a trait's function declared `in self@*`.

Not known: whether the spec means it otherwise for a view struct, whose `self@*` may be read as what its views point at. If it does, the spec
and the help are what is wrong.

| What | Where |
|---|---|
| where a returned reference is held to its `in` | `crates/dz_flow/src/ties/` |
