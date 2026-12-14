---
id: T-0022
title: Inlay hints for implicit `drop`s
milestone: M9
status: done
kind: deferral
area: editor
where: `dz_lsp/src/ide.rs`
---

**What this row is.** Items 6 and 7 of §17.4, the two editor features not yet built.

**Code actions** — offered on a selection or a cursor position rather than attached to a
diagnostic:

- **fill a `switch`'s arms** from the union or enum being matched;
- **insert `move()`** where a value is being copied and the copy is not wanted;
- **add `impl Drop`** for a type that owns something.

Note the overlap with [T-0073](T-0073-remaining-quick-fixes.md), and the difference: a
**quick fix** hangs off a diagnostic the compiler already produced, and the first two of
those are done. A **code action** is offered where there is no error at all — refactoring
rather than correcting. Filling a `switch` appears on both lists for that reason: as a fix
when the compiler has reported a missing arm, and as an action on a `switch` that is
complete but about to be extended.

**Inlay hints for implicit `drop`s** are the more interesting half. Dazzle's ownership model
is three special members and a `drop` that runs at a scope's end (§6.5), and *where* those
drops happen is the thing a programmer has to hold in their head. An inlay hint would show it
instead:

```dz
fn load() {
    let tex = Texture("hero.png")
    let snd = Sound("hit.wav")
    use_them(&tex, &snd)
}                               ‹ drop snd, tex ›
```

**Why it matters.** This is the feature that teaches the language. C++ programmers know
destructors run at scope end but not in what order; Rust programmers expect drops but not
Dazzle's rules about `move()` resetting its source (D-0033). A hint showing exactly what dies
where, in order, makes the model visible rather than something you learn by being surprised.
That is worth more than any one quick fix, and it is the item on this list to build first.

**What it would take.** `dz_flow` already computes every drop point — it has to, to emit
them — so the information exists and the work is exposing it: a query on an `Analysis`
returning drop sites with their spans and the locals dropped in order, then the LSP's
`textDocument/inlayHint` over it, and a setting in the VS Code extension since inlay hints
are the kind of thing people want off as often as on. `ide.rs`'s queries take an `Analysis`
and an offset and are tested without a client, so the test is a unit test over positions.

## Done (2026-12-14)

The inlay hints, split from the code actions, which are T-0655 (and where `move()` is gone:
D-0106 made moves implicit).

After a block's `}`, `drop snd, tex`: the values declared in the block whose type has a
`drop` (`TypeTable::needs_drop`), the last declared first, a function's by-value
parameters at its end, and each `defer` where it runs among them. Which values a move took
comes from the flow pass itself: `dz_flow::moved_at_block_ends` runs `Flow` on one body with
a recorder at each block end it reaches, and says which locals were moved on some path
there. A value moved on every path by the block's own statements (not inside a branch, a
loop, a closure, an `or`'s clause or the right of `&&` and `||`) is left out; one moved on
some path only is `x?`, and the tip says its drop runs on what is left. A block that ends
in a `return` or a jump shows nothing, as it drops there. It is the language's rule
(§6.5): a drop placement skips, freeing a region whole, no program can tell.

On the roguelike, `main`'s end reads `drop screen, ui, world, hall, defer, keeper,
save_path, defer`, which is the order its C drops them in. The setting
`dazzle.inlayHints.drops` (on by default) goes to the server as `initializationOptions`,
and changing it restarts the server. Spec §17.4 item 7 lists the hint as built.

| What | Where |
|---|---|
| What a block end has moved | `crates/dz_flow/src/lib.rs`: `moved_at_block_ends`, `Flow::ends` |
| The hints | `crates/dz_lsp/src/ide.rs`: `drop_hints`, `surely_moved`, `HintsShown`, `inlay_hints_shown` |
| The setting, read at start-up | `crates/dz_lsp/src/lib.rs`: `hints_shown`; `editors/vscode/package.json`, `extension.js` |
| Tests | `crates/dz_lsp/tests/ide.rs`: `drop_hints_*`; `crates/dz_lsp/src/lib.rs`: `the_editor_turns_drop_hints_off_at_start_up` |
