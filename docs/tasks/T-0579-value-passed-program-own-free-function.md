---
id: T-0579
title: A value passed to a program's own free function with `sends` or `in` is placed on the heap
milestone: none
status: open
kind: bug
area: memory
---

A function that says `sends name to names`, or returns `in (a@home, b@home)`, tells its caller
where the value ends up, and spec §6.7 says callers place by it. Through a method the caller
does: `names.push(name)`, or a program's own method with `sends v to self`, puts `name` in the
list's region. Through a free function it does not, and the value goes on the heap. Still so
after T-0566.

```dz
fn keep(names: &mut List<String>, name: String) kills names@items sends name to names {
    names.push(name)
}

fn longer(a: String, b: String) -> String in (a@home, b@home) {
    if a.len() >= b.len() {
        return a
    }
    return b
}

fn main() {
    let mut names = List<String>()
    let name = String("Ada Lovelace, the first programmer")
    keep(&mut names, name)                 // name: heap, passed to `keep`
    let first = String("Ada Lovelace, the first programmer")
    let second = String("Grace Hopper, who wrote the first compiler")
    let kept = longer(first, second)       // both: heap, passed to `longer`
    println!("{} {}", names.len(), kept)
}
```

Safe, only cautious: the value could live in `main`'s region.

| Where | |
|---|---|
| `crates/dz_flow/src/placement.rs` | `Cx::stored_by`, which handles only `Callee::Method` receivers |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
