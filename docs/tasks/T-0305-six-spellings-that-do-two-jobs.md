---
id: T-0305
title: Six spellings that do two jobs, to settle before 0.3
milestone: none
status: done
kind: design
area: language
---

**Done 2026-11-30, every row decided by the user.**

| # | Decision | What was done |
|---|---|---|
| 1 | **Change**: the safe "an element or nothing" is spelt `(&T)?`, and `^T` is left to C and `unsafe` | Its own task, [T-0323](T-0323-safe-element-or-nothing-t-t.md) |
| 2 | Keep D-0045: a bare name carries the struct of that name; an empty variant is `Empty {}` | A comment in the primer's union example |
| 3 | Keep `in`: after a result it says where the result is, a tie or, with `@home`, the memory it was in | A paragraph in the primer's References |
| 4 | Keep: fields bare, methods on `self` | `DZ0301` on a bare call of a method of `self`'s type says `self.bump()`, with a fix; a primer line |
| 5 | Keep: a function `return`s; a block used as a value gives its last expression | The primer's comment fixed, and a paragraph |
| 6 | Keep: `!` marks a macro | The primer lists the macros; `DZ0601` on `assert!`, `error!` or another built-in function says it takes no `!`, with a fix |

And [T-0070](T-0070-one-word-one-job.md)'s `ignore` (D-0019): kept in both positions, the
user's call. Also from that day, not a row here: text became `Ord` (r178).

From a review of the project on 2026-11-29, in which a first program was written with only
the primer and `dz api` to hand. Each row below was met in that program or in reading
`examples/` and `std`. The same question as [T-0070](T-0070-one-word-one-job.md) asks of
`ignore` (D-0019), asked of six more places.

**What it is.** The language reads as one voice: a clause after the thing it qualifies
(`or`, `kills`, `sends`, `lends`, `in`), words where C++ has signs. In six places one
spelling does two jobs, or one job has two spellings. None is a bug, and three are decided
rules, so nothing here is to be changed without the user's call; they are collected so the
call is made once, against all six, while no program outside this repository would break.

| # | Where | What a reader meets |
|---|---|---|
| 1 | `^T` | It is C's pointer, read only in `unsafe`, and it is also the safe "an element, or nothing" that `list.get(i)` and `map.get(k)` return, tied by `in` (D-0093, r90). The type does not show which. Absence is then `null` for a view and `none` for a value, and `map.get(k) or 0` is refused for an `i32` map, since the success type is `&i32`. |
| 2 | A union's variant | `Report` with no braces carries `struct Report` (D-0045) and is `DZ0551` when there is none; a variant with no payload is `Report {}`, though it is matched as `case Report` and an `enum`'s variant is bare. The first error of the review's program. |
| 3 | `in` | `for x in xs`; where a view points, `-> &T in self@items`; and where an owned result's memory is, `-> T? in self@home` (D-0097). The last two sit in the same place in a signature and mean different things: one a tie that can be killed, one a home that is placed by. |
| 4 | `self` | A field is in scope bare in a method (§7.3), a method is not: `m_len += 1` beside `self.grow_to(n)`. A bare `bump()` is `DZ0301`, "cannot find value", with no word about `self`. |
| 5 | A block's value | A function ends in `return`, and the primer says there are no tail expressions. An `if` used as a value and an `or { e -> … }` block give their last expression: `let v = if a { 1 } else { 2 }`, `f() or { e -> log(e); -1 }`. |
| 6 | `!` | `println!`, `format!` and `panic!` beside `assert(…)`, `error(…)` and `sizeof(T)`; and `!->` marks a signature that can fail. A reader cannot tell from a name which built-in takes the `!`. |

**Why it matters.** Each one cost a compile error or a wrong first reading to someone who
had read the primer, and an agent meets them the same way: T-0070's reason, "a keyword with
two meanings is a coin flip for a model", holds for each. They are cheap to change now and
dear after 0.3 has users. Changing none of them is a fair outcome too, and then each needs
its sentence in the primer and its hint in a diagnostic, which is compiler work only.

**Why it is this way.** Each has a reason, and three are decisions:

1. `&T?` is a reference to an optional (§5.6), so "maybe a reference" needed another
   spelling, and a pointer already had `null` and `or` (D-0093).
2. A bare name that silently became an empty variant when its struct was renamed would
   change what a union holds without a word (D-0045).
3. `in` was already the word for "points into", and a home is where a value is in.
4. Unqualified fields are C++'s habit; unqualified methods would make a free function and a
   method of one name ambiguous.
5. `if` and `or` are expressions, and an expression needs a value; a function's `return` is
   kept explicit so a result is never an accident of the last line.
6. `!` means "a macro wrote this code" (§12.5); `assert` and `error` are the compiler's own.

**What it would take.** A decision by the user on each row: every change is a language
change, a §21 row and a `D-NNNN`, and rows 1 and 2 revise D-0093 and D-0045. The options, and
what this review would choose, which is a suggestion and no more:

| # | Keep, and say it | Change | The review's lean |
|---|---|---|---|
| 1 | The primer says `^T` from a safe call is "a reference or nothing"; `DZ0523` on `get(k) or 0` offers `(…) or &0` or a `get_or(k, 0)` in `std` | A spelling of its own for a tied optional view, leaving `^T` to C and `unsafe` | Change: it is the one row where the type hides whether code is safe |
| 2 | `DZ0551`'s help already says it | `Report` bare is an empty variant, as in an `enum`; a struct is carried by a marked form | Keep, since D-0045's reason is sound, but let `Report {}` be matched and built only one way |
| 3 | Nothing to add | Another word for a home, so `in` after a result always means a tie | Change, when homes are next touched |
| 4 | `DZ0301` on a bare name that is a method of `self`'s type says "write `self.bump()`" | Methods bare too, or fields qualified too | Keep, with the hint, which belongs to [T-0059](T-0059-diagnostics-for-habits-from-rust-c.md) |
| 5 | The primer's comment becomes "a function's result is `return`ed; a block used as a value gives its last expression" | A function body gives its last expression too, or an `if` value needs a keyword | Keep, and fix the primer's sentence |
| 6 | `dz explain` and the primer list which built-ins are macros | `assert!`, or `println` | Keep: the rule is real, it is only unstated |

Rows whose answer is "keep" close with a primer line and a diagnostic hint; a row that
changes gets a task of its own, split from this one before it is closed.
