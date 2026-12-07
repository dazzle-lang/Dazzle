---
id: T-0465
title: Must a function type and an extern fn say where their result points?
milestone: M12
status: done
kind: design
area: ownership
---

**The question, for the user.** D-0155 says every result that points says `in`, and T-0463
made that hold for every function and method with a body, and every method without one
(`DZ0439`). Two were left as they were, not yet asked:

- **A function type**, `fn(a: &T) -> &T`, whose result with no `in` is still anywhere in
  its one view input, and with several inputs `DZ0570`. Requiring it would make every
  callback type that returns a view write `in a`, and a function stored in one would be
  held to that clause exactly (`DZ0568`).
- **An `extern fn`**, which is C's: it has no body to read, and the importer writes its
  signature. Its result with no `in` is anywhere in its one view input, as before.

Options: (a) both must say it, as D-0155's "every result" reads; (b) a function type must,
an `extern fn` keeps its reading; (c) both keep it, and D-0155 says so. Recommended: (b),
since a function type is written by hand and read by every caller, and an `extern fn`'s
clause would only restate the default the importer already chose.

**Answered** by the user on 2026-12-07: **(b)**.

**Built** (r230, 2026-12-07). `untied_fn_type` refuses a function type with one view input
and no `in` (`DZ0439`). Where the parameter has a name and the type is written where its
result can be found, `dz fix` writes `in p@*`, which is what no `in` meant, so applying it
changes no program; an unnamed parameter gets help to name it. A narrower `in` is not what a
fix may write: since D-0155, `in p` is `p`'s own bytes, and a function `-> &i32 in self.a`
does not fit it (`DZ0572`), which `method_values` showed. Function types written as a
binding's type, `let f: fn(…) -> &T = …`, are now checked as those in parameters, results
and fields were, every clause and not only `in`. Only two function types in the repository
said no `in`, both in tests; std, the examples, the docs and the site had none.

## Where the code is

| What | Where |
|---|---|
| A function type's result with no `in`, refused, with its fix | `crates/dz_check/src/ties.rs`, `untied_fn_type`, `FnTypeError` |
| The written type followed beside the checked one, for the fix's place | `crates/dz_check/src/ties.rs`, `check_fn_types`, `fn_types`, `written_fn` |
| Reported with the fix | `crates/dz_check/src/lib.rs`, `report_fn_types` |
| Where function types are checked: parameters and result, fields, a binding's type | `crates/dz_check/src/lib.rs`, `check_ties`; `crates/dz_check/src/check.rs`, `MemberKind::Field` and `StmtKind::Let` |
| The `extern fn` exemption, kept | `crates/dz_check/src/ties.rs`, `untied_result` (`f.is_extern`) |
| The tests | `tests/workspace/typeerrors/src/errors.dz` (`one_ledger`, `one_unnamed`, `Picker`, `bound_untied`), `tests/workspace/typed/src/typed.dz` (`picks`), `crates/dz/tests/fix.rs` |

## Where the code was before

## Where the code is

| What | Where |
|---|---|
| A function type's result with no `in` | `crates/dz_check/src/ties.rs`, `untied_fn_type` |
| A function's, and the `extern fn` exemption | `crates/dz_check/src/ties.rs`, `untied_result` (`f.is_extern`); `crates/dz_flow/src/ties/report.rs`, `report_missing_in` (`!sig.has_body`) |
| How a result with no `in` is read at a call | `crates/dz_flow/src/ties.rs`, `effects` (`ReturnTie::Elided`) |
| What T-0463 decided and left | `docs/tasks/T-0463-reference-or-view-struct-result-must.md` |
