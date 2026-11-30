# Decisions

Every language design question the user has settled, and every one still open, one file
each: `D-NNNN-slug.md`. This is spec §18. **`D-00NN` is the decision the spec, the code and
the build log cite as `18.NN`** — D-0001 to D-0080 kept their numbers when §18's table
became files, so `18.32`, `§18.32` and `D-0032` all name struct inheritance. A new decision
takes the next free id and is cited as `D-NNNN`.

```bash
python tools/track.py decisions                  # all of them, one line each
python tools/track.py decisions --status open    # the questions still open
python tools/track.py show D-0032
python tools/track.py new decision "The question"
```

```markdown
---
id: D-0032
title: Struct inheritance
status: decided
---

The resolution, why, what was rejected, and the spec sections it shapes (§7.3).
```

`status` is `open` or `decided`. **The user decides; Claude proposes.** A decision is
written `decided` only once the user has made the call, in the same edit that adds its spec
§21 revision row. **Do not silently re-decide one**: if implementation shows a decision was
wrong, say so and ask. A reversal is recorded in the decision itself, saying which revision
reversed it and from what (as D-0009 records r63's), alongside its §21 row.

**A decision is a record of the day it was made, and the spec is what the language is
now.** Decisions are never deleted or rewritten, so one that was changed since says so in
its header, and so does the one that changed it:

```markdown
---
id: D-0015
title: May `?` wrap a pointer or reference?
status: decided
revised: r179 (D-0138)
---

**Revised since, by r179 (D-0138):** what is true now, in a sentence, with its § …
```

```markdown
---
id: D-0138
…
revises: D-0015, D-0093
---
```

- `revised:` names every revision and decision that changed this one, in whole or in part.
  It stays `status: decided`. The first line of the text says what is true now; the rest
  stays as it was written.
- `revises:` on a new decision names each earlier one it changes, and **`track.py check`
  fails until each of those says `revised: … (D-NNNN)` in turn.** Write it whenever a
  decision reverses, respells or narrows an earlier one, so the earlier one cannot be left
  saying what is no longer true: r179 did that to D-0015, which is how this rule came about.
- `python tools/track.py decisions --status revised` lists them: read one of those with the
  spec section it cites beside it.

43 were marked on 2026-11-30, from an audit of all 135 decided ones against the spec
(r179). It read 133 in full; the interop, library, codegen and macro decisions were checked
against the changelog and only spot-checked against §12, §14 and §15, so a stale one may be
left among those. The decisions are not on the website: it shows the language as it is.
