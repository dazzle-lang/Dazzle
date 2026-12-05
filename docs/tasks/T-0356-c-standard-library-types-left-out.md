---
id: T-0356
title: C++ standard library types left out, views and handles crossing (D-0147)
milestone: M7b
status: done
kind: feature
area: interop
where: `crates/dz_cppimport/src/clang.rs` (`map_type`, `instantiate`, `adopt_handles`); `crates/dz_c/src/wrap.rs` (`param`)
---

**What D-0147 decided (2026-12-05, r190).** No C++ standard library type crosses into
Dazzle by value or by reference. A declaration using one is left out, with its reason shown.
Three forms cross because none carries ownership:

- a `std::string_view` parameter takes a `str`;
- a `std::span<T>` or `std::span<const T>` parameter takes `&mut []T` or `&[]T`;
- a pointer to a standard library type is a handle (§18.40).

`[cpp.instantiate]` refuses `std::` templates. A program reaches the rest through a shim it
writes (§15.6), and the help prints that shim's start.

**What it does today.** Probed on 2026-12-05 against
`namespace pr { std::string greet(const std::string&); std::string* global_name(); size_t name_len(const std::string*); }`:

- `greet`, `global_name` and `name_len` are all left out, and no reason is given.
- A method of a class that takes a `std::string` is kept, as `{unknown}`, and fails with
  DZ0801 (T-0354).
- `"std::vector<float>" = "FloatVec"` in `[cpp.instantiate]` gives a type with `size`,
  `clear` and `reserve` but no `push_back` or `[]`. A function returning one is still left
  out.
- `"std::string" = "StdString"` gives a type with no members and no constructor.

## Where the code is

| What | Where |
|---|---|
| A C++ type mapped to Dazzle's | `map_type` in `crates/dz_cppimport/src/clang.rs` (`CXType_Record` → `CType::Named`) |
| Types used only behind a pointer become handles | `adopt_handles` in the same file |
| Names that dangle are pruned | `drop_dangling` in the same file |
| `[cpp.instantiate]` | `instantiate` in the same file; the manifest's table is read in `crates/dz_project/src/lib.rs` |
| A wrapper's parameter: its C side, its C++ side, and the cast between | `Gen::param` and `Gen::spell` in `crates/dz_c/src/wrap.rs` |
| The left-out reasons shown | T-0015 |

**What to build.**

1. **Recognise a standard library type.** A record whose declaration is in namespace
   `std`, or in an inline namespace inside it (`std::__1`, `std::__cxx11`). In `map_type`,
   `std::basic_string_view<char>` and `std::span<T, N>` map to new `CType`s: `StrView`, and
   `Span { elem, mutable }`. Any other `std` record maps to `CType::Std(spelling)`.
2. **Leave out by value or by reference.** A parameter, result or field of type
   `CType::Std`, or a reference to one, takes the declaration out. Its `Skipped` reason
   names the type: "takes a `std::string`, which Dazzle does not import (D-0147)". A
   pointer to one is a handle: let `adopt_handles` adopt it, under the name
   `std::string`, reached through the import's key, as `lib::std::string`.
3. **Views as parameters.** `StrView` maps to `str`, and `Span` to a slice of its element,
   which must itself cross. The wrapper's C side takes a pointer and a length, and its C++
   side builds the view, as in `std::string_view((const char*)p, n)`. A view as a result
   or a field is left out: "returns a `std::string_view`, whose memory C++ owns". Calls
   follow §15.2's `keeps` rule, as a pointer parameter does.
4. **`[cpp.instantiate]`** refuses a key whose template is in `std`. The error is on the
   manifest's line, with a help that names D-0147 and the shim. That is a new diagnostic
   code in `dz_project`'s range, and a `tests/errors` or manifest-test case for it.
5. **The shim help.** For a declaration left out because of a standard library type, the
   note from T-0015 adds a help with its shim declaration. The declaration is rewritten
   with `const std::string&` as `std::string_view`, `std::string` returned as a handle with
   a `const char* name_c(const std::string*)` beside it, and `std::vector<T>` as a handle
   with `count` and `at`. The spec's §15.6 example is the model.

**Done when**
- In `tests/run/cppinterop`, a function taking `std::string_view` is called with a `str`
  literal and a `String`. One taking `std::span<const float>` is called with a slice. A
  `std::string*` from one function is passed back to another.
- A function taking `const std::string&` is absent from `dz api`'s import and present in its
  left-out list. Naming it gives the note and the shim help, in a snapshot.
- `"std::vector<float>"` in `[cpp.instantiate]` is refused with the new code.
- The site's C++ interop tour (`../dazzle-lang.github.io`, `tour/cpp-interop.md`) shows the
  shim.

**Done (2026-12-05).** `map_type` recognises a record in namespace `std` (or an inline one
in it) before a typedef is seen through, so reasons name `std::string` as written. Three new
`CType`s: `StrView` and `Span`, kept only as parameters (a `const&` to one too), and
`Std`, which leaves its declaration out as `Unsupported` does, with the reason "… is a
`std::string`, which Dazzle does not import (D-0147)". A view returned or in a field is
left out as "a view of memory C++ owns". A pointer to a `Std` with a plain name is a
handle, `::std::string`, declared by `adopt_handles` and written `lib::std::string`. The
wrapper takes a view as `dzw_view { void* ptr; size_t len; }`, the layout of the C's `str`
and slices, and builds the `std::string_view` or `std::span` from it. `Skipped::help`
carries the shim (`shim_help`, `shim_param`, `shim_result`), which the resolver and
checker add to their errors. `[cpp.instantiate]` refuses a `std::` key with DZ0009.

Tested by `tests/run/cppinterop` (`letters`, `weigh`, `stamp`, `label`, with its
manifest now at `cpp_standard = "c++20"` for `std::span`),
`a_standard_library_type_crosses_only_as_a_view_or_a_handle` in
`crates/dz_cppimport/tests/import.rs`, and `what_a_header_left_out_is_named_with_its_reason`
and `a_standard_library_template_is_not_instantiated` in `crates/dz/tests/api.rs`.

Not built: a pointer to a template's instance, `std::vector<int>*`, which D-0147 calls a
handle but gives no Dazzle name. It is left out with its reason; T-0363 asks what to call it.
