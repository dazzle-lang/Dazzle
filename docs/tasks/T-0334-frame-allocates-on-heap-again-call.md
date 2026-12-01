---
id: T-0334
title: "A frame allocates on the heap again: a call's String passed to format!, and a let given a switch's value"
milestone: M22
status: done
kind: feature
area: ownership
---

**Found 2026-12-01**, adding the game-over screen's frames to
`tests/bench_programs/roguelike_frames` (T-0138). T-0312 measured that a frame of the
roguelike's window allocates nothing on the heap with regions on, over 2,000 turns. It
allocates 2.85 a frame now, at `HEAD` before any change of that day (valgrind, clang++
`--release`, `roguelike_frames 2000 0` against `2000 4`: 4,695 and 27,491 allocations; with
6,000 turns, 2.1 a frame). The frames added for the title and the game-over screen allocate
about 2.9 each for the same reasons.

**Where they come from.** Valgrind's allocation tree (`--xtree-memory=full`) of the 4-frame
run puts 22,798 allocations on one line, as many as the frames add (22,796): `Item::label`'s
`name.clone()`, called inside the pack's `format!("{} {}{}", i + 1, item.label(), …)` in
`draw_panel`. `label` arrived when the game grew to 4,600 lines (a2a8ffe), after T-0312 was
measured, and a name past a `String`'s 15 inline bytes ("strong healing potion", "potion of
regeneration") is copied to the heap. At
300 turns the pack holds none, which is why a short run shows nothing.

`dz placements` names the two rules, both in `crates/dz_flow/src/placement.rs`:

| The site | What `dz placements` says | Heap allocations a call, regions on |
|---|---|---|
| `let line = format!("1 {}", t.name)` | `region: …; drop skipped` | 0 |
| `let line = format!("1 {}", t.label())`, `label` returning `name.clone()` | the call: `heap: a temporary` | 1 |
| `let line = switch k { case 0 { format!(…) } default { … } }` | `heap: the value of a block` | 1 |

1. **A temporary the statement uses and drops** (`Escape::Stays` in `temporary`) goes to
   the heap. The call's result is that temporary, so the callee's result placement is the
   heap, and `clone`'s `#placement` with it. The scope region would hold it until the scope
   ends rather than the statement; in a loop that is a pass's region, so it would not grow.
2. **A block's tail value** (`is_tail_value` in `escape_of`, "the value of a block") leaves
   its block, so a `let` whose value is a `switch` or an `if` gets no region, though the
   `let` it goes to would have had one.

**What done looks like.** Both placed in the region of the scope they are used in, when
that scope has one, and `roguelike_frames` back to no heap allocation a frame with regions,
measured as T-0312 did: `valgrind` total heap usage at 0 frames a turn against 4, both over
6,000 turns, so the late game's long names are in the pack. The loop rule in
`tools/bench_regions.py` must still hold. Then T-0138's frame-loop claim is true again.

A program to start from, each case in a function of its own, run under valgrind for its
`total heap usage`:

```dz
struct Thing {
    pub name: String

    pub fn label(&self) -> String {
        return name.clone()
    }
}

fn by_call(t: &Thing) -> usize {
    let line = format!("1 {}", t.label())   // heap: a temporary
    return line.len()
}

fn by_switch(t: &Thing, k: i32) -> usize {
    let line = switch k {                   // heap: the value of a block
        case 0 { format!("1 {}", t.name) }
        default { format!("2 {}", t.name) }
    }
    return line.len()
}
```

with `name` longer than 15 bytes, so the copy cannot be inline.

## Where the code is

| Piece | Where |
|---|---|
| A value no `let` keeps, and where it goes | `temporary`, `crates/dz_flow/src/placement.rs` |
| A block's value followed out to the `switch` or `if` it is the value of | `valued_by`, the same file, called by `propose` and `copied_by_value` |
| What becomes of a value, a block's tail value included | `fate_as` (`is_tail_value`), the same file |
| The region check's walk, which passes a block's value as a copy | `stmt`'s `StmtKind::Expr` arm, `crates/dz_flow/src/ties/body.rs` |
| What each site was given, as the hover says it | `dz placements <dir>` |
| The frame loop, with the title and the game-over replay | `tests/bench_programs/roguelike_frames` |
| T-0312's measurement, which this undoes | `docs/tasks/T-0312-roguelike-under-sanitizers-its-memory-over.md` |
| The tests | `a_temporary_and_a_block_value_go_where_their_scope_puts_them`, `crates/dz_flow/tests/placement.rs`; `tests/run/region_temporaries` |

## Done (2026-12-01)

Both placed in the region of the scope they are used in, and a third rule found on the
way: `label`'s `default { name.clone() }` was not a site at all, since a copy was one only
where it is taken by value and a block's value did not count. A `while` condition's
temporaries keep the heap (it runs on every pass, outside the pass's block), and an arm's
value pushed on every pass of a loop keeps it too, since it is made on that arm's path only.

`roguelike_frames`, clang++ `--release`, valgrind's total heap allocations over 6,000 turns:
0 frames a turn 14,735 before, 13,136 after; 4 frames a turn 67,672 before, 13,136 after (the frame loop with its title and game-over replay, as committed in 42d1017).
No heap allocation a frame, and the same checksum with `DZ_REGIONS=0`. The loop rule in
`tools/bench_regions.py` holds. `docs/log/m22-placement.md` has the rest.
