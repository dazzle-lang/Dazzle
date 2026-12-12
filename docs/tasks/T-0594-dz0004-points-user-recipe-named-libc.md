---
id: T-0594
title: DZ0004 points a user recipe named `libc` at `binary_heap.dz` as std's
milestone: none
status: done
kind: bug
area: tooling
---

A project recipe named `[cpp.libs.libc]` clashes with std's own (`DZ0004`, "library `libc` has
two recipes"), which is right, but "first declared here" points at
`<std>/collections/binary_heap.dz:1:1`, not at std's recipe.


Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

The standard library's `libc` recipe is made by the compiler and written in no file, so the
"first declared here" label fell back to `std`'s first source. A recipe that clashes with
`std`'s is now told so on its own, "library `libc` is the standard library's", at the
manifest's line alone, with spec §14.2's reason: only `std` names it. A clash between two
manifests still points at both.

| Where | |
|---|---|
| `crates/dz_project/src/lib.rs`, after the modules load | the two-recipes check, which knows the prelude's recipes by their module |
| `crates/dz_driver/tests/cmake.rs` | `a_recipe_named_like_std_s_own_is_refused_at_the_recipe_alone` |
