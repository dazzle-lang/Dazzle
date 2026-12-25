---
id: T-1219
title: A view of a local that holds views was checked against what it held when the view was taken
milestone: M12
status: done
kind: bug
area: ties
filed: 2026-12-25
---

**A hole**: safe code read freed memory. Seen in the variants of T-1280.

```dz
view struct Look { pub text: &str }

let mut look = Look{ text: "a" }
let at = &look
{
    let b = String("a text that is on the heap")
    look = Look{ text: b.as_str() }
}
show(at)                        // read `b`, freed
```

`&look` was in `look`, and in what `look` viewed as the `&` was taken. What `look` was given after that was in the
state of `look` alone, which a use of `at` did not ask. It was so for every view that leads to a local that holds
views, and each of these built and read memory that was gone (AddressSanitizer says so of those tried under it):

| The view | The local |
|---|---|
| `&look`, `&mut look`, a method's receiver, a trait object, `view T` | a view struct |
| a `&List<&str>`, a slice of a `[2]&str` | a list, an array |
| a closure, and a closure that captured that closure | any of them, a `(&T)?`, a text |
| a view struct, a tuple, a `(&Look)?`, a `List<&Look>` holding one of these | any of them |

**And a call could end it unseen.** `by_mut(&mut look, &mut b)`, where `look` views the text of `b` and the call kills
`b@text`, was accepted, though the call's body takes its two parameters as separate: it was seen for `&look` alone, and
for that as `look` was when the `&` was taken. So were `look.method(&mut b)`, a `&mut List<&str>` and a closure. Two calls
in a `parallel` block, one given `at` and one writing `b`, were a race for the same reason.

**And a body could not see what it had put in a parameter.** `look.text = b.as_str()`, `b.push_str(…)`, then
`look.text`, of two parameters, is what the caller is told of by `sends b to look` and `kills b@text`, but the body
itself read the freed text.

**Done** (2026-12-25), by T-1136, which was built beside it: a view read through a reference is what the place holds
then (`led_to`, `held_at`), and a call's arguments are held to it. This task had one of its own, `Value::reached`, and
one mechanism is kept, not two. One of its programs got through T-1136, a `&Shown` of a view struct: what a
trait object refers to may be one (`leads_to_views`). Its 20 programs are refused and its valid ones run. The five where a call ends what
another argument leads to are `DZ0413` at the argument, not `DZ0420`.

**Left**, as it was: writing `look.text = "c"` where `look` holds a dead view is refused, though it puts it right.

## Where the code is

| What | Where |
|---|---|
| What a reference leads to now | `led_to`, `held_at`, `crates/dz_flow/src/ties/body/stored.rs` |
| A call that ends it | `crates/dz_flow/src/ties/body/calls.rs`, `led_into_a_kill` |
| Beside a call in `parallel` | `led_accesses`, `crates/dz_flow/src/ties/body/parallel.rs` |
| Tests | `tests/errors/view_of_a_view_holder.dz`, `tests/run/view_of_a_view_holder` |
