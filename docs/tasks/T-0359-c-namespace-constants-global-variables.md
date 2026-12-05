---
id: T-0359
title: C++ namespace constants
milestone: M7b
status: done
kind: feature
area: interop
where: `crates/dz_cppimport/src/clang.rs` (the top-level walk, `type_macros`); `crates/dz_c/src/wrap.rs`
---

**What is missing.** Probed 2026-12-05:

```cpp
namespace pr {
constexpr int LIMIT = 64;
extern int counter_global;
}
```

`pr::LIMIT` and `pr::counter_global` are DZ0305, "namespace `pr` has no …", and nothing
records why. The importer's walk handles functions, records and enums (`Walker::function`,
`record`, `enumeration`), and never looks at a `VarDecl` except for one thing:
`type_macros` uses them to type a `#define`. A C header's `extern` variables are not
imported either. A macro constant is imported (§15.2), but a `constexpr` is not, though
modern C++ headers use it instead. ImGui keeps its context in `GImGui`, a global pointer.

**Two parts, of different weight.**

1. **Constants: build.** A namespace-scope `constexpr` or `const` variable of integer,
   float, `bool` or enum type that libclang can evaluate (`clang_Cursor_Evaluate`) becomes
   a Dazzle `const` with that value and type. It takes §15.2's macro rules for which type an
   integer has. No wrapper is needed, since the value is written into the C.
2. **Variables: the user's call, since §15.2 has no row for them.** The recommended form:
   a global variable whose type crosses is imported as a Dazzle `static` of that type
   (§7.7). It then follows §22.5: touching it makes a function `#[main_thread]`, unless it
   is inside `unsafe`. C++ names it with a mangled symbol, so the C reaches it through a
   wrapper that returns its address, `int* dz_w_pr_counter_global(void)`, and an access
   lowers to `(*dz_w_pr_counter_global())`. A C header's `extern` is reached directly by
   its name. The other option is to keep leaving them out, with the reason shown (T-0015),
   and let a program reach one through a function its shim adds.

## Where the code is

| What | Where |
|---|---|
| The top-level walk | `crates/dz_cppimport/src/clang.rs`, the `match` that calls `self.function`, `self.record`, `self.enumeration` |
| Constants from macros | `macro_def`, and `type_macros` (which reads `VarDecl`s) in the same file; `DeclKind::Const` in `lib.rs` |
| Statics in Dazzle | spec §7.7, §22.5; the checker's `#[main_thread]` rule |
| A wrapper | `Gen::callable` and `units` in `crates/dz_c/src/wrap.rs` |

**Done when**
- `tests/run/cppinterop` reads a namespace `constexpr` of each kind (integer, float, `bool`,
  enum).
- If the user takes the recommended form, the same program reads and writes an `extern`
  variable from a function marked `#[main_thread]`, and `tests/errors` has one that
  touches it from a function without the mark.
- Otherwise each variable is in `dz api`'s left-out list with its reason.

**Done (2026-12-05), the constants.** The variables went to T-0364, which waits on the
user's decision. `Walker::variable` (`crates/dz_cppimport/src/clang.rs`) reads a `VarDecl`
at any namespace's or the file's scope. A `const` whose type is a number, `bool` or enum
and whose value libclang evaluates, `Walker::constant` (shared with T-0357's static
members), is a `DeclKind::Const` with `ty: Some(..)`, the declared type, which the checker
gives the constant in place of the untyped integer a macro has. This departs from the plan
above, which gave it a macro's rule: T-0357's static members kept their declared type, and a
namespace's constant does the same, as a Dazzle `const` does. A C++ header's constant is
written into the C as its value (`wrapped_const`), a C header's by its name. Any other
constant and any global variable with external linkage is left out with its reason; a
`static` variable is passed over. The header cache format is 9.

Tested by `tests/run/cppinterop` (`shapes::LIMIT`, `RATIO`, `VERBOSE`, `FAVOURITE`, `PORT`)
and `a_namespace_constant_is_a_typed_const_and_a_variable_is_left_out` in
`crates/dz_cppimport/tests/import.rs`.
