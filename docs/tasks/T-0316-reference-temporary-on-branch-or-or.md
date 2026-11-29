---
id: T-0316
title: A reference to a temporary on a branch of an `or` or an `if` reached C++ as the address of an rvalue
milestone: none
status: done
done: 2026-11-29
kind: bug
area: codegen
---

Found by [T-0138](T-0138-game-ten-thousand-lines-test-ties.md)'s roguelike, 2026-11-29: a
program counting log lines wrote `(counts.get(&k) or &0) + 1`.

**Where the code is**

| Piece | Where |
|---|---|
| A `&` held as a pointer on one branch of a reference-valued construct | `ptr_expr` in `dz_cpp/src/lib.rs` |
| Where a reference-valued `or` and `if` begin, `ref_starts` | `expr_node`'s `Or` arm and its `Block`/`If`/`IfLet`/`Switch` arm, same file |
| A `&` of a temporary anywhere else, which already had a local | `expr_node`'s `Ref` arm |
| The test | `tests/run/branch_temporaries`, also in `WARNING_CLEAN` (`crates/dz/tests/run.rs`) |

**What it was.** The checker accepts `m.get(&k) or &0`, `or &String("none")` and `if c {
&xs[0] } else { &7 }`. Each is a reference to a value that is not a place, yielded by one
branch of a construct that yields a reference. Codegen holds such a result as a pointer and
wrote the branch as `_dz_ok1 = &(0);`, which C++ refuses ("cannot take the address of an
rvalue"), and for a `String` "taking the address of a temporary" (DZ0803 either way). A `&`
of a temporary anywhere else, `m.get(&String("k"))`, was already given a local of its own;
on a branch that local would have ended with the branch.

**Fixed.** The construct records where it begins in the output. A `&` of a temporary on
one of its branches declares an empty `::dz::rt::Opt<T>` there, before the whole `or` or
`if`, fills it on its own branch only, and points at it. The value lives to the end of the
enclosing block, as the local of any other `&` of a temporary does, is built only when its
branch runs, and is dropped once. `capture`, which writes into a buffer of its own, sets the
recorded places aside. Clean on clang++ and g++ under `-Wall -Wextra`, and under ASan and
UBSan with regions on and off.

An empty `Opt` of an owning type builds a default payload, as every optional of one does,
so a fallback that never runs still costs one default value and its drop: invisible unless
the type's `drop` prints, which `tests/run/branch_temporaries` allows for.
