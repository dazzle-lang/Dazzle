---
id: T-0462
title: A result in an element's part, in xs[*]@text, outlives a push to xs
milestone: M12
status: open
kind: bug
area: ownership
---

**Needs no input.** Found 2026-12-07 while building T-0460. A result whose `in` names a part
of an element, through `[*]`, is not ended when the list's array moves:

```dz
fn first(xs: &List<String>) -> &str in xs[*]@text { return xs[0].as_str() }

fn main() {
    let mut xs = List<String>()
    xs.push(String("a"))
    let t = first(&xs)
    xs.push(String("b"))        // moves the array, and the short text inside element 0
    println!("{}", t)           // accepted: should be DZ0413
}
```

**Why.** At the caller the result is a view at the logical place `xs[*].m_store`. An element
read by indexing, `&xs[0]`, carries the array it lives in as its tie, `xs.m_data@storage`,
and a push kills that, so it dies. A result named through `[*]` gets no such tie: `invoke`
makes its origin from the `in` place alone, and `xs@items` neither covers nor is covered by
`xs[*].m_store`, so `Origin::ended_by` lets it live. A `String` element's text is inside the
element when it is short, so the result points into the array that moved.

**The fix.** A result `in` a path that goes through `[*]` of a type whose elements live in a
storage (`List`'s `tie [*] = m_data[*]`) also dies with that storage: give it a second
origin tied to the storage, as `invoke`'s `holders` does for an input that is itself an
element. Then add the program above to `tests/flow/` with its valid twin, the same read
before the push.

## Where the code is

| What | Where |
|---|---|
| A call's result made from its `in` place | `crates/dz_flow/src/ties/body.rs`, `invoke`, the `ReturnTie::Explicit` arm |
| An element's view dying with the storage it is in | the same, `holders` |
| `[*]` written as the logical element place | `crates/dz_flow/src/ties/body.rs`, `logical_result`; `crates/dz_flow/src/ties.rs`, `canonicalize` |
| What a kill ends | `crates/dz_flow/src/ties/body.rs`, `Origin::ended_by` |
