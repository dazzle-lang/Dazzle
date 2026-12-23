---
id: T-0945
title: A `defer` may move or assign the local a bare `return` hands back
milestone: M22
status: done
kind: bug
area: ownership
filed: 2026-12-23
---

From the audit of 2026-12-23, A4: **critical**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

## Where the code is

| What | Where |
|---|---|
| a `defer` that ends what was returned | `crates/dz_flow/src/ties/body.rs`, the `Return` arm, `returning` and `kill_spelt` |
| the error | `crates/dz_flow/src/ties/report.rs`, `given_away` |
| the value as the `return` found it | `crates/dz_c/src/lower.rs`, `returned_local` and `held_past_drops` |
| whether a place owns memory | `crates/dz_flow/src/ties/body.rs`, `owns_memory` |

**Done** (2026-12-23). A local a function returns moves to its caller (spec §6.4), so a `defer`
that moves it, replaces it, or grows or frees what it owns is `DZ0401`, through a reference to it
too. Reading it stays allowed, and so does writing a plain field, which the caller does not see:
what is returned is copied out before the `defer`s run. Before, whether the caller saw it depended
on the value's size.

Two choices the spec does not make, each taken the way that refuses less than a rule would need
and can be lifted later without breaking a program:

- **Reading it in a `defer`** could be refused as any other use after a move is. It was accepted,
  is sound, and is what `defer println!("{}", a)` is written for.
- **Replacing it whole**, `defer a = make()`, could be accepted, the new value dropped at once, as
  it is after `return if k { a } else { b }`. It is refused, since nothing reads the new value.

Found with it: `grow(&mut s, &s)` of a `String` was accepted, and read freed memory inside `grow`.
Whether two arguments may reach what a call kills asked whether that owns memory, and a `String`'s
`@text` is kept as two plain words. What a tie names owns memory whatever type it is kept as.
