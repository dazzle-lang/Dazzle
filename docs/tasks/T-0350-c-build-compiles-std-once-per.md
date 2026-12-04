---
id: T-0350
title: The C build compiles std once per user
milestone: none
status: done
kind: feature
area: codegen
---

**What it is.** The third of T-0348's steps toward the C++ build's reuse. The C++ build
compiles `std` once per user and shares its objects between projects (`shared.rs`, T-0182);
the C build compiles `std.c` and `std.inst.c` in every project, and again from clean.

Since T-0348, `std.c` is every non-generic `std` function, whatever the program calls, so
its text depends only on `std` and the build's options, and its object can be shared, keyed
by its text and the compiler's command. `std.inst.c` holds the instances `std`'s own code
needs; whether it depends on nothing in the program as well is to be checked first (an
instance `std` needs at a program's type would go to the program's module, by
`module_order`). TCC (T-0347) is the debug compiler this matters most for: building from
clean should cost a small program next to nothing.

**Done when** a second project's build from clean compiles none of `std`, and a build with
another compiler or options compiles its own.

**Done (2026-12-04).** `std.inst.c` turned out as independent of the program as `std.c`: four
programs of `tests/run` wrote both byte for byte the same, and `dz_rt.c` in one of two forms
(`DZ_PARALLEL` 0 or 1, whether the program starts threads). So all three are shared
(`cbuild::SHARED_SOURCES`). Each object is in a folder of the per-user cache of its own,
`c/std-<key>/` (`shared::c_object_dir`), `key` a hash of its name and text, `dz_rt.h`, the
compiler, its file's size and time, and the flags. Only for a program that imports no header
of its own (no include folders or defines from a recipe): every file, `std`'s too, includes
the headers a program imports, whose contents the key cannot hold, so an edited header and a
clean build must compile `std` again; such a program's `std.c` names those headers anyway, so
it was never another's. The folder also holds the sources it was compiled from, which its
debug information names. An object there is linked as it is; one not there
is compiled into a file beside its name and renamed onto it, so builds at once can share a
folder. Up to 48 folders are kept, and any used in the last hour.

From clean, `allocators` spent 214 ms in the C compiler through clang, and 80 ms once the
cache had `std`; through TCC, 66 ms then 27 ms. `the_c_build_compiles_std_once_per_user`
(`crates/dz/tests/run.rs`) builds one program, then another from clean, which compiles none of
them, then an optimised build, which compiles its own.

## Where the code is

| What | Where |
|---|---|
| The shared objects' folders, pruning | `crates/dz/src/shared.rs` (`c_object_dir`, `prune`) |
| Which files are shared, their key, the compile | `crates/dz/src/cbuild.rs` (`SHARED_SOURCES`, `Done`, `build`) |
| The C++ build's shared folder, for comparison | `crates/dz/src/shared.rs` (`Shared`) |
| Which file an instance goes in | `crates/dz_c/src/lib.rs` (`module_order`, `emit`) |
| The test | `crates/dz/tests/run.rs` (`the_c_build_compiles_std_once_per_user`) |
