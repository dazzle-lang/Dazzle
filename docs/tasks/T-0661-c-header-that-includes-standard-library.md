---
id: T-0661
title: A C++ header that includes the standard library cannot be read for the web
milestone: M18
status: open
kind: feature
area: interop
---

**Found 2026-12-15** with T-0020. A header is now read for the web with Emscripten's triple
and sysroot, so a C header, raylib's, is read as `emcc` compiles it. A C++ header that
includes the C++ standard library is not read at all: Emscripten 7.0.5 carries libc++ from
LLVM 24, whose namespace macros use `#pragma clang attribute push(__attribute__((
__visibility__…)))`, which the libclang `dz` loads here, LLVM 19, refuses ("attribute
'__visibility__' is not supported by '#pragma clang attribute'"). libc++ supports only the
latest clangs, and the SDK carries no libclang of its own. `tests/run/cppinterop` and
`cpphazards` say DZ0702 for the web; `cppthrow`, whose header includes none, runs.

Before T-0020 these were read for the host and built for 32 bits, so a field read past its
place (`square 9 18 1077936128 9`): now the build refuses instead.

**What it would take**, one of:

- A libclang as new as Emscripten's clang: found beside an LLVM the user installs, or named by
  `LIBCLANG_PATH`, with DZ0702's help saying so when the one loaded is older than the libc++
  it reads (its `_LIBCPP_VERSION` against libclang's major).
- Reading the C++ headers for the web with the host's own C++ library and the wasm32 triple:
  right for the layouts of a program's own types, wrong for any standard type a header shows
  by value.
- The user's call on which, or on pinning an Emscripten whose libc++ the shipped libclang reads.

**Where the code is**

| What | Where |
|---|---|
| The target's arguments to libclang | `crates/dz_project/src/lib.rs` (`Target::clang_args`, `target_args`) |
| libclang loaded, and the parse | `crates/dz_cppimport/src/clang.rs` (`ensure_loaded`, `arguments`) |
| DZ0702 | `crates/dz_project/src/lib.rs` (`import_headers`) |
