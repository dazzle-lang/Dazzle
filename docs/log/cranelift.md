# The Cranelift backend — T-0343

Part of the build log in `docs/log/` — what was built and decided, kept as the record. Open work is in
`docs/tasks/`; nothing here needs reading to decide what to do next.

## A whole program on Windows x64 (T-1060; 2026-12-24)

`dz run --backend cranelift`, in a `dz` built with the feature, compiles a program that calls no C
library and links it with the TCC it ships with. It was meant to be a thin slice, integers first and
structs after. Reading what `dz_c` writes made the slice the whole of the language at once: a drop, a
region or a trait object is nothing new to a backend that reads calls, structs and pointers.

**It reads C** (D-0220, open), which is not what was hoped of the lowering. `dz_c`'s tree is of C text
at its leaves and its helpers are text altogether; only the piece, one function or type by its
name, is data. So names are looked up as they are met, from `main` on: a type is declared when it is first
named and read when something looks inside it, and what nothing reaches is never read. The reader takes
the C `dz_c` writes and no more, and the preprocessor just what `dz_rt.h` needs, so that the header's
inline functions are compiled with the program from the one copy there is.

**ELF on Windows.** TCC's objects are ELF on every system and its linker reads nothing else, so
Cranelift is told Windows' calling convention and ELF's file format. Thread-local variables have no
relocation the two agree on: the runtime's shim (`rt.c`) hands a function its thread's block of
statics, and the place of its trace frames.

**A stack overflow crashed without a word** at first. Windows calls the runtime's filter only after it
walks the stack to its end, which it does by each function's entry in `.pdata`; a function without one
is taken for a leaf and the walk ends in nothing. All functions begin with the same two instructions, so
one description serves them all.

**Mistakes the corpus found**: parameters kept in the frame shared their room with temporaries from the second
statement on, as the parameters belonged to no block; and `round` is not in the `msvcrt.dll` TCC links,
where its header has it inline, so `<math.h>` goes through the shim.

## The verifier runs in every test (T-1240; 2026-12-25)

A debug `dz` refused twelve programs a release one built. Cranelift's verifier was on under `debug_assertions` alone, and it was
right: the block after an `if` that returns from both branches, at the end of a function, was jumped to by dead code and never had
an instruction. Cranelift drops dead blocks after verifying, so no machine code was wrong. The test now asks for the verifier.
