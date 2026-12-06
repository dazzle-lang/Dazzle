---
id: T-0422
title: An unneeded #[main_thread] is an error, not a warning
milestone: M19
status: dropped
kind: design
area: concurrency
---

**The user's decision.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 2 of its report.

**What it is.** §22.5 holds `#[main_thread]` to the body as a `kills` clause is: lacking it
where the body needs it is an error (DZ0592), and having it where nothing needs it is an
error too (DZ0593). The agent asked for the second to be a warning: the mark only keeps a
function off other threads, so an unneeded one restricts callers but cannot make a program
wrong.

**Why it is this way.** The same rule as `kills` clauses: a mark that says more than the
body does misleads a reader about what the function touches, and `dz fix` removes it, so the
error costs one command. A `virtual` method and a trait's default may already say it without
needing it, for what replaces them.

**What it would take.** A language change if made (a §21 row, and the rule in §22.5).
Options:

1. **Keep the error** (today). Consistent with `kills`, and `dz fix` mends it.
2. **A warning**, as an unused import or variable is: the program builds, and the mark
   still says what the function may not do. Then a mark may also be written on purpose, to
   reserve the right to touch a static later without changing callers, which an error
   forbids.
3. **Allowed when written on purpose**, with a reason (`#[main_thread(reserved)]`), an error
   otherwise.

What the agent met was mostly [T-0411](T-0411-dz0593-does-not-say-that-any.md): it marked the
function because it wrongly thought the type required it. That is fixed by the message
whichever is chosen here.

**Decided 2026-12-06 (the user):** option 1, **keep the error**. What the agent met was the message, which T-0411 fixed; `dz fix` removes an unneeded mark.
