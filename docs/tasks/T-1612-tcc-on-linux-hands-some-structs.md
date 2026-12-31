---
id: T-1612
title: TCC on Linux hands some structs to functions by rules of its own
milestone: none
status: open
kind: bug
area: codegen
filed: 2026-12-31
---

On x86-64 Linux, two structs go between functions otherwise than the system's rules say, in code that TCC compiles:

- one of up to 16 bytes with an integer in one half and a float in the other, `struct { bool has; double value; }`, in two integer registers, where the
  rules say one of each kind;
- a packed one of up to 16 bytes with a field off its alignment, in registers, where the rules say memory.

Between functions that TCC compiled, as nearly all are in a debug build through C, it makes no difference. It does where the program calls a library that
is there already, built by another compiler: `[cpp.libs.x] libs = [...]` with such a struct by value. The values are wrong and nothing says so. 0.6.0 has
it, in every debug build on Linux with the bundled TCC. Since T-1064 a debug build is Cranelift's and linked by the system's compiler, so it is left to
`--backend c` and to a system with no other compiler.

Found by CI's job `cranelift` on Linux, where Cranelift's code follows the system's rules and TCC built the runtime: `tests/run/float_words` and
`tests/run/c_members`. Tried again by hand: `dz_native_text_parse_quick` compiled by TCC returns in `rax` and `rdx`.

What could be done: change it in TCC, which `tools/release.py` already changes in two places; or say no to TCC (`beyond_tcc` in
`crates/dz/src/cbuild.rs`) where a header has a function with such a struct by value and the library has no sources.
