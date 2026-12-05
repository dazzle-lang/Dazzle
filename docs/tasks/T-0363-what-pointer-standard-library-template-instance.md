---
id: T-0363
title: What a pointer to a standard library template's instance is called in Dazzle
milestone: M7b
status: done
kind: design
area: interop
where: `crates/dz_cppimport/src/clang.rs` (`map_type`'s pointer arm, `plain_std_name`)
---

**Done, 2026-12-05 (D-0150, r201).** The user asked for `^something`, and the name is the
template's with the instance's arguments: `std::vector<int>*` is `^mut lib::std::vector<i32>`.
The importer maps the pointee to `CType::Instance` (the template's path, the arguments the
header wrote, the C++ spelling) and `adopt_instances` declares one opaque handle per
template with `type_params`; two instances Dazzle would name alike are kept apart by
`std_clash`. The checker gives the handle that many parameters, and lowers a handle's
arguments without the by-value check, since they only name types. Tested by the importer's
`a_pointer_to_a_standard_library_instance_is_a_handle_with_its_arguments`, `tests/run/cppinterop`
(`vector 13 3`) and `a_handle_is_named_by_another_handle_but_never_held_by_value`.


**The question, for the user.** D-0147 makes a pointer to a C++ standard library type a
handle, named through the import's key: `std::string*` is `lib::std::string`. It names
`const std::vector<int>*` as a handle too, but not what Dazzle calls it. `vector<int>` is
not a name Dazzle can write, and two instances, `std::vector<int>` and
`std::vector<float>`, are two types, so they need two names.

**What it does today (T-0356).** A pointer to a standard library type with a plain name
(`std::string`, `std::mutex`) is a handle. A pointer to a template's instance is left out
with its reason, "its parameter `v` is `std::vector<int> *`", and no shim help. A program
reaches it through a shim of its own, whose handle has a name it chose (§15.6).

**Options.**

1. *Leave it out*, as today, and say so in §15.2: the shim names the handle.
2. *A name from the arguments*: `lib::std::vector_int`, `lib::std::vector_float`. Unique,
   but made up, and a long instance (`std::map<std::string, std::vector<int>>`) gets a
   long name.
3. *A name the manifest gives*, as `[cpp.instantiate]` does for a library's own templates:
   `[cpp.handles] "std::vector<int>" = "IntVec"`, a handle only, never instantiated.
   Explicit, and in the manifest beside the other things a project says about a library.

Recommended: 3, since it is how a library's own template already gets a name (§15.4), and
it keeps the handle opaque, as D-0147 wants. Needs a §21 row, and the D-0147 text says
which.

## Where the code is

| What | Where |
|---|---|
| A pointer to a standard library type becomes a handle | `map_type`'s `CXType_Pointer` arm, in `crates/dz_cppimport/src/clang.rs` |
| Which names are plain | `plain_std_name` in the same file |
| A handle declared for a type the header never shows | `adopt_handles` in the same file |
| `[cpp.instantiate]` read, for option 3's model | `crates/dz_project/src/lib.rs`, `["cpp", "instantiate"]` |

| What (built) | Where |
|---|---|
| The pointee mapped, and its arguments | `crates/dz_cppimport/src/clang.rs`, `std_instance`, `std_arg`, `std_template_path` |
| One handle per template; clashes | `adopt_instances`, `std_clash`, `clash_key` in the same file |
| The handle's parameters; its arguments named only | `crates/dz_check/src/lib.rs`, `collect_foreign`, `type_args` |
| Spelled in a wrapper | `crates/dz_c/src/wrap.rs`, `spell` |
