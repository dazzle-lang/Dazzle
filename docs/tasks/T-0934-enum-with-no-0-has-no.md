---
id: T-0934
title: An enum with no 0 has no default
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-23
---

`enum E { A = 5  B = 6 }`, then `let e: E`, held 0, and a `switch` on it panicked: "`0` is none of
`E`'s variants". The rule is D-0192's.

## Done (2026-12-23)

r357. `NoDefault::Enum` (`missing_default_within`, `crates/dz_check/src/lib.rs`) is given for an enum
none of whose values is 0, unless it is a header's or `#[flags]`. Everything that asks for a default
already went through there: `let`, arrays, tuples, literals, bases, unions, and each instance
(`dz_mono`).

**Found on the way: safe code crashed.** A derived constructor could leave an inherited function value
unset, and any constructor could call one, or a method that does, before assigning it.
`fields_to_give` (`check/function.rs`) counts inherited fields of a base with no constructor, and
`refuse_read_before_given` follows the finished body: an assignment in a block counts to that block's
end, and to the end of the body at its top level.

Tests: `tests/run/enum_defaults`, `tests/errors/enum_with_no_default.dz`,
`enum_with_no_default_in_an_instance.dz`, `constructor_reads_an_ungiven_field.dz`.
