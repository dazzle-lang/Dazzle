---
id: T-0435
title: A struct's own drop that prints is skipped when the value is built in a region
milestone: none
status: done
kind: bug
area: ownership
---

**A drop with an effect does not run.** Found writing T-0267's test (2026-12-06). A struct
whose own `drop` prints, made by a function and bound in a body with a region:

```dz
struct Noisy {
    pub name: String

    fn drop(&mut self) {
        println!("drop {}", name)
    }
}

fn noisy(name: &str) -> Noisy {
    return Noisy{ name: String(name) }
}

fn plain() {
    let k = noisy("plain")
    println!("{}", k.name)       // prints "plain", and never "drop plain"
}
```

The C for `plain` builds `k` in `dz_region1` and drops only the region: the local's drop is
skipped (`skips_drop` in `lower.rs`), as if `Noisy`'s drop only freed. §14.6 lets the region
free a value whole only when its drop does nothing else, and this one prints. The same value
built on the heap, as a `parallel` block's call builds it, is dropped and prints.

`Drops::only_frees_now` (`release.rs`) asks `drop_only_frees` only when `struct_sig(b).drop`
is set; whether that is set for a `drop` written inside the struct's body, or whether the
skip comes from elsewhere (`whole_functions`, `built_in_region`), is the first thing to find.
Fix it with a `tests/run` program that prints from a drop in a region.

## What was found (2026-12-10)

**No drop was skipped.** `fn drop(&mut self)` written inside a struct's body is not the
struct's drop: since drops became implementations of `Drop` (spec §6.1), it is an ordinary
method that nothing calls when the value dies, in a region or on the heap. `Noisy` had no
drop at all (`struct_sig(Noisy).drop` is `None`, and there is no `BodyOwner::Drop` body), so
`only_frees` was right that dropping it only frees its `String`. Written as
`impl Drop for Noisy { fn drop(&mut self) { … } }`, the same program prints "drop plain": the
region keeps the drop, as `drop_only_frees` sees the `println!`.

The mistake is easy to make, since the method reads exactly as the drop does, and it was made
writing this task. So the parser now warns, DZ0221, on a method named `drop` in a type's own
body or an `impl Type { … }` (not a trait's, nor an implementation's): "`drop` here is a
method of `Noisy`, not its drop", with the `impl Drop` spelling in its help. A warning,
since a method of that name is valid: making it an error would change the language, the
user's call.

Tests: `tests/run/drop_prints_in_region`, a drop that prints for a value built in a region by
a function, by a literal, and on every pass of a loop; `tests/errors/method_named_drop.dz`.

## Where the code is

| Piece | Location |
|---|---|
| The skip | `skipped_drops`, `Drops::only_frees_now`, `drop_only_frees` and `Frees` in `crates/dz_flow/src/release.rs` |
| Where codegen asks | `skips_drop` in `crates/dz_c/src/lower.rs` |
| The warning | `method_named_drop` in `crates/dz_parse/src/item.rs` (`parse_members`'s `own_methods`); DZ0221 in `crates/dz_diag/src/codes.rs` and `explain/parser.md` |

