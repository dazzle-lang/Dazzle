---
id: T-0465
title: Must a function type and an extern fn say where their result points?
milestone: M12
status: open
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

**To build, once answered.** The checker's `untied_fn_type` gains the `DZ0439` case for a
function type, with a fix where its parameters have names; `dz fix` over std, the examples
and `tests/`; spec §6.7, D-0155, a §21 row and the site, as T-0463 did.

## Where the code is

| What | Where |
|---|---|
| A function type's result with no `in` | `crates/dz_check/src/ties.rs`, `untied_fn_type` |
| A function's, and the `extern fn` exemption | `crates/dz_check/src/ties.rs`, `untied_result` (`f.is_extern`); `crates/dz_flow/src/ties/report.rs`, `report_missing_in` (`!sig.has_body`) |
| How a result with no `in` is read at a call | `crates/dz_flow/src/ties.rs`, `effects` (`ReturnTie::Elided`) |
| What T-0463 decided and left | `docs/tasks/T-0463-reference-or-view-struct-result-must.md` |
