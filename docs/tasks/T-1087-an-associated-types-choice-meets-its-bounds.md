---
id: T-1087
title: The type chosen for an associated type is not held to its bounds
milestone: none
status: done
kind: bug
area: generics
filed: 2026-12-24
---

Found while testing T-1085. With `type Item : Send`, §8.5 says that an implementation's choice must be
`Send`, and nothing asked: `type Item = Rc<i32>` was accepted, and a generic body that relies on the
bound moved it to another thread. It is `DZ0531` now, for a type the trait chooses itself too.

Tests: `tests/errors/assoc_type_bound.dz`, and a case in `typed` and `typeerrors`.

## Where the code is

| What | Where |
|---|---|
| The check | `check_assoc_choice` in `crates/dz_check/src/bounds.rs` |
| An implementation's choice, a trait's own | `check/conformance.rs`, `check/decls.rs` |
