---
id: T-1377
title: A text or a slice made a trait object does not compile in C
milestone: M22
status: open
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

A `&` of a text or a slice is held in C as the view itself (`lends_view`), so there is no address to put in the object. A copy of the view on the stack would do for this call and not for
`fn f(x: &T) -> &Named in x`, whose object goes on after the copy. Either the object of such a type is made where its lifetime is known, or the checker says it cannot be made.

## Where the code is

| What | Where |
|---|---|
| making the object | `cast` in `crates/dz_c/src/lower/operators.rs` |
| what is held as itself | `lends_view` in `crates/dz_c/src/types.rs` |
