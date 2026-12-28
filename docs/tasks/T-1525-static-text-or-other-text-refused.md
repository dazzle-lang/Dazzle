---
id: T-1525
title: Static text beside other text is refused by an `or`
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-28
---

**What was wrong.** `found or s.as_str()`, of a `(const &str)?`, was refused with `DZ0523`: the fallback is held to the type on the
left. It had been so where the type was written; T-1492 made it so for `let found = if c { kind.name() } else { none }` too, which was
a `(&str)?` before it, and was accepted. `names.get(&k) or s.as_str()`, of a map of static text, was refused as well.

**What was done.** An `or` is held to what the arms of an `if` are (D-0277): static text beside other text is text, in a tuple as
alone, and the whole is a `&str`, tied to both. A literal beside static text stays static. The clause is checked again only where it
did not fit.

Found by running programs that were valid before T-1492 with the compiler from after it.

`or_clause_settled`, `crates/dz_check/src/check/or_clause.rs`. Tests: `tests/run/static_text_kept`, and `static_text_or_other_text.dz` of `tests/errors`.
