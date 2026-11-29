---
id: T-0311
title: Land the roguelike branch: one commit, a pull request, CI on three platforms
milestone: none
status: done
kind: feature
area: tooling
---

**Start here.** Left on 2026-11-29, when the user stopped the session: the work of that day
is on a local branch and has been pushed nowhere.

**What it is.** The branch `roguelike-and-review-fixes`, cut from `master` at `a00c2f1`,
holds:

- `9cdadf8`: two task files an earlier session left uncommitted (T-0295's notes, T-0301);
- `8bacc56`: the roguelike (`examples/roguelike`, `tests/run/roguelike_sim`), the fixes it
  led to (T-0302 to T-0304, T-0306, T-0307, T-0309, T-0310, two rows of T-0308), their
  tests, and the plan and task changes;
- a third commit with this file and the tasks filed beside it.

It exists only in the checkout it was made in. A session on another machine, or in the
cloud, sees none of it, and its `docs/tasks.md` does not list these tasks.

**Why it matters.** Everything was run on one Linux machine. `tests/run/roguelike_sim`
compares eight games' outcomes exactly, and that has not met macOS or Windows; the fixes
are in `dz_flow` and `dz_check`, where CI's three platforms and two compilers are the test.
Until it lands, `master` still has the bugs the tasks call done.

**Why it is this way.** The user asked for a commit and then to stop, not for a push.

**What it would take.** No language change.

1. In that checkout: `git switch roguelike-and-review-fixes`. The SessionStart hook's
   `git pull --ff-only` fails there, since the branch has no upstream; that is expected.
2. `git fetch` and rebase onto `origin/master` if it has moved. `docs/tasks.md` is
   generated: after a rebase run `python3 tools/track.py index`.
3. `cargo test --workspace --no-fail-fast`. It passed on 2026-11-29 with one snapshot
   accepted, `check__hir_typed.snap`, whose whole diff was `chars()` moving from `String` to
   `Text` and the new `impl Iterable for &str`.
4. A pull request merges by rebase and is one commit: squash the three into one, or open
   one for `9cdadf8` and one for the rest. The user's choice.
5. Push, open it, and read CI. If the roguelike's `expected.txt` differs on a platform, the
   cause is in what the game computes, not in the test: its random numbers are its own and
   integer, and sight divides two small floats once per cell.
6. After it lands: back to `master`, pull, delete the branch.

Then [T-0312](T-0312-roguelike-under-sanitizers-its-memory-over.md), and
[T-0138](T-0138-game-ten-thousand-lines-test-ties.md)'s "Next".
