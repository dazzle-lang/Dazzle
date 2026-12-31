---
id: T-1612
title: TCC on Linux hands some structs to functions by rules of its own
milestone: none
status: done
kind: bug
area: codegen
filed: 2026-12-31
---

On x86-64 Linux, three structs go between functions otherwise than the system's rules say, in code that TCC compiles:

- one of up to 16 bytes with an integer in one half and a float in the other, `struct { bool has; double value; }`, in two integer registers, where the
  rules say one of each kind;
- one with an array of floats, `struct { float at[4]; }`, in integer registers, where the rules say floats' (found by reading TCC's source, not by a
  program);
- a packed one of up to 16 bytes with a field off its alignment, in registers, where the rules say memory.

Between functions that TCC compiled, as nearly all are in a debug build through C, it makes no difference. It does where the program calls a library that
is there already, built by another compiler: `[cpp.libs.x] libs = [...]` with such a struct by value. The values are wrong and nothing says so. 0.6.0 has
it, in every debug build on Linux with the bundled TCC. Since T-1064 a debug build is Cranelift's and linked by the system's compiler, so it is left to
`--backend c` and to a system with no other compiler.

Found by CI's job `cranelift` on Linux, where Cranelift's code follows the system's rules and TCC built the runtime: `tests/run/float_words` and
`tests/run/c_members`. Tried again by hand: `dz_native_text_parse_quick` compiled by TCC returns in `rax` and `rdx`.

**Done by not using TCC there** (2026-12-31): where a header has a function with such a struct by value, in it or in a function it is handed, and the
library has no sources, the system's compiler builds the program, and a note says why. A TCC that was named builds it all the same, with a warning.
A library built from its sources is TCC's too and agrees with it.

Changing TCC itself was the other way. It decides once for a whole struct in its `classify_x86_64_arg`, and what reads that, a call, a
function's start, a result and `va_arg`, holds one kind of register for each value, so each would change. Few libraries have such a function, and a
debug build is Cranelift's now.

| What | Where |
|---|---|
| Which structs, by the header's layouts | `crates/dz_cppimport/src/passing.rs` |
| The compiler chosen, and the note | `crates/dz/src/cbuild.rs`, `c_compiler` and `misread_by_tcc` |
| Tests | `a_struct_tcc_passes_by_rules_of_its_own_is_known` in `crates/dz_cppimport/tests/import.rs`; on Linux, `the_bundled_tcc_leaves_what_it_would_pass_wrongly_to_the_system` in `crates/dz/tests/run/compilers.rs` |
