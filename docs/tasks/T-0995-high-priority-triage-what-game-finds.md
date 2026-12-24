---
id: T-0995
title: High priority: triage what a game written in Dazzle finds wrong
milestone: none
status: open
kind: bug
area: language
filed: 2026-12-24
---

**High priority**, asked for by the user on 2026-12-24: a game is written in Dazzle so that both get better.

`docs/audit-game-2026-12-24.md` holds everything the game has found wrong or in the way, 43 entries by the end of its first day. None is a task yet, on purpose. Go through them:

1. Run the entry's program on the current `master`. If it is fixed by now, say so in its entry.
2. A bug becomes a task of its own (`kind: bug`), worst first. GAME-15 first: it calls the wrong function (done, T-0996). Then GAME-28, which lets safe code race, GAME-29, a leak, GAME-30, GAME-01, which fails in the C compiler, and GAME-02, which gives other numbers with another compiler.
3. An entry that asks what the language should do becomes an open decision, for the user to settle. Do not settle it here.
4. An entry that is refused gets its reason, in the entry.
5. Each entry's row in the table then names its task or decision, as in the audit of 2026-12-22.

The file grows while the game and the SDL 3 binding are written. This task is done when every entry in it has an answer; entries added later open a new round.
