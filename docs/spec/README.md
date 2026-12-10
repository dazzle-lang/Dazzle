# The Dazzle Language Specification

**Version:** 0.4 (released 2026-12-07), revision 251
**Status:** M0–M8, M10, M11, M14 and M15 implemented, and most of M9, M12 and M19 — Dazzle
programs compile to C and run, own, move and drop their resources deterministically, have no
undefined behaviour outside `unsafe`, data races included (§1.1, §22), get their memory where the
compiler places it (§14.6), have generics, traits, unions, macros, closures and reflection,
call C libraries, and C++ ones through C wrappers, that `dz` builds from vendored source, run
about as fast as the same programs written in C++, and are edited with a language server
that analyses incrementally. Still to come: the editor lacks some code actions (M9), and the
standard library, which has carried a game written without C++ (M12's criterion), is still
growing. Threads (§22) are built: `parallel for`, `parallel` blocks and their results,
`spawn`, `Mutex`, atomics, `Once` and channels; a `parallel for` whose passes add to one
result, and jobs with dependencies, are not (M19).
Open work is the backlog, `docs/tasks.md`; what was built, milestone by milestone, is in `docs/log/`.

**0.1 was released on 2026-11-04**, at revision 117, by the author's decision: a language
server to work in (§19 M9), a standard library a game is written against (M12), and C++
interop (M7) were all there. **0.2 was released on 2026-11-17**, at revision 143, again the
author's decision: memory placed across calls, incremental builds, Dear ImGui called as C++
writes it, dependencies fetched with git, and benchmarks level with C++. **0.3 was released on
2026-12-02**, at revision 186, the author's call: threads checked at compile time, tools for
coding agents, MSVC, and memory placement finished, with what its plan left moved to 0.4.
**0.4 was released on 2026-12-07**, at revision 230, the author's call: C as the output in
place of C++, C++ headers still imported through C, TCC shipped with `dz`, closures and the
rest of threads, and every result that points saying where. The language is still
young and still changes. This document is revised, not versioned: the revision numbers in §21
track *changes to the language*, and the compiler's releases (`v0.1.0`, `v0.2.0`, `v0.3.0`, `v0.4.0`, …) say
which revision they carry.
**Target:** a light, safe systems language that builds fast, for the places C++ is used
today: games and engines, embedded systems, tools, and real-time code. Up to 0.3 it compiled
to C++17 and imported C++ headers; from 0.4 its foreign interface is C and it has two
backends: C, built by any C compiler (clang, GCC, MSVC, TCC), and, planned, Cranelift, for
faster builds and a JIT (D-0145, r187). C++ cost the edit-and-run loop its speed and, at a C++
library, the language its ties and placement.

One file per top-level section; **start with §0.1**, the whole language on one page. Section
numbers are stable and are what code, commits and the other documents cite (`spec §6.4`);
the file names only make them findable.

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
| §15 | [C++ interoperability](15-c-interoperability.md) |
| §16 | [Code generation](16-code-generation.md) |
| §17 | [Compiler architecture and toolchain](17-compiler-architecture-and-toolchain.md) |
| §18 | [Decisions log](18-decisions-log.md) |
| §19 | [Roadmap](19-roadmap.md) |
| §20 | [Appendix: grammar sketch](20-appendix-grammar-sketch.md) |
| §21 | [Changelog](21-changelog.md) |
| §22 | [Threads](22-threads.md) |
