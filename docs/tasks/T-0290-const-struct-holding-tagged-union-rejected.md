---
id: T-0290
title: A const struct holding a tagged union is rejected by the C++ compiler
milestone: none
status: done
kind: bug
area: codegen
---

`const BOSS: Enemy = Enemy{ state: State::Idle{} }`, where `State` is a `union`, checks and then
fails with `DZ0803`: the emitter writes `inline constexpr Enemy BOSS = …`, a union struct is not
a C++ literal type, and its value is a `[&]` lambda at namespace scope. A `static` drops the
`[&]`; a `const` does not (`Emitter::const_decl` in `crates/dz_cpp/src/lib.rs`, which chooses
`constexpr` by whether the type holds a `str`, not by whether C++ can evaluate it). Found
2026-11-29 while testing text in constants.

**Done (2026-12-05), with the C++ output (T-0342).** C has no literal-type rule to break: the
C output builds it, and the program prints `idle`; `tests/run/former_cpp_errors`
keeps it built.
