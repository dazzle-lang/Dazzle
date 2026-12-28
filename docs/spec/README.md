# The Dazzle Language Specification

**Version:** 0.6 (released 2026-12-27), revision 528
**Status:** Dazzle programs compile to C and run, on the desktop and, through Emscripten, in
a browser. They own, move and drop their resources
deterministically, have no undefined behaviour outside `unsafe`, data races included (§1.1,
§22), and get their memory where the compiler places it (§14.6). The language has generics,
traits, unions, macros, closures, reflection and threads, and calls C libraries, and C++ ones
through C wrappers, which `dz` fetches and builds from source. A language server analyses a
program as it is edited. Still to come: a `parallel for` whose passes add to one result and
jobs with dependencies (§22), some editor features (§17.4), and the Cranelift backend
(§16). The language is young and still changes. Open work is the backlog,
`docs/tasks.md`; what was built, and why, is in `docs/log/`.
**Releases:** 0.1 on 2026-11-04 (revision 117), 0.2 on 2026-11-17 (revision 143), 0.3 on
2026-12-02 (revision 186), 0.4 on 2026-12-07 (revision 230), 0.4.1 on 2026-12-12
(revision 258), 0.5 on 2026-12-17 (revision 296), and 0.6 on 2026-12-27 (revision 511). This document is revised,
not versioned: each revision in §21 is a change to the language, and each compiler release
(`v0.6.0`, …) carries one revision.
**Target:** a light, safe systems language that builds fast, for the places C++ is used
today: games and engines, embedded systems, tools, and real-time code. Its output is C,
built by any C compiler (clang, GCC, MSVC, TCC), and its foreign interface is C's; a
Cranelift backend, for faster builds and a JIT, is planned (D-0145).

There is one file per top-level section. **Start with §0.1**, the whole language on one
page. Section numbers never change: code, commits and the other documents cite them
(`spec §6.4`), and the file names only make them easier to find.

| § | Section |
|---|---|
| §0 | [How to read this document](00-how-to-read-this.md) |
| §1 | [Design principles](01-design-principles.md) |
| §2 | [Lexical structure](02-lexical-structure.md) |
| §3 | [Projects, modules, and imports](03-projects-modules-and-imports.md) |
| §4 | [Visibility](04-visibility.md) |
| §5 | [Types](05-types.md) |
| §6 | [Value semantics: ownership, copy, move, drop](06-value-semantics-ownership-copy.md) |
| §7 | [Declarations](07-declarations.md) |
| §8 | [Generics](08-generics.md) |
| §9 | [Errors and absence](09-errors-and-absence.md) |
| §10 | [Statements and control flow](10-statements-and-control-flow.md) |
| §11 | [Operators](11-operators.md) |
| §12 | [Metaprogramming](12-metaprogramming.md) |
| §13 | [Reflection](13-reflection.md) |
| §14 | [Memory and allocators](14-memory-and-allocators.md) |
| §15 | [C and C++ interoperability](15-c-interoperability.md) |
| §16 | [Code generation](16-code-generation.md) |
| §17 | [Compiler architecture and toolchain](17-compiler-architecture-and-toolchain.md) |
| §18 | [Decisions log](18-decisions-log.md) |
| §19 | [Roadmap](19-roadmap.md) |
| §20 | [Appendix: grammar sketch](20-appendix-grammar-sketch.md) |
| §21 | [Changelog](21-changelog.md) |
| §22 | [Threads](22-threads.md) |
