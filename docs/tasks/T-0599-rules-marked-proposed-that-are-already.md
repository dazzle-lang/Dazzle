---
id: T-0599
title: Rules marked [PROPOSED] that are already built
milestone: none
status: done
kind: design
area: language
---

These rules were marked `[PROPOSED]` in the spec but are built and in use. Each needs the
user's call: decide it (a decision file, cited as `(D-NNNN)`), or change it.

The spec's markers were taken out on 2026-12-12 (the user's call, after a Reddit review of the
0.4 docs read them as TODO notes): it now states each of these as the rule, so this task is
the only record that they are unsettled. The parent of the commit that removed the markers
has each one in place.

- §5.2: method receivers are auto-referenced, and a free call `resize(buf, 8)` is refused.
- §5.4: tuples, nested destructuring, `if let` patterns and packs.
- §9.4: no implicit `it` (`it` is an unknown name).
- §3.3: `f(a<b, c>(d))` is read as a generic call.
- §8.5: generic parameters are inputs, associated types are outputs; all of std uses it.
- §12.7: `#expr_text`, typed `&str`, emitted by the C backend.
- §2.2: `dz fmt` removes semicolons.
- §22.10: `Mutex<T>`; D-0114 is still `status: open`.
- §22.11: `spawn`; D-0117 is still `status: open`.

Also: §9.8's allocation failure is half built (`alloc` panics, `try_alloc` is not in std), and
§11.1's "a bitwise operator mixed with a comparison needs parentheses" is not built
(`a & b == 2` is `(a & b) == 2`).

Marked `[PROPOSED]` too, and not checked against the compiler when this list was made:

- §2.4: identifiers compare by exact code points; the formatter warns on one not in NFC form.
- §2.5 and §12.9: no interpolation in string literals; `println!` takes a format string.
- §8.3: a condition made only of compile-time queries is folded during monomorphization.
- §15.3: `@(...)` after an imported C++ name picks one overload's signature.
- §17.6: hot reload as described (stable vtable ids, `#[persist]`, swaps at the top of the
  frame loop); not built (M13).

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## Done so far (2026-12-12)

The user's call: the built rules are settled as built, in D-0168, which settles D-0114
(`Mutex<T>`) and D-0117 (`spawn`) too; the parentheses rule is built (`DZ0222`, r263), with a
certain fix that parenthesises the operand as Dazzle already read it, applied to `std`
(`bit_set`, `scope_pool`), `examples/sdl3` and `tests/run/text`.

## Left, for the user

- **`try_alloc` does not fit as §9.8 writes it.** No program holds an allocator (§14.1), and
  `std` gives none a raw `alloc` or `free`, so the `^mut u8` that `try_alloc(n)` returns
  could never be freed. What the use (a memory budget, streaming) wants is Rust's shape: a
  container's `try_reserve(n) !-> void`, which fails instead of panicking and leaves the
  container as it was. Built only once the user chooses it.
- **The five unchecked rules**, checked:
  - §2.4: identifiers compare by exact code points, as said (`café` in NFC and in NFD are
    two names); the formatter's warning on one not in NFC form is not built.
  - §2.5, §12.9: no interpolation, as said. But `println!("{x}", …)` gives two `DZ0526`
    for one mistake, the count and the name, against invariant 6.
  - §8.3: the query is substituted, `if (true)`, but the dead branch is still in the C,
    which the C compiler then drops; "not emitted" is not built. A comparison of queries,
    `T::size > 4`, is folded as well, which "only" does not list.
  - §15.3: `@(...)` is not built: `describe@(i32)(7)` is `DZ0201` at the `@`, and the
    recovery adds a second error at the end of the file.
  - §17.6: hot reload is M13, not built.

| Where | |
|---|---|
| `crates/dz_parse/src/expr.rs`, `parse_expr_bp` | `DZ0222`, and `bare_op`, what tells `a & b` from `(a & b)` |
| `crates/dz_fmt/src/lib.rs`, `ExprKind::Binary` | keeps the parentheses, which the tree does not hold |
| `docs/decisions/D-0168-*.md` | the rules settled as built |

**Split (2026-12-13, the user's calls on each):** `try_alloc` becomes `try_reserve`
(T-0628), the double `DZ0526` (T-0629), the folded branch not emitted (T-0630), the NFC
warning in `dz check` (T-0631), `@(...)` said to be unbuilt (T-0632); hot reload is M13's.

