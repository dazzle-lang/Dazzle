---
id: T-0015
title: Show why an imported declaration was left out
milestone: M7b
status: done
kind: feature
area: interop
where: `crates/dz_cppimport` (`Header::skipped`); `crates/dz_resolve/src/walk.rs`; `crates/dz_check/src/check.rs`; `crates/dz/src/api.rs`; `crates/dz_lsp/src/ide.rs`
---

**Rewritten 2026-12-05** from a probe of C++ import through the C output. The October text
listed what was skipped in 0.1. Function pointers, its main item, have since been imported:
`int apply(int (*f)(int), int x)` takes a Dazzle `fn`.

**What is wrong.** The importer leaves out what Dazzle cannot map. It records each one, with
its reason, in `Header::skipped`, and the per-user cache on disk keeps that list. Nothing
reads it. So a program that names one is told only that the name does not exist:

```
error[DZ0305]: `Buffer` has no member `live`          (a static member function)
error[DZ0305]: namespace `pr` has no `ramp`           (returns a std::vector<float>)
error[DZ0505]: `Named` has no field `numbers`         (a field of type std::vector<int>)
error[DZ0520]: `StrVec` has no method `push_back`     help: did you mean `pop_back`?
```

`dz api lib` lists what was imported, and nothing of what was not. The last help points
away from the cause. C++ operators (`operator+`) are left out with no record at all
(`collect_methods`' `continue`). So are fields that `drop_dangling` removes (T-0354).

## Where the code is

| What | Where |
|---|---|
| The list | `Header::skipped` and `Skipped { name, loc, reason }` in `crates/dz_cppimport/src/lib.rs`; filled by `Walker::skip` and `drop_dangling` in `clang.rs` |
| Operators left out without a record | `collect_methods` in `clang.rs`, "An operator is spelled `operator+`" |
| A path that names nothing | `crates/dz_resolve/src/walk.rs`: "namespace `{owner}` has no", "`{owner}` has no member", "module `{module_name}` has no" |
| A field or method that does not exist | `crates/dz_check/src/check.rs` ("has no field") and the method lookup that reports DZ0520 |
| `dz api` | `crates/dz/src/api.rs` |
| Hover and completion | `crates/dz_lsp/src/ide.rs`, `hover` |

**What to build.**

1. **Record everything left out.** That includes operators until T-0358 imports them, and
   fields and methods (T-0354). Record each under the name a program would write it by,
   `Buffer::live` or `Named.numbers`, so a lookup can find it.
2. **Errors.** Where the resolver or checker fails to find a name, look it up among the
   header's left-out names first. If it is there, keep the code (DZ0305, DZ0505, DZ0520) and
   add a note: "`live` is in the header, but was left out of the import: a static member
   function (§15.2)". Skip the "did you mean" in that case. A reason from D-0147 (a
   standard library type) also gets T-0356's shim help.
3. **`dz api`.** After a module's declarations, print "left out of the import:" and one line
   for each, with its reason. `dz api lib::Buffer` prints the class's own.
4. **The editor.** Completion after `Buffer::` does not offer a left-out name. Hovering an
   unresolved one shows the reason, as the error does.

**Done when**
- A header with one declaration of each kind left out has a `crates/dz/tests` snapshot of
  the errors. The kinds are: a static member function, an operator, a field of a missing
  type, a method using a missing type, a function returning a standard library type, and a
  variadic that is not printf's kind. Each error carries its note.
- A test pins the "left out" section of `dz api` for the same header.
- A test in `dz_lsp` pins the hover over one of them.

**Done (2026-12-05).** Every left-out declaration is recorded with its namespace
(`Skipped::scope`), operators included. The resolver keeps them as `Resolution::left_out`,
keyed by `LeftOutIn` (the module, a namespace, or a class by its C++ path), and DZ0305,
DZ0505 and DZ0520 carry `dz_resolve::left_out_note` in place of a "did you mean". `dz api`
prints "left out of the import:" for a module and for a class. Hover over such a name shows
the note, read off the error. Completion never offered them, as they are not symbols.
Tested by `what_a_header_left_out_is_named_with_its_reason` in `crates/dz/tests/api.rs`
(both snapshots) and `hover_on_a_left_out_member_says_why` in `crates/dz_lsp/tests/ide.rs`.
The shim help for a standard library type is T-0356's.
