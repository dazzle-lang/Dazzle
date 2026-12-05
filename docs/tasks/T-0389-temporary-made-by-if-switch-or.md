---
id: T-0389
title: A temporary made by if, switch, or or format! is never dropped
milestone: M5
status: done
kind: bug
area: ownership
---

**Done (2026-12-05).** `place` asks the HIR whether its expression is control flow
(`is_control`: a block, `if`, `if let`, `switch`, `or`, `format!`), whose value is a
fresh local, and queues that local's drop on `stmt_drops` as a call's; `&` of one is
`held` to its block's end, as `&call()` is. The probe prints `drop first` and each form's
drop; `tests/run/hazards_drops`'s `temporaries` has the four forms and a thousand long
`format!`s, which `every_program_frees_everything_it_allocates` and ASan with regions off
find leak-free (each leaked before).

**Needs no input:** the fix below is decided by the spec as it stands. Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.** Spec §6.5: a temporary is dropped at the end of its statement. These
are not:

```dz
struct Loud { pub name: String
    pub fn text(&self) -> &str { return name.as_str() } }
impl Drop for Loud { fn drop(&mut self) { println!("drop {}", name) } }
fn loud(n: &str) -> Loud { return Loud{ name: String::from(n) } }
fn main() {
    let mut a = String::from("x")
    a.push_str((if a.byte_len() > 0 { loud("first") } else { loud("second") }).text())   // never "drop first"
    a.push_str(loud("plain").text())                                                       // "drop plain"
    println!("{}", a)
}
```

The same for `switch`, `(opt or fallback)` and `s.push_str(format!(…).as_str())`: with
regions off, LeakSanitizer reports each `format!` temporary, and a loop of three million
reaches 188 MB. `place()` in `lower.rs` decides whether to queue a drop from the C
expression's shape (`is_lvalue`), and these lower to a branch-assigned `t_N`, which looks
like a place.

**The fix.** Decide from the HIR (a value expression, not a place) and queue the
temporary's drop on `stmt_drops`.

## Where the code is

| What | Where |
|---|---|
| Where a temporary's drop is queued | `crates/dz_c/src/lower.rs`, `place` and the `Ref` arm of `expr_value`, by `is_control` |

**Done when** the probe prints `drop first` and each form's drop, `every_program_frees_everything_it_allocates` covers a long `format!` temporary, and regions off is leak-free.
