---
id: T-1062
title: Cranelift backend: an edit compiles only what it changed
milestone: none
status: done
kind: feature
area: codegen
---

A stage of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md), whose plan says how the
stages follow each other.

A build after an edit does what the edit reaches and no more:

- **Nothing changed**: it says so and stops, as a build through C does. It has that build's stamp.
- **What is lowered to C's text**: the modules the edit reaches, with the last build's text for the others.
  The records are that build's too (T-0349); both commands are now one function, `cbuild::cmd_with`, and one
  loop, `cbuild::Lowerer`.
- **What is compiled**: the functions whose text changed, or in whose text a name's type, prototype or
  declaration did. The others' machine code is in `build/clif/obj/dz/code`.

The object is then written and linked whole. It is the same as a build from nothing makes, byte for byte.

## How a function's code is kept

Most of the work was never Cranelift's: of the 254 ms its step took in the project below, 235 went to
reading and lowering 10,106 functions on one thread, which the threads that compile kept up with. So what is
kept must spare the reading too, and whether it holds must be known without it.

- **Its key** is a hash of its text and of what each name in it is, found from the words `dz_c` keeps with
  each function (T-0403). A type is all of its fields' types. Finding every key takes 9 ms.
- **What its code asked for** is kept with it, in order: functions, globals, literals, and the place of a thread's
  static. Asked for again, they get the numbers a build from nothing gives them.
- **Not kept**: a function that names something of a C header's, which is not in the pieces' text; one that the
  program's own text around the pieces defines; and a closure's, which is written in the text of the function it is in.

## What it measures

A debug build of `tools/bench_scale.py`'s project of 50 modules, in ms, on Windows, the backends in turn:

| | TCC | Cranelift | Cranelift, all made again |
|---|---|---|---|
| From nothing | 1810 | 1225 | 1225 |
| After an edit in a module | 479 | 495 | 1096 |

An edit takes as long through both: the C build puts only the edit's texts into its files (T-0424), and most
of what is left is the front end, which they share (about 210). What is left of Cranelift's own is 80 for
its step, half of it the names and tables of functions used again, and 47 to read the last build's pieces.

## Mistakes the random edits found

`tools/fuzz_incremental.py --backend cranelift` compares the object of a build in place with that of one from
nothing. Two kept functions were wrong in its first 770 edits, one rule each: what is not known must have no
key.

- A function the runtime's header declares and the program defines (`dz_reflect_entry`) was taken for the
  runtime's, the same in every program. One more type to reflect on left its old bound in place.
- A closure's function, no piece of its own, was too. A line added above one left its old lines.

Both are edits in `crates/dz/tests/incremental.rs` now, which fail without the rule. Since then, 1,629 random
edits in 130 projects, debug and release, made no other.

## Where the code is

| What | Where |
|---|---|
| Keys, what is kept, its file | `crates/dz_clif/src/kept.rs` |
| A kept function put in the object, and what one being lowered asks for | `Emit::last`, `Emit::ask` in `crates/dz_clif/src/emit.rs` |
| The stamp, the records, which modules are lowered | `cmd_with` and `Lowerer` in `crates/dz/src/cbuild.rs` |
| The pieces of the whole program | `Lowered::gathered` in `crates/dz_c/src/lib.rs` |
| The file read and written, `DZ_INCREMENTAL=verify` | `build` in `crates/dz/src/clif.rs` |
| The tests | `an_incremental_cranelift_build_equals_a_clean_one` in `crates/dz/tests/incremental.rs` |
