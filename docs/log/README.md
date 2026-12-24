# The build log

What each milestone built and decided, one file each. It is the record, not the plan:
**open work is the backlog, `docs/tasks.md`**, and what changed in the language is spec §21. Read a
file here when you need to know *why* something is the way it is; nothing here is needed to
decide what to do next.

When a milestone or revision lands, add its section to the matching file (newest first
within a file is fine; the files are not ordered among themselves), and set the tasks it closes
to `status: done` in `docs/tasks/`.

| File | Covers |
|---|---|
| `m0-m4.md` | lexer, parser, formatter, modules, type checker, codegen and `dz run` |
| `m5.md` | ownership: `own`, `move`, `copy`, `drop`, flow analysis, `dz_hir` |
| `m6.md` | generics, traits, monomorphization; r12–r17 (`unsafe`, `impl`, `move`, `if let`) |
| `m7.md` | C and C++ interop from vendored source, r18–r29 |
| `m8.md` | `switch` on constants, generic unions, r36–r38, the feature matrix |
| `r30-inheritance.md` | struct inheritance, its plan and r30 |
| `r81-ties.md` | ties, `kills` clauses and compiler-placed memory (D-0091, T-0107), built in steps |
| `m9.md` | language server, VS Code extension, tolerant analysis, quick fixes |
| `m10-m11.md` | macros (r63), reflection (r51), checked attributes (r52) |
| `m12.md` | the standard library, r39–r80, Breakout, the examples on six C libraries and SDL3, CMake recipes, CI fixes along the way |
| `m22-placement.md` | placement finished (0.3): owner arenas and the rest of §14.6's "not yet", starting with the `frame` benchmark |
| `m19-threads.md` | threads (0.3, spec §22): deep `&` and `Iterate::get(&mut self)` first |
| `m18-web.md` | the web (0.5): targets, `--target web`, `OS_WEB` and the pointer-width flags |
| `r258-findings.md` | what the specification's rewrite (r258) found running its samples, T-0568 to T-0605, fixed in 0.5 |
| `m21-msvc.md` | MSVC (0.3): the runtime without builtins, wrapping and empty loops without flags, `dz` driving `cl.exe` |
| `cranelift.md` | the Cranelift backend beside C, stage by stage (T-0343) |
| `tooling.md` | build modes, `dz test` (M14), `dz bench` (M15), CI, the parallel suite, `--format=json`, `dz fix`, `dz explain`, `--no-line-directives`, the WebAssembly build, the whole-program benchmarks against C++, the C backend prototype (T-0338), and releases with their installers and `dz new` |

**Where things stand (2026-10-21):** M0–M8, M10, M11, M14 and M15 are done; M7 is done
apart from the rows left in the register; most of M9 was pulled forward; M12's criterion
(Breakout) is met and the stdlib is being filled in.
