---
id: T-0686
title: DZ0506 labels a protected or pub(module) member "private"
milestone: M2
status: done
kind: bug
area: checker
---

Found by the roguelike (T-0138), making `Fixture::uses` `protected` (spec §4). A use of a
member that is not visible is `DZ0506`, and its primary label says `private field` (or
`private method`) whatever the member's visibility is, so a `protected` or `pub(module)`
member is called private at the use, while the help beside it says the right thing:

```dz
struct Unit {
    protected hp: i32 = 10
}

fn main() {
    let mut u = Unit{}
    u.hp = 3        // error[DZ0506]: field `Unit::hp` is not visible here
}                   //   label: "private field"; help: "`protected` is visible to `Unit`
                    //   and the types that inherit from it, …"
```

The label should name what the member is: `protected field`, `pub(module) field` (or "a
field of module `m` only"), and `private field` only for a private one. Wording only, so no
test asserts on it today (invariant 4: tests assert codes); a unit test pinning the label
for each of the three would hold it.

**Done 2026-12-16.** The label says `protected field`, `field of module `m` only` (`method`,
`constructor` the same), or `private field`, by the member's visibility; the message and the
help are as they were. `a_hidden_members_label_says_what_it_is` in
`crates/dz_check/tests/check.rs` pins all three, the module's through `std`'s `MutexGuard`,
whose constructor is `std`'s alone.

## Where the code is

| Piece | Location |
|---|---|
| The diagnostic: `format!("private {what}")` for every `vis` | `crates/dz_check/src/check.rs`, the visibility check just above `fn call` (`codes::PRIVATE_FIELD`) |
