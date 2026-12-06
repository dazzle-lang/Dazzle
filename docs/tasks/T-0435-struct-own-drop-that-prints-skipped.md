---
id: T-0435
title: A struct's own drop that prints is skipped when the value is built in a region
milestone: none
status: open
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

## Where the code is

| Piece | Location |
|---|---|
| The skip | `skipped_drops`, `Drops::only_frees_now`, `drop_only_frees` and `Frees` in `crates/dz_flow/src/release.rs` |
| Where codegen asks | `skips_drop` in `crates/dz_c/src/lower.rs` |
