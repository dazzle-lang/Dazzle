---
id: T-0527
title: A function given an Rc writes its shared value while its caller views into it: a use after free in safe code
milestone: M5
status: done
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

## What was done (2026-12-10)

The second way above, with no new spelling: the caller takes a call that may write an
`Rc<T>`'s value as ending its views into the value of every `Rc<T>` whose value may be the
same (`handles_meet`), what the value owns and not its plain fields (`KillKind::Call` on the
shared root's `@value`). A call may write one when it is given a handle through `&mut` or by
value, or something holding one so (`handles_reached` of the argument's type, unless its
parameter is `&`), or the receiver so; when a closure given to it captures one other than
through `&` (a `&` capture of a `&mut` still writes); and, for every `Rc` type, when it calls a
`view fn` whose captures are not known here. `std`'s calls write none: its generic code cannot
open a caller's `T`, and `Rc`'s and `Weak`'s own methods only count owners, so `rc.clone()`
and `list.push(rc.clone())` end nothing. Spec §14.5, r238.

The whole suite, every example and the roguelike included, gained no refusal.
`tests/flow/rc_shared_value.dz` has the program above refused, by `&mut`, by value and in
a closure, beside reads through `&`, a clone, a count and a push into a list, accepted.

## Where the code is

| What | Where |
|---|---|
| The shared place of a body's `Rc<T>`s | `shared_root` and the `Guarded` arm of `expr`, `crates/dz_flow/src/ties/body.rs` |
| A call that may write an `Rc`'s value | `rc_values_written`, called from `call`, `crates/dz_flow/src/ties/body.rs` |
| How a call's kills reach the caller's views, `Rc`s included | the call's clause loop around `through_handle`, `crates/dz_flow/src/ties/body.rs` |
| What a parallel call reaches through `Rc`s | `handles`, used by `record_parallel` |
| The tests | `tests/flow/rc_shared_value.dz` |

