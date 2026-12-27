---
id: T-1434
title: The second reference checker decides in dz check, beside the first
milestone: M22
status: done
kind: feature
area: flow
filed: 2026-12-27
---

`dz check`, every build and the editor run both checks of references: the one that reads the tree (`ties`) and the one over simple instructions (T-1394). They were written apart, so that a mistake
in one is not one in the other.

- **What either refuses is refused**, told in the words of the first where both do.
- **Where the first says only that it cannot follow a value, `DZ0436`, the second decides.** So a parser that keeps its current token, a loop over the pieces of a list of view structs and a sort of a list of pairs are accepted.
  Not where the first has another complaint in the same function: it was tried, and T-1433, a hole in the second that every corpus had missed, says that it is too soon.
- A function with another mistake is not asked about by the second: what follows from that mistake would be one more error.
- **What a second check reads of other functions is not kept by the editor.** A body's findings are kept by its text and the program's signatures (T-0023), and what an `Rc` keeps ends by what other bodies do.

Left for after 0.6: the second decides alone, and what the first does of references goes. T-1374, T-1378, T-1380 and T-1381, good programs that the first refuses, are done then.

## Where the code is

| What | Where |
|---|---|
| who decides | `crates/dz_flow/src/lib.rs`: `decide`, and `check_defaults` for each `impl` |
| whether other bodies were read | `crates/dz_flow/src/steps/ties/program.rs`: `with_others` |
| the second check | `crates/dz_flow/src/steps/ties.rs`, and its folder |
