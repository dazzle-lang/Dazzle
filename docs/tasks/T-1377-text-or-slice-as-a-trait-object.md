---
id: T-1377
title: A text or a slice made a trait object does not compile in C
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-26
---

Found 2026-12-26 with T-1371. Valid code whose C is refused.

```dz
trait Named { fn size(&self) -> i32 }
impl Named for &str { fn size(&self) -> i32 { return self.byte_len as i32 } }
fn show(x: &Named) { println!("{}", x.size()) }

fn main() {
    let v: &str = "text"
    show(&v)        // error: operand of type 'dz_str' where a pointer is required
}
```

A `&` of a text or a slice is held in C as the view itself (`lends_view`), so there was no address to put in the object.

## What it does now

- **Where the reference says where the text is kept**, `&v`, `&self.name`, `&xs[i]` of an array or a slice, the object is of that place, as
  of any other value's. It sees what is put there later.
- **Where it does not**, `x` of an `x: &&str`, `&"lit"`, `&s.as_str()`, an element of a `List`, or `x: &T` where `T` may be a view, the object is of a copy, held to
  the end of the block as the value of `&make()` is. Handing it on past there is `DZ0413`.
- **In a constant or a default** what is viewed is one object for the whole program, as an array there is (T-0771).
- **A trait's default that hands on an object of its `&self`** is not for a text or a slice, nor for a type that may be one: the `impl` is `DZ0532` until it
  writes the method. One that only uses the object, `show(&self)`, is.

A body that is generic over `view T` is held to the copy whatever its `T` is, so its error is at the definition and not at an instance.

## Found with it

**A use after free in safe code**: a view struct taken by value is its function's own, and `fn f(x: Two) -> &Label in x { return &x.label }` handed back the
address of a field of it. `&x` was refused already. So is an object of either.

## What it costs

The C of `tests/bench_programs` is the same.

## Where the code is

| What | Where |
|---|---|
| the conversion said in the tree | `object_of_a_view` in `crates/dz_check/src/check/coerce.rs` |
| whether the object is of a copy | `object_of_a_copy` in `crates/dz_check/src/storage.rs`, asked by the ties check and by the lowering |
| a default that hands on `&self` | `hands_on_object_of_self` in `crates/dz_check/src/ties.rs` |
| the copy as a temporary, in the ties check | `crates/dz_flow/src/ties/held.rs` |
| a field of this function's own | `own_storage` in `crates/dz_flow/src/ties/body/calls.rs` |
| making the object | `ExprKind::Cast` in `crates/dz_c/src/lower/exprs.rs`, `cast` in `lower/operators.rs` |
| the tests | `tests/run/text_as_an_object`, `tests/errors/object_of_a_text.dz`, `tests/errors/object_of_self_for_a_text.dz` |
