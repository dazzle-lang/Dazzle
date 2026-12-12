---
id: T-0580
title: `split_whitespace()` on a string literal is refused in a `for` loop
milestone: none
status: done
kind: bug
area: ownership
---

```dz
fn main() {
    let line = "  10 20 30  "
    for word in line.split_whitespace() {     // DZ0436
        println!("{}", word)
    }
}
```

is refused with `DZ0436`, "a loop's element, from a value whose views are not followed". The
same loop is accepted when `line` is a `String`, and `.split(" ")` and `.lines()` on the
literal are accepted.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

`split_whitespace` and `lines` are `in self@*`, so their iterator is in the `&str` local they
were called on, `line`. A loop over a view struct is followed through what each such local
views; `line`, given a literal, views no place at all, and that was read as "views not known",
the case of a view struct made where its views could not be followed, which is refused. It is
known, and is nothing that dies: `iterated_view` now passes over such a local, and a loop over
static text alone binds elements that hold nothing, as one over a `const` table does, so a
word may be kept past any kill. `.split(" ")` was accepted because its `in (self, separator)`
is followed another way. A `&str` that views a `String` is followed as before, and its words
die with the `String`'s text.

`tests/flow/loop_over_static_text.dz` holds both.

| Where | |
|---|---|
| `crates/dz_flow/src/ties/body.rs`, `iterated_view` and `views_only_statics` | a view of static text |
| `crates/dz_flow/src/ties/body.rs`, the `For` statement's `Some(viewed)` arm | its elements, static |
