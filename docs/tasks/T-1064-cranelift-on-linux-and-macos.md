---
id: T-1064
title: Cranelift backend on Linux and macOS, x86-64 and aarch64
milestone: none
status: done
kind: feature
area: codegen
---

A stage of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md), whose plan says how the
stages follow each other.

Refused by name until 2026-12-30, but on Windows (`dz_clif::compile`). Done 2026-12-31: `tests/run`, `dz dev` and what a debug build does by default pass in CI on Linux and macOS as on Windows, on x86-64 Linux, ARM Linux and an ARM Mac. An x86-64 Mac is built for and has not been tried. gdb reads such a program on Windows; the tests of that passed over themselves on Linux, whose machines in CI had no gdb, and it is put there now.

## Where the code is

| Where | What |
|---|---|
| `crates/dz_clif/src/abi.rs` | how a struct is handed to a function and back, by each system's rules |
| `func_near`, `is_near` in `crates/dz_clif/src/lower.rs` | which names are reached directly, and which through a table the linker fills |
| `target`, `emit` in `crates/dz_clif/src/emit.rs` | the kind of object: ELF, or Mach-O on macOS |
| `finish` in `crates/dz_clif/src/debug.rs` | a debugger's sections, which Mach-O names otherwise |
| `linker`, `foreign`, `runtime_flags` in `crates/dz/src/clif.rs` | which compiler builds the runtime and links |
| the job `cranelift` in `.github/workflows/ci.yml` | every program, `dz dev` and the default, on each system |

## Who links

On Windows the bundled TCC, always. Elsewhere the system's compiler, which also builds the runtime and the C libraries. An object is of one kind there
whoever made it, so there is no need of the DLLs that Windows has for a library TCC cannot build (`dlls.rs`).

The bundled TCC did it on Linux at first, and CI said why it cannot:

- it hands some structs to functions by rules of its own ([T-1612](T-1612-tcc-on-linux-hands-some-structs.md)), which Cranelift's code reads by the system's;
- in a shared library, which is what `dz dev` swaps, it looks for a thread's own variables where the program's are. On ARM every program under `dz dev`
  ended with a stack overflow, and on x86-64 it was other memory that was written. So `dz dev` through C takes the system's compiler on Linux too, and
  says no to `--cc tcc`.

It saves nothing either: CI ran all of `tests/run` in 77.4 s linked by TCC and in 77.9 s by gcc, and on ARM in 85.2 s and 83.1 s. A Linux with no compiler but
the bundled TCC builds through C with it, as before.

## What Cranelift asked for

- `cranelift-object` 0.125.4 does not write the pair of relocations by which code on ARM reaches data near it: it panics. Data goes through the
  linker's table there, a load more each time. Writing the pair after it (`R_AARCH64_ADR_PREL_PG_HI21`, `ARM64_RELOC_PAGE21`) would save that.
- The same on macOS for x86-64, whose linker refuses the plain ones for data of another object.
- Calls are near everywhere: a linker puts a step between where one does not reach.

## How a struct crosses a call

`Pass::Bytes` becomes a list of registers, each with where in the struct its bytes are, and there is one way
more: the struct itself among the stack's arguments.

- **System V, x86-64.** Of 16 bytes or less, each eight are an integer or, where all in them is `float` or
  `double`, a float. It goes in registers only where all of it fits in those left (six and eight, and the
  pointer to a result takes one), and otherwise whole on the stack, `ArgumentPurpose::StructArgument`, as does
  any larger, or one with a field that is not aligned. Cranelift counts for itself and would split one between
  the two, so the count is kept here.
- **AAPCS64.** One to four fields of one float type are that many registers; any other of 16 bytes or less is
  one or two integers; a larger one is a pointer to a copy, as on Windows. One that does not fit in the registers
  left takes none of them, nor does any after it. The pointer to a result is in `x8`
  (`ArgumentPurpose::StructReturn`) and is not handed back.
- **Apple's** is that, with what `...` takes always on the stack, and the floats of a struct there one after the other.
- **What is on the stack goes last on ARM** (`stack_last`), behind arguments that nothing reads, which use up the registers left. Cranelift
  puts an argument in a register while there is one, and counts those of integers and of floats apart, so the order of the
  others does not change where they are.
- A part of fewer bytes than its register is read from, and written to, a copy with room for all of it.
- Left to C: a struct aligned past 8 where C would align it on the stack, or begin it at an even register. Three programs of
  `tests/run` are, on x86-64: Cranelift aligns no stack past 16 bytes.
