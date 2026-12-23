---
id: T-0855
title: The session hooks mislead in cloud sessions
milestone: none
status: done
kind: bug
area: tooling
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-71](../audit-2026-12-22.md#aud-71): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `tools/hooks/old_bugs.py`
- `tools/hooks/ci_status.py`

Done 2026-12-23. `tools/hooks/pull.py` takes the place of the `git pull --ff-only` in
`.claude/settings.json`: a branch that follows none is compared with `origin/master`, moved on to it when
it only lacks what is there, and said to be the same, ahead or diverged; only a diverged branch or a fetch
that failed says to tell the user. `track.py new` writes a `filed:` date, which `old_bugs.py` goes by (the
37 open bugs were dated from this full history). `ci_status.py` passes over a run whose jobs were all
skipped. Tried in throwaway repositories: following, the same, ahead, behind, diverged, no remote.
