---
id: T-1094
title: An error's message built on the heap is freed by nobody
milestone: none
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

GAME-50 of `docs/audit-game-2026-12-24.md`: `or { e -> …; return }` leaked `e`'s message.

The way the handler is left was not the cause. An error's message is built where the caller keeps the error
(T-0617). When that is a region, the handler drops nothing, whether it returns or ends, because the region frees
the message whole. So a failing function must never leave a message on the heap for a caller that placed the
call. Three did:

| Who | Why it was on the heap |
|---|---|
| `error(…)` in a body with a value whose `drop` moves something out of it, a static's included | the region check sends everything such a body builds to the heap, as that `drop` may take it. A message is out of its reach: only the `return` ever holds it, so it stays where the caller keeps it |
| `return g()`, in such a body | `g`'s call is on the heap, and the error was handed on as it was. `or return` copied it to where the caller keeps it (T-0638), and `return g()` does now |
| a closure that may fail | a closure builds on the heap whatever placement it is passed. A call of a function value is not trusted to have used it: its error is dropped, and copied when it is handed on |

The closure's needed no such `drop`: any error from a closure whose caller had a region leaked.

**How it was looked for.** 23 ways to make an error times 22 ways to leave a handler (a value, `return`,
`return error(…)`, `break`, `continue`, a label, one handler in another, `e` moved, kept or unread, a closure, a
function value, a pass of a `parallel for`), each with regions and with everything on the heap, under
`--track-memory`: nothing leaks. With everything on the heap nothing leaked before either, so every way out of a
handler drops `e` where it has to.

A panic leaves through no handler's end, and frees nothing by design.

**Where memory goes** changed for these messages alone, from the heap to where the caller keeps them. The
snapshot of what leaves a region gains only the new test programs' lines. Nothing was timed: the C of every bench
program is the same to the byte but `roguelike_frames`, by one line. The roguelike's console calls its commands
through function values, and now drops the error of one that fails (`console.dz`).

## Where the code is

| What | Where |
|---|---|
| The region check, and the message it lets be | the end of `analyse_regions` in `crates/dz_flow/src/ties/body.rs`, `is_error_message` in `crates/dz_flow/src/placement.rs` |
| Whether a region frees a call's error, and whether it must be copied | `region_frees_error`, `error_elsewhere`, `rehome_error` in `crates/dz_c/src/lower/or_clause.rs` |
| `return g()` | `return_passed` in `crates/dz_c/src/lower/returns.rs` |
| The test, which leaks 13 messages without this | `tests/run/error_messages_freed` |
