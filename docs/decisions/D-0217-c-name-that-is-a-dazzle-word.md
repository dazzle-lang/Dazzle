---
id: D-0217
title: A C name that is a Dazzle word is renamed in the recipe
status: open
---

**The user decided where, 2026-12-24: spec §15.1.** Raised by T-0971. Built by T-1036.

**A header's `match`, which no Dazzle source can write (§2.7), is given another name in the library's section
of `dazzle.toml`.** The other way was a spelling for such a name in the language, `r#match` as Rust has.

**Open: how it is written, chosen while building it and not yet the user's.**

1. **`rename = { match = "match_", "Style.in" = "in_" }`**, a table on one line beside `keeps` and `frees`,
   as `options` is. The other form, a `[cpp.libs.<name>.rename]` table, reads better with many names; both could
   be taken.
2. **A field is `"Type.field"`**, as `same_thread` names one, and a method or an enumerator `"Type::name"`, as
   Dazzle names one.
3. **The recipe's other keys use the new name**, `keeps = ["match_"]`: they are matched to what Dazzle sees.
4. **Any name may be renamed**, not only a word Dazzle keeps. A recipe that does it to tidy a library makes its
   documentation harder to follow, which is its author's to weigh.
5. **A name with nothing to rename, or one taken already, is an error** (`DZ0004`), so a library's update that
   drops or adds one is noticed.
