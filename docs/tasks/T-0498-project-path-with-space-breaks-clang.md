---
id: T-0498
title: A project path with a space breaks clang's ThinLTO link, and turns LTO off for every project
milestone: M22
status: open
kind: bug
area: build
---

Found measuring T-0489 (2026-12-09), with copies of the benchmarks in folders named
`parse_then_build-32 B`. `dz build --release` with clang on Linux failed its link:

    /usr/bin/ld: cannot find  32 B/build/c/obj/thinlto: No such file or directory

`thin_lto_link` passes the ThinLTO cache as `-Wl,-plugin-opt,cache-dir=<path>`, and through
GNU `ld`'s LLVM plugin a path with a space does not arrive as one argument. The link was
tried again without LTO and worked, so `dz` wrote its `no-lto-…` marker. That marker is keyed
by the compiler and its flags, not by the project. **Every later release build with that
clang, of any project, was built without link-time optimisation**, saying so in a `note:`
that is easy to miss in a benchmark's output. A path with a space is ordinary on Windows
(`C:\Users\First Last\`), though there `lld-link` takes the cache as `/lldltocache:`, which
may or may not split the same way. Not checked on macOS (`-cache_path_lto`).

To do:

- Pass the cache so a space survives, or leave the cache out where the path has one (the
  link keeps LTO and loses only its incremental cache), on each of the three spellings.
  Check each on its system with a project in a folder with a space.
- A failure whose cause is the project (its path), not the toolchain, must not write the
  marker. Or key the marker by what can make LTO fail, so one project cannot turn it off for
  others.
- A test: a release build of a project in a folder with a space links with LTO, and leaves
  no marker.

## Where the code is

| What | Where |
|---|---|
| The cache flag, per linker | `crates/dz/src/build.rs` (`thin_lto_link`); Windows' `/lldltocache:` in `crates/dz/src/cbuild.rs` |
| The no-LTO marker, its key and the retry | `crates/dz/src/cbuild.rs` (`no_lto`, around the link's `output()`) |
