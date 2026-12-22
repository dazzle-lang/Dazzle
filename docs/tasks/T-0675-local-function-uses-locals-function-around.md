---
id: T-0675
title: A local function uses the locals of the function around it (D-0172 rule 4)
milestone: M2
status: open
kind: feature
area: checker
---

Split from T-0667 on 2026-12-15: T-0667 built D-0172's local declarations by lifting each to
its module before resolution, which needs nothing new from any later phase. A local function
that uses a local, a parameter or `self` of the function around it cannot be lifted that
way, since what it captures has a type only the checker knows. Until this is built, such a
use is DZ0326, "not built yet", at the use (`crates/dz_macro/src/locals.rs`,
`value_path`), and the spec (§7.9) says so.

**What D-0172 rule 4 says** (decided 2026-12-15, the user's call): what a local function
captures is worked out from use, `&` for a read and `&mut` for a write, nothing copied, as for
a closure (§7.8). It borrows them at each call, not where it is written: a call is checked as
if its captures were passed as arguments, so after `seen.push(x)` a call to a local function
that reads `seen` is fine. A call to another local function captures what that one does too.
In `parallel` a call's captures are checked as its arguments (§22.7). It kills nothing it
captures (DZ0438). Used as a value, passed as a `view fn`, it is a view of what it captures,
with §7.8's rules. It is called only where every local it captures is declared. One that
captures nothing is a plain function, which it already is.

**A way to build it.** Keep the lifting. In `locals.rs`, a local function that captures is
lifted too, but marked (an attribute the program cannot write, say `#[captures(base, seen)]`
naming what it uses, in the order first used) instead of refused, and each call to it marked
the same way. The checker gives the lifted function one parameter per capture, its type the
captured local's type at the call, `&T` or `&mut T` by whether the body writes it (a write is
an assignment to it or through it, a `&mut self` method on it, or passing it where `&mut` is
wanted: what closures already decide, `crates/dz_check/src/check/closures.rs`, closure captures), and
rewrites each call to pass `&x` or `&mut x`. From there `dz_flow`, `parallel` and `dz_c` see
an ordinary call: rule 4's "as if passed as arguments" is then true by construction. A
capture's type must be the same at every call, which it is, since every call is in the
function that declares it. The `view fn` use (a local function passed as a value) is a
closure over those captures: build it as `|args| f(args, &x, …)` would be.

**Tests.** `tests/run/local_declarations` gains a capturing function called after a `push`,
one writing `total += x`, two calling each other, and one passed to `sort_by`;
`tests/errors/local_function_captures.dz` (DZ0326 now) becomes a kill of a capture
(DZ0438), and one for two `parallel` calls writing one capture. DZ0326 stays for what is
still not built.

**Where the code is**

| Piece | Where |
|---|---|
| The lifting, and today's refusal | `crates/dz_macro/src/locals.rs` (`value_path`, `not_built`) |
| Closure captures, worked out from use | `crates/dz_check/src/check/closures.rs` (closures) |
| What a call passes, checked | `crates/dz_flow/src/` |
| `parallel`'s argument check | `crates/dz_check/src/check/parallel.rs` |
| The rule | `docs/decisions/D-0172-declarations-inside-function-body.md`, spec §7.9 |
