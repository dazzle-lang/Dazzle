---
id: T-0378
title: A raw pointer argument's validity is not checked through a C call
milestone: M7b
status: done
kind: bug
area: interop
---

**Done 2026-12-07** (r225), all four options as decided. A C or C++ result in nothing but
raw-pointer arguments is untied, so `c::first_score(p) or return` and `c::person_name(p) or
return` need `unsafe`, and so does a call returning a reference, `int& score_ref(Person*)`
(`DZ0418`). `null` for a `nonnull` or `_Nonnull` parameter is refused (`DZ0712`). A recipe's
`frees = ["free_person"]` ends the handle at the call (`DZ0401` on its next use), and
`spans = ["fill_n(out, n)"]` makes the pair one slice, `c::fill_n(&mut xs, 1)`. Each probe
above is refused, but for a use after free through a *copy* of a freed handle, `let q = p;
free_person(p); use(q)`, which `frees` does not follow: a handle is plain data, and only the
place given to the call is ended. No example needed a change.

**Decided (the user, 2026-12-05):** "yes probably need unsafe": the recommendation. Now: options 1 (a result tied only to raw-pointer arguments is untied, so `first_score` and `person_name` need `unsafe`) and 3 (`nonnull` / `_Nonnull` is honoured: `null` to one is refused). Then 4 and 5 as recipe keys (`frees`, `spans`). Option 2, every call with a handle `unsafe`, is not taken. D-0094 point 6 is revised to say so, with a §21 row. **Needs no more input.** Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.** With `keeps = []`, or with a handle, safe code can hand C or C++ a
freed or null pointer, or a pointer and a length that disagree, and a result tied only to a
raw pointer argument becomes a safe reference with no lifetime behind it:

```cpp
struct Person;  Person* make_person(const char*); void free_person(Person*);
std::string* name_of(Person*); std::size_t string_len(const std::string*);
int& first_score(Person*); const char* person_name(Person*);
void fill_n(int* out, std::size_t n, int v);   size_t name_len(const char*);  // C
```

```dz
let p = hz::make_person("ann")
let n = hz::name_of(p)
hz::free_person(p)
hz::string_len(n)                        // ASan heap-use-after-free
let r = hz::first_score(q); hz::free_person(q); r = 5   // a safe &mut i32, dangling
c::name_len(null)                        // UBSan: null passed as argument 1
hz::fill_n(&mut xs[0], 64, 1)            // xs: [4]i32 — stack-buffer-overflow
```

`keeps` vouches only that nothing is kept past the call (D-0094); handles are values;
`null` is safe to write.

**The options, not exclusive.**

1. *A result tied only to raw-pointer arguments is untied*: `or` and a reference result
   are refused (DZ0418), so `first_score` and `person_name` need `unsafe`. Narrow, closes
   the dangling safe references.
2. *A call is `unsafe` when a pointer argument is a handle or `null`*, not a reference
   formed at the call. Closes use-after-free through handles; most C APIs take handles, so
   much code moves into `unsafe`.
3. *`nonnull` / `_Nonnull` is honoured*: `null` to such a parameter is refused.
4. *A recipe key for functions that free a handle* (`frees = ["hz::free_person"]`): the
   handle is moved into the call and cannot be used after. Closes use-after-free and double
   free for the APIs that declare it.
5. *A pointer and a length*: a recipe key pairing them (`spans = ["hz::fill_n(out, n)"]`)
   so the call takes a slice.

Recommended: 1 and 3 now (small, no new keys), 4 and 5 as recipe keys (they vouch for what
the header cannot say). 2 is too broad. It revisits D-0094 point 6.

## Where the code is

| What | Where |
|---|---|
| Untied results | `crates/dz_check/src/ties.rs`, `foreign_untied`; `crates/dz_flow/src/ties/body.rs`, the end of `invoke`; `crates/dz_flow/src/ties/report.rs`, `untied_references` |
| `nonnull` read from the header | `crates/dz_cppimport/src/clang.rs`, `parameters`, `nonnull_params`, `nonnull_param`; `Param::nonnull` in `crates/dz_cppimport/src/lib.rs` |
| `null` refused | `crates/dz_check/src/check.rs`, `check_args`; `NULL_TO_NONNULL` in `crates/dz_diag/src/codes.rs` |
| `frees`, `spans` read and checked | `crates/dz_project/src/lib.rs`, `param_entries`, `Trust::frees`, `Trust::spans` |
| The signature they make | `crates/dz_check/src/lib.rs`, `foreign_params`; `ParamSig::frees`, `ParamSig::span_len` |
| The handle ended | `crates/dz_flow/src/lib.rs`, the `Call` arm of `read`, `freed` |
| The slice passed as two | `crates/dz_c/src/lower.rs`, the `c_cast` step of a call |
| The tests | `crates/dz/tests/run.rs`, `c_interop_hazards_are_refused`, `a_recipe_frees_and_spans_what_the_header_declares`; `tests/run/cinterop` |

**Done when** the user has chosen, and each probe above is refused or made `unsafe` as chosen.
