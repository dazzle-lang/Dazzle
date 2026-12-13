---
id: T-0613
title: An unsafe fn's body is not an unsafe block: unsafe operations in it need their own
milestone: none
status: done
kind: design
area: language
---

Spec §5.2 says of an `unsafe fn`: "Its body is an `unsafe` block, and calling it needs one".
That makes one keyword say two different things:

1. **Callers must uphold something the compiler cannot see** ("`p` points at a live `i32`",
   "these bytes are UTF-8"). This is a promise the caller makes.
2. **The body may do unsafe operations**: dereference a raw pointer, call another `unsafe fn`.
   Here the author vouches for each operation.

When the first implies the second, three things go wrong:

- **Nothing marks the dangerous lines.** In a long `unsafe fn` one line may dereference a
  raw pointer, and a reviewer has to suspect all of them. A second raw dereference added by
  mistake is accepted silently, because the whole body is already `unsafe`.
- **A function can be unsafe to call and do nothing unsafe itself.** `from_utf8_unchecked`
  only wraps bytes: it is unsafe because later code trusts them. Its body still loses every
  check.
- **`or unreachable` changes meaning without `unsafe` written near it.** Inside `unsafe`,
  release and shipping builds turn `x or unreachable` from a panic into an assumption the
  optimiser relies on (§9.4, r108). In an `unsafe fn`, that is every `or unreachable` in the
  body, so one that is ever wrong is undefined behaviour, with no `unsafe` on its line.

Rust had the same rule, and moved away from it: RFC 2585 added the `unsafe_op_in_unsafe_fn`
lint, and edition 2024 made it warn by default. Raised in a Reddit review of the 0.4 docs on
2026-12-12; the user asked for this task to be done later.

**The proposal:** an `unsafe fn` means only "callers must uphold something". Its body is
checked code like any other, and an unsafe operation in it needs its own `unsafe { }`, the
same as anywhere else.

**Decided, 2026-12-13, by the user: the proposal, as an error, not a warning.** Rust's
edition 2024 makes it a lint that warns; Dazzle has no editions to keep code compatible
with, and the cost is 18 functions. An `or unreachable` in an `unsafe fn`'s body is an
assumption only inside an `unsafe { }` of its own. It is a
language change, with a §21 row, and a new diagnostic or an existing one (`DZ0528` and the
other "needs `unsafe`" codes) firing inside `unsafe fn` bodies; `dz fix` could wrap each
offending operation in its own block.

**What it costs:** `std` has 10 `unsafe fn`s in 3 files, and `examples/` and `tests/` 8; each
gets `unsafe { }` around its unsafe operations. `std`'s are in `reflect/type.dz` (§13),
`collections/hash_map.dz` and `memory/rc_block.dz`.

## Where the code is

Three places start a function's body at one level of `unsafe` when the function is declared
`unsafe`; the change is to start them at zero.

| Where | |
|---|---|
| `crates/dz_check/src/check.rs`, `unsafe_depth = 1` (about line 3212) | the checker: raw-memory operations and unsafe calls (`require_unsafe`, `require_unsafe_call`) |
| `crates/dz_flow/src/ties/body.rs`, `cx.unsafe_depth = 1` (about line 1147) | ties: what `unsafe` vouches for (`vouched`, untied references) |
| `crates/dz_c/src/lower.rs`, `owner_is_unsafe` (about line 365) and `crates/dz_c/src/lib.rs` | C emission: `or unreachable` unchecked in optimised builds (about line 4026) |
| `docs/spec/05-types.md`, §5.2 "An `unsafe fn`" | the rule |
| `docs/spec/09-errors-and-absence.md`, `or unreachable`, and `docs/spec/01-design-principles.md` | where the spec repeats "an `unsafe fn`'s body" |
