---
id: T-0433
title: Two spec examples the compiler refuses: ignore as a statement, own on a value
milestone: M12
status: done
kind: design
area: language
---

**Done, 2026-12-06 (r208), both as the user chose.** `ignore` stays a statement in an `or`
clause (D-0019) and is built: `StmtKind::Ignore`, checked by `ignore_stmt`, `DZ0911`
outside one. Asked what it buys, the user took the warning that gives it a purpose: a block
clause given an `Error` that leaves by `return`, neither binding nor ignoring it, is `DZ0912`
(`warn_error_dropped`), since in a `!->` function `or { return }` returns success where
`or return` propagates. It caught one example, DZ0529's in `dz explain`, which printed and
returned. §15.2 now holds a C handle by value with a `drop`, no `own`. Both blocks are
checked again.

**design: two examples in the spec say what the compiler refuses.** Found by the check of
the shipped documents' examples (T-0067, 2026-12-06), which marks both blocks
` ```dz sketch ` until this is settled, so the check passes meanwhile. Each is the user's
call: build what the spec says, or change the spec to what is built.

1. **`ignore` as a statement in a block clause**, §9.5:
   `let cfg = load_config() or { ignore; return }`. §9.4 allows it and marks it
   `[PROPOSED — this dual role is the part of the design least supported by real code;
   revisit after the M12 stdlib pass]`. The parser refuses it: `DZ0203`, "expected an
   expression, found keyword `ignore`". `std` is written and has no use of it. Either build
   it, or drop the dual role, so `ignore` is only `or ignore`, and write the §9.5 example as
   `or { return }`.
2. **`own` on a value that is not a pointer**, §15.2: "Imported types can be marked owning
   at the use site", shown as `handle: own rl::Texture2D` with an `impl Drop for Texture`.
   §6.3 says `own` is written on `^T` ("an `own ^T` value is one pointer"), and the parser
   refuses anything else: `DZ0201`, "expected `^` after `own`". `rl::Texture2D` is a C
   struct held by value, so the question is whether `own` on a value field means anything
   (it would make the struct move-only and require a `drop`, as `own ^T` does), or whether
   §15.2 should say that a struct holding a C handle by value gets the same by declaring a
   `drop` (§6.5), and show that.

When one is settled: change the spec (and §21 if the language changes), take `sketch` off
its block so the check holds it, and close this.

## Where the code is

| What | Where |
|---|---|
| The two blocks | `docs/spec/09-errors-and-absence.md` (§9.5), `docs/spec/15-c-interoperability.md` (§15.2) |
| `or ignore` parsed | `crates/dz_parse/src/expr.rs` (the `or` clause's `Ignore`) |
| `ignore` as a statement | `crates/dz_parse/src/stmt.rs`; `ignore_stmt`, `OrBlock` and `warn_error_dropped` in `crates/dz_check/src/check.rs` |
| Their tests | `tests/errors/ignore_outside_an_or.dz`, `tests/errors/or_block_drops_the_error_unsaid.dz`, the typed/typeerrors pair |
| `own` parsed | `crates/dz_parse/src/ty.rs` ("expected `^` after `own`") |
| The check | `crates/dz/tests/doc_examples.rs` |
