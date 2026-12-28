---
id: T-1493
title: The parent of a listed path with a backslash in a name was another path
milestone: M12
status: done
kind: bug
area: stdlib
filed: 2026-12-28
---

Found 2026-12-28 by the audit, on Linux. What T-0867 left: `Directory::list` keeps a `\` in a name, which on Linux and macOS is a
letter like any other, and what is worked out from such a path did not. In a folder that holds a folder `we\ird`, with a file in it:

```dz
fn main() {
    for &d in Directory::list(&Path("in")) or return {              // in/we\ird
        for &f in Directory::list(&d) or return {                   // in/we\ird/a.txt
            println!("{}", f.parent().as_str())                     // in/we/ird, which is not there
        }
    }
}
```

`parent`, `with_extension` and `join("")` made their answer with `Path(…)`, which turns every `\` into a `/`. So a file written beside
another, `f.with_extension("bak")`, went to another folder or failed.

## Done (2026-12-28)

They keep the text there is (`Path::part`); the extension given is still read as `Path(…)` reads it. Nothing changes on Windows,
where no name holds a `\`. Test: `the_parent_of_a_listed_path_keeps_a_backslash`, on Linux and macOS.

## Where the code is

| What | Where |
|---|---|
| `part`, `parent`, `with_extension`, `join` | `crates/dz_project/src/std/io/path.dz` |
| the test | `crates/dz/tests/run/command.rs` |
