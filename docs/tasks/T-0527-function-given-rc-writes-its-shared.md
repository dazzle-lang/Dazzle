---
id: T-0527
title: A function given an Rc writes its shared value while its caller views into it: a use after free in safe code
milestone: M5
status: open
kind: bug
area: ownership
---

**Needs no input.** Found on 2026-12-10 while checking T-0395's fix, which it predates: the
0.4 compiler accepts it too. A read of freed memory in safe code.

```dz
struct Unit {
    pub name: String
    pub hits: i32
}

fn rename(other: &mut Rc<Unit>) {
    if let &mut m = other {
        m.name = String("z")
    }
}

fn main() {
    let mut rc = Rc<Unit>(Unit{ name: String("a long enough name to live on the heap, not inline at all"), hits: 0 })
    let mut other = rc.clone()
    if let &n = rc {
        let text = n.name.as_str()
        rename(&mut other)       // frees the text `text` views: should be DZ0413 below
        println!("{}", text)    // printed garbage, DZ_REGIONS=0, Linux
    }
}
```

The same write made in `main` itself, `if let &mut m = other { m.name = String("z") }`, is
refused: every `Rc<Unit>`'s value is one place in a body (D-0094 point 2), so the write
through `other` ends the view through `rc`. Through a call it is not. `rename`'s kill is
of its own body's shared place, a guard local, which no clause names, so `rename` needs
no `kills` and its caller sees no kill.

**What a fix has to do.** A kill under a body's shared `Rc<T>` place is a kill through every
input that reaches an `Rc` of a type whose value may be the same (`handles_meet`): either
the callee's clause must say it, `kills other[*]` or a spelling the spec settles, which
would be a language change (the user's call), or, as the parallel check already does with
`handles`, the caller takes any call given a writable path to such an `Rc` as killing
what its shared place holds. The second needs no new spelling; it is what the parallel
check's `handles(…, write, …)` does for §22.4. Add the program above to
`tests/flow/rc_shared_value.dz` as refused, beside a call given `&Rc<Unit>` only, which
cannot write and stays accepted.

## Where the code is

| What | Where |
|---|---|
| The shared place of a body's `Rc<T>`s | `shared_root` and the `Guarded` arm of `expr`, `crates/dz_flow/src/ties/body.rs` |
| How a call's kills reach the caller's views, `Rc`s included | the call's clause loop around `through_handle`, `crates/dz_flow/src/ties/body.rs` |
| What a parallel call reaches through `Rc`s | `handles`, used by `record_parallel` |
| The tests | `tests/flow/rc_shared_value.dz` |

