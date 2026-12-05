---
id: T-0020
title: Libclang parses with its own default target
milestone: M7b
status: open
kind: deferral
area: interop
where: `dz_cppimport`, the libclang invocation
---

**Brought up to date 2026-12-05** for the C output (D-0145, D-0146). The compiler that builds
the generated code is now the **C compiler** (`--cc`, `DZ_CC`, `[build] cc`), and a C++
header's wrappers are built by that compiler's C++ driver (`clang++` for `clang`) or by
`--cxx`/`DZ_CXX`. The problem is unchanged: neither is the libclang that read the header.
What follows holds for each of them.

**What goes wrong.** `import cpp` reads a header with libclang, and the **compiler that
builds the program is a separate choice**. Nothing makes the two agree on a target triple.
libclang parses with its own default, on this machine the MSVC target. So a header that
includes the C library's own headers finds **MSVC's** `stdio.h`, `stdint.h` and friends,
while **gcc** (mingw) then compiles the generated C against **mingw's**.

**A partial guard since D-0146.** A C++ class's mirror, its size, alignment and field
offsets as libclang read them, is checked against C++'s own layout when its wrappers
compile. A layout that differs between the two targets then fails the build instead of
running wrong. A C header's structs, a macro-conditional declaration and `wchar_t`'s width
have no such check.

**Why that is a real problem and not a tidiness one.** The two C libraries do not agree on
everything that matters to an importer: the width and signedness of `wchar_t`, which types
`size_t` and `time_t` alias, struct layout and padding in a few places, and which macros are
defined — and a macro-conditional declaration is the worst case, because libclang may import
a *different declaration* than the one the compiler builds. The result is a mismatch that shows up
as either a C error in generated code (a compiler bug by invariant 7) or, worse, a silently
different struct layout.

It has not bitten yet because the headers imported so far — raylib's — are self-contained
enough not to depend on the difference.

**What it would take.** Pass the target explicitly, which means knowing it:

1. **Ask the C compiler.** `gcc -dumpmachine` prints its triple, `clang --print-target-triple`
   the same, and MSVC needs its own handling. Cache it per compiler path, as the import cache
   caches headers ([T-0014](T-0014-import-cache-in-process-only.md)).
2. Pass `-target <triple>` to libclang, plus — on mingw especially — the compiler's own
   **system include paths**, which `gcc -E -v -x c /dev/null` reports (`-x c++` for the wrappers) and which are the
   thing actually being got wrong here. Without the include paths the triple alone may not be
   enough.
3. Fail loudly where the triple cannot be determined, rather than falling back to the default
   silently. A diagnostic saying "could not determine the target of `<compiler>`; headers
   will be read for `<default>`" is better than a mismatch nobody can see.
4. A test is awkward — it needs two toolchains — but a cheap one is possible: assert that the
   triple passed to libclang matches `DZ_CC`'s `-dumpmachine` output, which catches the
   plumbing breaking even on a single-toolchain machine. Remember invariant: a test must not
   depend on the host, so it clears and sets `DZ_CC` itself.
