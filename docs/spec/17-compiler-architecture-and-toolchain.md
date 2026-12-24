# 17. Compiler architecture and toolchain

This section describes the compiler as it is built: its crates, the order its phases run
in, the `dz` commands, the language server, and how it is tested. Unlike the rest of the
specification, it names the compiler's internals.

## 17.1 Implementation

The compiler is written in **Rust**, as a Cargo workspace of these crates:

```
crates/
  dz_span        byte spans, source maps, line and column mapping
  dz_diag        the diagnostic model and its rendering (codespan-style, with notes and
                 fixes); every diagnostic code and its range, in codes.rs
  dz_lex         tokens (§2)
  dz_ast         the untyped syntax tree, one node per source construct, and a span-free
                 dump that tests and `dz parse` print
  dz_parse       recursive descent, Pratt parsing for expressions, error-recovering (§20)
  dz_fmt         the formatter
  dz_project     dazzle.toml, source globs, the dependency graph, git fetching, the C and
                 C++ library recipes (§3, §15.1); and the standard library, src/std/**/*.dz,
                 real Dazzle (§14.4)
  dz_macro       macro declarations checked, invocations matched and expanded with
                 hygiene (§12)
  dz_resolve     module symbol tables, imports, visibility, name binding (§3, §4)
  dz_hir         the resolved, typed, desugared tree and its types, built by the checker
  dz_check       types, traits, generics checked at their definition, what runs at the
                 same time (§5, §7, §8, §9, §10, §11, §22)
  dz_flow        moves, drops, initialisation, ties and kills, and where memory is placed
                 (§6, §14.6)
  dz_mono        which generic instances exist, and a concrete body for each (§8.4)
  dz_c           C11 emission, the runtime, `#line` mapping, and the C side of the
                 wrappers over C++ headers (§16, §15.6)
  dz_clif        the Cranelift backend, being built (§16): not in a released `dz`
  dz_cppimport   reads a C or C++ header with libclang, loaded at run time, into plain
                 declarations that become a module of their own (§15)
  dz_driver      the analysis pipeline as a library, shared by the CLI and the language
                 server; unsaved editor buffers can stand in for files
  dz_lsp         the language server (§17.4)
  dz             the `dz` command (§17.3)
```

`dz_c` lowers each body to an intermediate form held as data, shaped like the source (every
drop a statement at the exit it runs on, every temporary a named local, every call a call of
one concrete function), and prints C from that. The Cranelift backend being built (§16) works
from what the same lowering gives, one function, type or table at a time.

## 17.2 Pipeline

```
 source .dz
     │  dz_lex        tokens
     │  dz_parse      syntax tree (recovers from errors; always produces a tree)
     │  `#if`         only the branches the build's flags select (§12.10)
     │  dz_macro      syntax tree with macros expanded
     │  dz_resolve    every name bound to a definition; visibility enforced
     │  dz_check      every expression typed; traits solved; generics checked once
     │  dz_flow       ownership, moves, drops, ties and kills checked; memory placed
     │  dz_mono       generics instantiated
     │  dz_c          the lowered form, then C text with #line
     ▼
 build/c/*.c ──► clang / GCC / MSVC / TCC ──► binary
```

C and C++ headers are imported while the manifests are loaded, before any Dazzle source is
read, so an imported header is a module like any other by the time names are resolved.

Two properties are load-bearing:

- **The parser always produces a tree.** It never stops at the first error, because the
  language server runs the same parser on half-typed code at every keystroke. Every error is
  a diagnostic *and* a token or node, so the tree is always complete.
- **Every phase is a pure function of its input**, so results can be cached and only what
  changed is analysed again. The editor keeps the checked standard library, and each
  function body's checked tree, ownership findings and instances, and reuses them while the
  body and what it depends on are unchanged. A build lowers again only the modules an edit
  can affect, and compiles again only the C files whose text changed (§16.6).

## 17.3 CLI

```
dz new <path>              create a project: a manifest, a hello world, a test
dz new --agent <path>      the same, with the files that tell a coding agent the language
dz agent init [path]       add those files to a project, overwriting none
dz run [path] [-- args]    build the project and execute it, giving it `args`
dz run <file.dz> [-- args] the same of one file that is in no project (§3.1)
dz build [path]            generate C and compile it
dz c [path]                generate C only, no compilation
dz test [path] [filter]    build the project's #[test] functions and run them
dz bench [path] [filter]   build the project's #[bench] functions and time them (--release)
dz fetch [path]            fetch the dependencies and build their C and C++ libraries (§3.2)
dz check [path]            check the project without generating code (what the editor runs)
dz check <file.dz>         the same of one file that is in no project
dz fix [path]              apply the fixes the compiler is certain of (--dry-run lists them)
dz placements [path]       where each allocation goes, a region or the heap, and why (§14.6)
dz hir [path]              check, and print the typed tree
dz lex <file.dz>           print the token stream
dz parse <file.dz>         print the syntax tree
dz expand <file.dz>        print the file with every macro invocation expanded (§12.6)
dz fmt [path...]           format in place: the files and projects given, or the project here
dz explain [code...]       what a diagnostic means, with a wrong and a right program
dz profile <file.json>     a --profile run's report, as text (§16.7)
dz profile diff <a> <b>    what got slower, bigger or more frequent from one run to another
dz api [name]              signatures and comments of std, the dependencies and the project
dz bind <key>              a binding for a C library the project imports: a first draft, or
                           what its header added and changed since (§15.2)
dz api search <words>      the declarations that say them
dz query <name>            where a name is declared and what it is
dz query references <name> every use, and the function each is in
dz query outline <file>    a file's declarations
dz rename <name> <new>     rename everywhere, checked before anything is written
dz doc [§N | words]        the primer, the specification and the decisions, built into dz
dz doc search <words>      the sections and examples that say them
dz examples                the example programs, built into dz, to read and copy
dz lsp                     the language server, on standard input and output
```

`path` is a `dazzle.toml` or a directory holding one, and defaults to the current directory.
`dz <command> --help` prints that command's usage.

- **`check` and `placements` take `--format=json`**, which prints every diagnostic, or every
  placement, as JSON on standard output. `placements --heap` lists only what goes on the heap
  or in a shared region.
- **`test` and `bench` exit 1 when the project does not build, and 2 when a test fails.**
  With `--format=json` they print one document: the tests or benchmarks, how many passed and
  failed, or the diagnostics as `check --format=json` gives them. A filter runs only the
  ones whose name contains it.
- **The project's tests and benchmarks are its root's, and those of the modules it reaches by
  `path` inside its folder.** A library's, fetched with `git` or beside the project, are run
  in the library's own folder, where the files they read are. (T-0940)
- **`fmt --check` reports the files that are not formatted** and exits 1 if there are any;
  `fmt --stdout <file.dz>` prints the formatted file without writing it.
- **The commands that build take a mode and flags**: `--debug` (the default), `--release`
  or `--shipping` (§16.5); `--flag NAME` and `--flag engine::NAME` (§12.10);
  `--track-memory` (§14.2); `--profile` (§16.7); `--log LEVEL` (§12.9); `--target` (§12.10); and
  `--no-line-directives` (§16.3). The C compiler is `--cc`, and the C++ compiler `--cxx`
  (§16.5).

`--timings` on `check`, `c`, `build` and `run` prints how long each phase of §17.2 took, on
standard error: reading the manifests, importing C and C++ headers, each of Dazzle's own
phases, lowering to C, building the vendored libraries and the wrappers, the C compiler, and
the link. Principle 6 is "compile fast", and this is how a build shows where its time went.

**`dz fmt` has one style, and a project may set two things about it** in `[fmt]` (§3.1):

- `max_width`: where parameter lists, struct literals and arrays break, one item to a line;
- `compact_arms`: whether a `switch` arm whose body is one value stays on its `case` line,
  `case 0 { Kind::Rat }`. A value here is a literal, a name, a variant, a struct literal, a
  field, or an operator or cast of those. An arm that calls something or leaves keeps its
  lines.

The editor formats in the same project's style. Nothing else is configurable, so every
project reads alike. (D-0133)

## 17.4 Language server

The language server shares every crate above: it is the compiler with a different front
end, not a reimplementation. It is built on `lsp-server`, a synchronous loop, rather than
`tower-lsp`. The compiler's types are single-threaded (`Ty` holds `Rc`s), so an analysis
cannot live in the `Send + Sync` state an async server needs.

Its features, in priority order:

1. Diagnostics as you type, a short pause after the last keystroke, and on save.
2. Hover: the type and the doc comment, its `@param` and `@return` laid out (§2.3); at an allocation, where its memory goes (§14.6); at
   a closure, what it captures (§7.8). A type's size and alignment, and a field's offset, as
   the C output lays them out on the machine the editor runs on (§5.5); a generic type's,
   where an instance is written. A pointer to a trait says it is two words (§7.6), and an
   `own` field that its struct owns what it points at (§6.3).
3. Go to definition, find references, highlight, go to implementation, call hierarchy, and
   rename. Rename is safe because there is no overloading: one name, one symbol.
4. Completion: members after `.`, module members after `::`, struct-literal field names,
   `case` arms for a union, **and inside generic bodies**, which is the payoff for
   definition-site checking (§8.1). A bare name also offers the exports of dependencies
   that are not opened, and choosing one writes it with its key: typing `DrawLi` inserts
   `rl::DrawLine` (§3.2). Signature help inside a call's arguments, with the argument's
   `@param`. Typing `///` above a function offers a doc comment with a `@param` for each
   parameter and an `@return` when it returns something (§2.3). In `dazzle.toml`, a
   header in a recipe's `import` and a dependency's `path` are links to what they name.
5. Completion inside macro invocations, from the macro's declared grammar (§12): the words
   its pattern may take at the cursor, and inside a fragment that holds code, the code's
   own names.
6. Code actions: every fix a diagnostic carries, the same edits `dz fix` applies when the
   compiler is certain of them. Among them: fill a `switch`'s missing arms, implement a
   missing trait method, write `.clone()` at a move a later use needs kept, remove a
   `move(…)`, and write a missing `kills` clause. Actions offered where there is no
   diagnostic, such as adding an `impl Drop`, are planned.
7. Inlay hints: inferred types on `let`, `for` and `case` bindings; field names in a
   positional struct literal; the `kills` clause a function that writes none needs, and
   what a body kills when its clause says more (§6.7); after a block's `}`, what dies there,
   in the order it does (§6.5).
8. Semantic tokens, document symbols, workspace symbols, formatting.

Not built yet: the planned part of item 6.

## 17.5 Testing strategy

Tests snapshot broad corpora, and pin one rule each in targeted unit tests, so a regression
names the rule it broke rather than producing a large snapshot diff. `docs/testing.md` maps
every corpus to what it covers.

| Layer | Method |
|---|---|
| Lexer | `tests/lex/*.dz`, token dumps snapshotted |
| Parser | `tests/parse/*.dz`, syntax-tree dumps snapshotted, including deliberately broken input |
| Formatter | `tests/fmt/*.dz` and the whole-program corpus: idempotence, the tree preserved, the output re-parsing, every comment kept |
| Macros | `tests/expand/*.dz`, expansions as `dz expand` prints them |
| Resolution and types | `tests/workspace/`: multi-module workspaces; `typed/` must check with zero diagnostics, and `typeerrors/` holds one deliberate failure per type rule |
| Ownership | `tests/flow/*.dz`, one file per ownership rule, naming its code in `// expect:` |
| Diagnostics | `tests/errors/*.dz`, one program per mistake through the whole pipeline, with its exact codes in `// expect:` |
| Every context | `crates/dz_driver/tests/feature_matrix/`: every construct and mistake in every context |
| End to end | `tests/run/*/`, compiled with a real C compiler, executed, and the output compared with `expected.txt` |
| Codegen | targeted tests that read the generated C |
| Examples | every project in `examples/` builds and is formatted |
| Benchmarks | `tests/bench_programs/`: time, and peak memory and page faults pinned per system |

A test asserts diagnostic codes, never message text, so the wording stays free to improve.
`insta` provides `cargo insta review` for accepting snapshot changes.

Every rule in this document should end up with at least one test.

## 17.6 Hot reload — constraints to honour now

Hot reload is **not built**, but it matters enough that the design must not foreclose it.
Nothing here needs building yet; each item is a rule that later work must not break.

The target: `dz run --hot` builds each module as a shared library, watches the source, and
on a change rebuilds and swaps that module without restarting the game or losing world
state. It is one command, not a mechanism each project builds again. The planned Cranelift
backend's JIT is one way to load the new code (§16, D-0145).

**What already points the right way.** Several decisions taken for other reasons are what
reload needs, and must stay that way:

| Decision | Why reload needs it |
|---|---|
| One generated C file per module (§16.1) | gives a natural shared-library boundary with no extra build configuration |
| No global constructors in generated code (§16.4) | a reloaded module has no hidden initialisation order to run again |
| No program names an allocator; the compiler places memory, through `std` (§14.6) | memory allocated by the old library is freed by allocators the host owns, so a swap never orphans an allocation |
| The static type table (§13) | field names, types and offsets are what a state-migration pass needs |
| `#[export]` (§15.5) | already the declared, stable interface between host and module |

**What must be added later, and what it constrains now.**

1. **State migration.** On reload, live objects were laid out by the *old* build. The type
   table makes this tractable: walk the old and new `Type`s, copy fields matched by name
   and type, default-initialise new fields, and drop fields that disappeared. This needs the
   table to be complete for reloadable types, so `--hot` implies `type_info = "all"`.
2. **Stale vtables and function pointers.** Any dynamic-dispatch pointer held across a
   reload points into the unloaded library. **Constraint on §7.6:** a vtable must be
   addressable by a stable, deterministic id (a hash of the type and trait names), not only
   by its address, so it can be found again after a swap. That is cheap to guarantee now
   and expensive to add later. The id is not built yet: it is built with hot reload
   (T-0587).
3. **Persistent state.** `#[persist]` on a module-level binding marks state that survives a
   reload; everything else is rebuilt. Not designed yet.
4. **Reload safety.** A swap may happen only where no reloaded code is on the stack: in
   practice, the top of the frame loop.
