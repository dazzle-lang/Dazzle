---
id: T-0661
title: A C++ header that includes the standard library cannot be read for the web
milestone: M18
status: done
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

## Decided by the user (2026-12-15)

**A newer libclang**: `dz` loads one as new as Emscripten's clang when it is installed or
named by `LIBCLANG_PATH`, and DZ0702's help says which version a web build needs when the
one loaded is older than the libc++ it reads. CI's web job installs a matching one.

## Done (2026-12-15)

**The libclang a release bundles is enough.** LLVM 23.1.5, which `tools/release.py` puts in
every Linux and Windows archive, reads Emscripten 7.0.5's libc++ (LLVM 24): `cppinterop` and
`cpphazards` build for the web and print what they print on the desktop, but for
`cpphazards`' `size_t` maximum, 32 bits there (`expected.web.txt`). LLVM 24 reads it too; 19
refuses it. So a user of a release installs nothing more, and only a `dz` built by `cargo`
needs an LLVM of 23 or newer, found by clang-sys (the newest installed) or named by
`LIBCLANG_PATH`. C headers, raylib's and the rest, are read by any libclang.

- **DZ0702's help**, for a web build whose libclang is older than
  `dz_cppimport::WEB_LIBCLANG` (23): says the version needed and the one loaded, and how to
  get one, in place of the help about `include_dirs`.
- **CI's web job** fetches the release's libclang with `tools/release.py llvm`, cached on
  that file, rather than the runner's LLVM.
- **Both programs** are off `HOST_ONLY`: 189 of 193 programs run on the web.

**Not done.** The macOS archive carries no libclang and uses Xcode's, whose Apple clang is
older than 23, so a Mac cannot read these headers for the web from a release. Bundling LLVM's
libclang there too is its own change to the release. When the pinned Emscripten moves to a
libc++ that 23 cannot read, `WEB_LIBCLANG` and `LLVM_VERSION` move with it.

**Where the code is**

| What | Where |
|---|---|
| The version needed, and the loaded one's | `crates/dz_cppimport/src/lib.rs` (`WEB_LIBCLANG`), `clang.rs` (`libclang_major`) |
| DZ0702's help for the web | `crates/dz_project/src/lib.rs` (`header_failed_help`) |
| CI's libclang | `.github/workflows/ci.yml` (the `web` job) |
| The target's arguments to libclang | `crates/dz_project/src/lib.rs` (`Target::clang_args`, `target_args`) |
| libclang loaded, and the parse | `crates/dz_cppimport/src/clang.rs` (`ensure_loaded`, `arguments`) |
| DZ0702 | `crates/dz_project/src/lib.rs` (`import_headers`) |
