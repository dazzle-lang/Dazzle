---
id: T-0760
title: A `let` of a `&mut` parameter keeps the reference, so a value saved before a write changes with it
milestone: none
status: done
kind: design
area: ownership
---

Found 2026-12-20 in a game's hand-written JSON reader, which returned no entries and reported
nothing. A design for the user: the rule is the spec's (§5, D-0035); the question is whether
this use of it should be refused or warned about.

**What it is.** A scanner that takes its position as `&mut usize` and remembers where a token
started:

```dz
fn advance(i: &mut usize) {
    let start = i            // another &mut usize, to the same place
    i += 3
    println!("{} {}", start, i)   // 3 3: `start` moved with `i`
}

fn advance_copy(i: &mut usize) {
    let start: usize = i     // a copy
    i += 3
    println!("{} {}", start, i)   // 0 3
}
```

The reader's `text.cut_bytes(start, i)` was then always empty, and every string and number
it parsed came out empty. Three functions had the same line. Nothing is reported, and C,
C++, Odin, Go and Zig programmers all expect `start` to hold the number. In C the parameter
would be a pointer and `start = *i` would be spelt out. In Rust, `let start = i` moves the
`&mut`, so the next `i += 3` is an error, not a silent alias.

**Why it is this way.** §5, "Reading through a reference": a `&T` or `&mut T` is accepted
where a `T` is wanted and copies, "Where no type is wanted, a reference stays a reference:
`let r2 = r` is another `&T`" (D-0035). So `start` is correct by the spec. It is the one
place where writing a reference parameter like a value gives a different program, not an
error.

**Why it matters.** Saving a position, a count or an old value before changing it through a
reference is common in parsers, cursors and state machines. The result is not a crash but a
wrong value, found (if at all) far from the line that caused it. This one cost the most time
of everything found in that game.

**What it would take.** Compiler work in the checker if it is a diagnostic. A §21 row and a
change to D-0035 if the rule changes. The options:

1. **A warning when an un-annotated `let` binds a reference to plain data, and the place is
   written through another name while the binding is still read.**
   - The help says to write `let start: usize = i` for a copy, or `let start = &i` if a
     reference was meant.
   - This catches exactly this case and leaves every `let r2 = r` that is only read alone.
   - Needs the checker to see that the binding is read after a write through the other
     name. Whether the ties check's flow already gives that was not looked at.
   - Recommended.
2. **`let x = r` of a `&mut` to plain data copies; `&r` asks for the reference.**
   - The same rule as for a `T` wanted, and likely what most writers mean.
   - But it changes D-0035 for every type of plain data, and a generic body would read
     differently for plain data and for move-only `T`.
3. **Keep the rule and teach it**: a line in `docs/agents/write-a-program.md` and the tour.
   - Costs nothing, catches nothing.

## Done (2026-12-20)

The user's call, after asking how Rust does it (Rust refuses two live names for one `&mut`)
and that an error would refuse a correct program: a warning, D-0035 unchanged. DZ0927 warns
when `let x = r`, with no type written and `r` a local `&mut` to plain data, has `x` read
after a write through `r` (an assignment whose place is reached from `r`). The help gives
`let x: T = r` for the value and `let x: &mut T = r` for the reference, either of which
silences it. A copy only read before the write, or written through itself and its source
read after, is not warned of. The checker notes each such `let` (`ref_copies`) and looks at
the finished body (`warn_saved_references`), by source order: a read in a loop before the
write that the next turn would see is not caught. §5 says when it warns; `dz explain
DZ0927`, `tests/errors/reference_saved_as_value.dz`, the tour's references page and the
primer. Over `tests/workspace/typed/`, the examples and `std` it found nothing.

## Where the code is

| What | Where |
|---|---|
| the `let`s noted | `crates/dz_check/src/check.rs` `stmt`, the `StmtKind::Let` arm (`ref_copies`) |
| the warning | `crates/dz_check/src/check.rs` `warn_saved_references`, from `finish` |
