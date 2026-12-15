---
id: T-0672
title: The macOS release carries LLVM's libclang, for a web build's C++ headers
milestone: M18
status: done
kind: feature
area: packaging
---

**Found 2026-12-15** by T-0661. The Linux and Windows archives carry LLVM 23.1.5's libclang
(T-0076), which reads the libc++ Emscripten 7.0.5 ships (LLVM 24). The macOS archive carried
none, so `dz` read every header there with Xcode's, whose Apple clang is older than
`dz_cppimport::WEB_LIBCLANG` (23): a web build of a project whose C++ header includes the
standard library, `tests/run/cppinterop`, failed with DZ0702 on a Mac.

## Done (2026-12-15)

- **The archive.** `tools/release.py` fetches `LLVM-23.1.5-macOS-ARM64.tar.xz` (1.5 GB,
  streamed) and keeps `lib/libclang.dylib` and `lib/clang/23/include/`, as on Linux. The
  dylib is the only real file of that name (no versioned links beside it), 150 MB unstripped,
  ad-hoc signed, for macOS 14 or newer, and needs only `/usr/lib`'s libSystem, libc++ and
  libz (`llvm-objdump --macho --dylibs-used`, read here from the archive). It is not stripped:
  stripping breaks the signature, and re-signing with `codesign -s -` is untested.
- **Which libclang reads what** (`clang.rs`, `Reader`). A Mac's own headers are its SDK's,
  passed as `-isysroot`, and Apple writes them for the clang it ships with them, which is
  also the one that compiles the program. So the host's headers are still read by the
  libclang of the toolchain `xcrun` picks, as before, and the bundled one only after it.
  Another machine's headers, a web build's, are read by the bundled one first. Whether the
  bundled one would be enough for the host too was not checked: there is no Mac here, and
  nothing in CI loads a release's libclang for a Mac's own headers. Keeping Xcode's there
  changes nothing for the host, so nothing on a Mac can get worse.
  Elsewhere both readers look in the same order and share one library. On a Mac with a
  release they are two libraries in one process, each loaded once and made a thread's own
  before it is used (clang-sys keeps the library per thread); each has its own resource
  directory. `libclang_major(cross)` says which one DZ0702's help for the web is about.
- **The release workflow.** On macOS a step installs Emscripten 7.0.5, as CI's web job
  pins it, and `release.py smoke --web tests/run/cppinterop` builds that program for the
  web with the unpacked archive, runs it with Node and compares its output to its
  `expected.txt`. The release notes say every archive carries libclang, and what the Mac's is
  for.

**Verified here, on Linux:** the macOS archive's contents and the dylib's dependencies, as
above; `smoke --web tests/run/cppinterop` passing on an x86_64-linux archive packed from
this build of `dz` with LLVM 24's libclang (Emscripten 7.0.5, Node); two libclangs, LLVM 19's
and 24's, loaded at once by `load_from` and switched between per thread, each reporting its
own version and resource directory (a throwaway test, not kept: it needs both installed); the
order of the search, pinned by
`a_mac_reads_its_own_headers_with_xcode_and_a_web_build_with_the_bundled_libclang`.

**Not verified:** anything on a Mac. The release workflow's macOS job, which now packs the
dylib and runs the web step, runs only on a tag or by hand (`gh workflow run Release`), and
has not run with this change. Its first run says whether the bundled dylib loads beside
Xcode's and reads Emscripten's libc++ there.

**Where the code is**

| What | Where |
|---|---|
| The archive each target's libclang comes from, and what is kept | `tools/release.py` (`TARGETS`, `keep`, `lib_path`) |
| The web step of the smoke test | `tools/release.py` (`web_smoke`), `.github/workflows/release.yml` ("Web build (macos)") |
| Which libclang reads the host's headers and which another machine's | `crates/dz_cppimport/src/clang.rs` (`Reader`, `ensure_loaded`, `load_from`) |
| Its resource directory, per library | `crates/dz_cppimport/src/clang.rs` (`resource_dir`) |
| The version DZ0702's help for the web names | `crates/dz_cppimport/src/clang.rs` (`libclang_major`), `crates/dz_project/src/lib.rs` (`header_failed_help`) |
