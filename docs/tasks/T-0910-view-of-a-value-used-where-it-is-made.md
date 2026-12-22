---
id: T-0910
title: a view of a value used where it is made could be kept past it
milestone: M12
status: done
kind: bug
area: ownership
---

Found on 2026-12-22, starting T-0808. **Safe code read freed memory**, in 0.5 as well:

```dazzle
let first = all().first() or return     // `all()` returns a List, dropped here
println!("{}", first.text)              // read after it was freed
```

`DZ0407` follows a view only along receivers, fields, indexes and slices, so the same view got out through `or`, a call's result, a tuple, a struct, a container, an `if let` or `switch` binding, a branch's value or a `return`. Of 60 shapes tried, 31 compiled and read what had been dropped.

It also undoes a refusal of valid code that T-0802 (r316) brought, which was never released: `if let &x = boxed()`, on a `Box` a call makes, was `DZ0436`, as the box had no place for the `Unguarded` view to be tied to.

## Where the code is

- `crates/dz_flow/src/ties/held.rs`: `used_where_made`, which values get a local
- `crates/dz_flow/src/ties/body.rs`: `made_here`, `made_end`, `on_its_own`

**Done** (2026-12-22, r328): in the copy of a body the ties check walks, each value used where it is made has a local standing for it (`Body::made`), as `&make()` has had since T-0767. Views of it are in that local, and it is ended where the C ends the temporary:

- at the end of its statement;
- at the end of the block's value, the right side of `or`, `&&` or `||`, or the `while` condition it is made in, which are C blocks of their own;
- at the end of its block when it has no drop and is made in none of those. `let x = pair().first()` stays valid. Kept past the block it read a dead stack slot, which AddressSanitizer sees.

A use after that is `DZ0413`; `DZ0407` still says the shapes it said, once. A view a branch hands on is refused at the branch, since what reads it next may be an operator.

**One shape that worked is refused**: `(if c { make().as_str() } else { "" }).byte_len`, and the same with `or`. The view is dead when it is read, though its length alone was still right.

Tests: `tests/errors/temporary_view_kept` (16 refusals), `tests/run/temporary_views` (what stays valid, the boxes among it; clean under AddressSanitizer and UBSan, clang and GCC). All 277 projects of the repository check as before, `tools/fuzz_ties.py` finds nothing in 200 cases, and `dz check` on `examples/roguelike` takes as long as it did.
