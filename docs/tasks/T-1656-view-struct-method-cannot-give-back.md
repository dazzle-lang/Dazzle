---
id: T-1656
title: a view struct's method cannot give back a view of its own list with in self@*
milestone: none
status: done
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

**2027-01-02: refusing it is right, and the help was wrong.** A view struct stands for what it views (§6.7, D-0093, the user's choice of r95), and a caller of `items` keeps its result when the `Order` is gone. `in self.xs@items` says what is meant
and is accepted, which the help now says.

**What was wrong is the other side**: a trait says `in self@*`, and its implementation for a view struct could say `in self.xs@items`, as could an `override` and a function given for a function type. Each was accepted as narrower, and the caller read freed
memory, in 0.6.0 too:

```dz
fn of<view T: Listed>(t: T) -> &[]i32 in t@* { return t.all() }

let got = of(Order{ xs: List<i32>([1, 2]), by: &one })
println!("{}", got[1])          // printed 0
```

**What is done (r569).** A trait knows no field of the struct, so refusing the implementation would refuse every `Index` of a view struct with a list of its own, `g[0]` included. So the implementation is allowed, and who is given such a struct for a type
parameter, for `Self` in a trait's own body or as an object takes the result to be in the struct too: `DZ0413` for the program above. A plain struct was always taken so. A view struct that holds a value of a `view` parameter, `Keep<Order>`, goes by what that value
does.

A base and a function type know the struct and can name the field, so there the wider `in` is refused: `DZ0909` and `DZ0572`. That holds inside other types as well. Each of these was a way round: a tuple or an optional holding the function, a slice of them,
the arms of an `if` or a `switch`, an array's elements, an `or`, a function type's own result, and two generic arguments whose clauses are written in two ways. An element of view structs, `in os[*]@*`, stands for what it views as the struct does, so the same
holds there. A result that is a reference to a view struct is left alone: a caller takes that to be in the struct (T-1140).

0.6.0 accepts a trait, a function type, a tuple holding a function and the arms of an `if`, and prints 7 where 2 was lent.

Looked at and right as they were: closures (`DZ0414` in their body), what a default method gets from a local of its own, `kills` and `in self@home`, `sends`, objects kept in a list or a struct, and `std`'s `Filter` and `Indexed` over such a struct. What an iterator
that owns its elements gives, when it is given by value, was wrong for a plain struct as well: T-1659.

| What | Where |
|---|---|
| whether a path is a view struct's own; whether a type lends its own by a trait | `lends_its_own`, `lends_inside`, `lends_by_a_trait`, `crates/dz_check/src/ties.rs` |
| what a caller makes of it | `views_of` and `lends_its_own`, `crates/dz_flow/src/steps/ties/clauses.rs` |
| who refuses | `clauses_within`, `check/conformance.rs`; `refuse_lending_its_own` and `joined`, `check/coerce.rs` |
| the help | the loop over `invalid_returns`, `crates/dz_flow/src/ties/report.rs` |
| the tests | `tests/errors/view_struct_lends_its_own.dz`, `tests/errors/view_struct_lends_by_a_trait.dz`, `tests/workspace/typed/src/view_structs_through_a_trait.dz`, `tools/fuzz_closures.py --only lends` |
