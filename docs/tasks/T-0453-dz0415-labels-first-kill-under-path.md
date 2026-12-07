---
id: T-0453
title: DZ0415 labels the first kill under the path it names, not the kill of that path
milestone: M12
status: done
kind: bug
area: ownership
---

Met in the roguelike's console (T-0138, 2026-12-07). The window's `read_console` clears the
line being typed and, on Up, puts the last one back:

```dz
fn recall(ui: &mut Ui) {
    ui.line.clear()
    ui.line = ui.last.clone()
}
```

Written with no clause, `DZ0415` said the body kills `ui.line`, which is right, since the
assignment kills the whole `String`. But its one label was on `ui.line.clear()`, reading
"kills `ui.line`", and the assignment had no label at all. `clear` kills only `ui.line@text`,
so the message sent the reader to the one line that does not do what it says, and it took a
smaller program to see which line did.

The cause: each path the clause misses is labelled at the first kill it covers, in body
order, and `ui.line` covers the kill of `ui.line@text` before it reaches its own.

Done: the label goes at a kill of the path itself when there is one, and at the first kill
under it otherwise (a path the clause names only by merging several kills under it). The
test, `a_missing_clause_is_labelled_where_its_path_is_killed` in `crates/dz_flow/tests/flow.rs`,
is the program above.

## Where the code is

| What | Where |
|---|---|
| A missing `kills` clause reported, one diagnostic with a label per place | `crates/dz_flow/src/ties/report.rs`, `report`, its loop over `Mismatch::Missing` |
| The test | `crates/dz_flow/tests/flow.rs`, `a_missing_clause_is_labelled_where_its_path_is_killed` |
