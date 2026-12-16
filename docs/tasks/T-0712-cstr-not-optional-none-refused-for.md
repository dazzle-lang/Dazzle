---
id: T-0712
title: "(&cstr)? is not an optional: none is refused for it"
milestone: none
status: done
kind: bug
area: checker
---

Found writing raylib's binding 0.3.3 (2026-12-16): a shader stage left to raylib's default is
C's `NULL` for that `const char *`, and `(&cstr)?` is the type for text that may be absent,
as `(&str)?` is (spec §5, "an optional like any other"; §9.1). The checker refuses `none`
for it, in a parameter and in a `let` that writes the type:

```dz
fn takes(a: (&cstr)?) -> i32 {
    if let _s = a {
        return 1
    }
    return -1
}

fn main() {
    let n: (&cstr)? = none   // DZ0521: `none` needs an optional type here
    println!("{} {}", takes(n), takes("hi"))
    println!("{}", takes(none))   // DZ0521 again
}
```

The same program with `(&str)?` checks and runs. Inside the binding, a `(&cstr)?` parameter
also made the C backend report "the type Error: the C backend does not build this yet", so
the type itself is likely lowered to something that is not `Ty::Optional` (an error type, or
the untied `^cstr`). raylib's binding spells the one-stage loads as functions of their own
(`Shader::load_fragment_from_memory`), which it would keep; this blocks nothing.

**Done when** the program above prints `1 -1 1` and then `-1`, with a `typed/` case for a
`(&cstr)?` parameter given `none`, a literal and a `&cstr`, and the C it makes passes `NULL`
for `none`, warning-clean on clang and gcc; and a `typeerrors/` case if a rule about it is
added.

**Done** (2026-12-16). `(&cstr)?` took the arm for an optional reference, which let through
only a reference or a slice inside and lowered anything else to an error type without a
word: `&cstr` is a type of its own, `Ty::CStr`. It is let through now, a string literal is the
C string of a `(&cstr)?` wanted, and dz_c holds it as C's `const char *`, `NULL` for `none`,
as it holds `(&T)?` (the null niche, T-0573). `tests/run/optional_cstr` runs it, and
`typed/` passes one `none`, a literal and a `&cstr`. No rule was added, so `typeerrors/` has
nothing new; spec §5's table of text types names the type.

## Where the code is

| What | Where |
|---|---|
| Where `none` takes the type it is wanted as, and DZ0521 | `crates/dz_check/src/check.rs`, the `pending_nones` scope near `"\`none\` needs an optional type here"` |
| `&cstr`'s own type, and `^cstr`'s | `Ty::CStr`, `Ty::RawCStr` in `crates/dz_hir`; `check.rs` maps `RawCStr` to `CStr` in one place |
| Text that may be absent, the rule | `docs/spec/05-types.md`, "### Text" |
| The optional reference arm that refused it | `crates/dz_check/src/lib.rs`, `lower_type_inner`, `TypeKind::Optional` of a `Ref` |
| A literal as a `(&cstr)?` | `crates/dz_check/src/check.rs`, `ExprKind::Str` and `ExprKind::RawStr` |
| `NULL` for `none` | `crates/dz_c/src/types.rs`, `Gen::niche` |
