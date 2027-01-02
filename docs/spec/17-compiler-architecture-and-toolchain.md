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
  dz_clif        the Cranelift backend, which makes debug builds (§16)
  dz_cppimport   reads a C or C++ header with libclang, loaded at run time, into plain
                 declarations that become a module of their own (§15)
  dz_driver      the analysis pipeline as a library, shared by the CLI and the language
                 server; unsaved editor buffers can stand in for files
  dz_lsp         the language server (§17.4)
  dz             the `dz` command (§17.3)
```

`dz_c` lowers each body to an intermediate form held as data, shaped like the source (every
drop a statement at the exit it runs on, every temporary a named local, every call a call of
one concrete function), and prints C from that. The Cranelift backend (§16) works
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
dz build [path]            build a project
dz c [path]                generate C only, no compilation
dz test [path] [filter]    build the project's #[test] functions and run them; one with parameters,
                           with many values of each (--seed N for others)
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
dz query <name>            where a name is declared and what it is: Player::hit, or as the
                           program writes it, rl::Window, or a dependency, rl
dz query references <name> every use, and the function each is in
dz query outline <file>    a file's declarations
dz query uses              what the project touches outside itself, and where
dz query uses <library>    what it uses of a library or of a C header, and where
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
- **`query uses` is about the program as it is**, and no signature says what a function touches. It lists each place in the
  project's own code that reaches a file, another program, the environment, the input, a thread, the time or randomness, by the
  call that reaches it: one to `std`, whatever `std` does to get there, or to C. C code may do anything, so a call to it is
  listed as that, and never as nothing. Each library is one line, with what its code touches, and that of what it is built on. What is printed is not
  listed, nor is what a build leaves out (§12.10).
- **`test` and `bench` exit 1 when the project does not build, and 2 when a test fails.**
  With `--format=json` they print one document: the tests or benchmarks, how many passed and
  failed, or the diagnostics as `check --format=json` gives them. A filter runs only the
  ones whose name contains it.
- **A test with parameters is run with many values of each.** It calls what the program calls, and fails as any test does, by
  stopping: at an `assert`, or at a sum that does not fit (§5.1).

  ```dz
  pub struct Player {
      pub hp:    u32 = 100
      pub armor: u32 = 0

      pub fn take_damage(&mut self, amount: u32) {
          if amount > armor {
              hp -= amount - armor
          }
      }
  }

  #[test]
  fn damage(mut player: Player, amount: u32) {
      player.take_damage(amount)
  }

  on start() {}
  ```

  When one fails, smaller values are tried until none that is smaller fails, and those are what it prints, as a program
  writes them:

  ```text
    FAIL  game::damage
            player = Player{ hp: 0, armor: 0 }, amount = 1
            panic: 0 - 1 does not fit in `u32`
              at src/main.dz:7:13
  ```

  - **The edges come first**: 0, 1, -1, the smallest and the biggest of a number, each variant, an empty list and one of one
    and of two. Every combination of them is tried while that is under 1,000, and 1,000 of them otherwise; then 1,000
    others. It stops after a second. A float is never a NaN nor an infinity.
  - **The values are the same in every run and on every machine.** `dz test --seed N` gives others.
  - **What is made**: every number, `bool`, `char`, `String`, `&str`, `List<T>`, `&[]T`, `[N]T`, `T?`, tuples, enums, unions,
    and the structs whose fields are made, `std`'s plain ones such as `Vec2` with them. A `&T` or a `&mut T` of one is lent to
    the test. Another type is an error at the parameter, which names the field that is in the way (`DZ0546`).
  - **A struct is made as the test could write it.** By its constructor if it has one, each in turn if it has several; and by
    its literal otherwise, where a private field is left to its default.
  - **A value that makes no sense for the test is for the test to leave**, `if player.armor > 1000 { return }`. The run says how
    many of its values returned before the end: `ok    game::damage  (1027 values, 716 returned early)`.
  - **A run of more than ten seconds is stopped**, and fails with the values it had.
  - With `--format=json`, `runs` and `returned_early` say how many, and `values` what it failed with. (D-0290)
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

## 17.6 Hot reload

**`dz dev` runs a program and puts new code in it as it runs, its state kept.** (D-0282, D-0012) It builds the
program, runs it, and stays. A reload is asked for by `dz dev reload` from another terminal,
which waits and prints the build's errors or what became of it, so a script or an agent can ask too, or, with `--watch`, by a
save of a source file, of `dazzle.toml` or of anything in the program's `files` (§3.1). `dz dev restart`, `stop` and `status` do as they say. What is typed in the window of `dz dev` is the
program's, all of it. `dz run`, `dz build` and
a release build have none of it.

**New code is taken between two ticks** (§3.1), or in `Program::goes_on()` where a library's `on run` runs the program, where no code of the program's is running but its threads'. The state
stays, and so do the statics, the C and C++ libraries with all they hold, and the threads, each of
which goes on with the code it started with. A function kept as a value, and a `virtual` or trait method, is the
new one from then on. A closure kept in the state is not.

**A type of the state may change, and the state is kept, a field at a time** (T-1583). A field is the same if it has the same
name and type, wherever it is written:

- a **new field** starts at its default (§7.3);
- one that **is gone** is dropped, by the code that made it;
- one that **has another type** is both: what it held is dropped, and it starts at its default;
- an **enum**'s variants and a **union**'s are the same by name too, and there may be more of them than there were.

So it is for each value of the type that the state holds: in a field, an optional, a tuple, an array, a `List`, a `Deque`, a
`SlotMap`, a `BinaryHeap`, a `Box`, or as a value of a `HashMap`. What an `Rc` shares is written anew once, and every `Rc` and
`Weak` that shared it still does. A static's value is kept in the same way (T-1588). `dz dev` says what a type gained and lost.

**A state the new code cannot use starts the program again**, and why is said: "`Unit` now has `team: i32`, which has no
default to start at". It is one where

- a value has a new field with no default, a field of a union's variant included, or is of a variant that is gone;
- a type that changed is in the keys of a map, or behind a `^` pointer or a trait's object;
- an `Rc` shares a value of one with what `dz dev` does not find, a thread or a library, or as the base of what it is;
- a static has one and is each thread's own, or synchronises (§22.5), or is a library's that runs the program (`on run`), or may be
  used by code from before: by a function that was used as a value and no longer is, a method of a type with `virtual` methods that is
  gone, or the drop of another static that is gone;
- a function kept as a value is lent one, and the code no longer uses it as a value;
- a type with `virtual` methods changed, or a `#[packed]` one, or the `Hash`, `Eq` or `Ord` of a type;
- a C library changed, or `on start` gives a state by another name.

A mistake in the program is told, and what is running runs on. **A pointer that C keeps to a value of a type that changes is
not known of**: a `Box`, a `List`, an `Rc` or a static has its values in other memory after.

Limits: a tick that takes long keeps the new code waiting, unless it asks `Program::should_return()` (§3.1); a static's changed first value waits for a start; and
code that was replaced stays loaded, some hundred KiB for each reload.

**`impl Reload for T` is what a `T` does at each reload**, before the next tick (D-0282). Most types need none, as the
program keeps all it had: it is for one that made something from what is written in the code, as a shader from its text, or
from a file, as a texture. So it runs once new code is in, and also where a reload is asked for and the code is the same
(T-1605): the file may be another, which `dz dev` does not know of.

```dz
struct Tone {
    pub hz: f32
}

impl Reload for Tone {
    fn reload(&mut self) {
        self.hz = 440.0
    }
}
```

It runs once for every `T` that the statics hold, in the order they are built, and then for every one in the state. A
value's fields go first, top to bottom, then the value itself, so what it holds is ready: `drop` goes the other way. A
list's items go first to last, a base's part before what is added to it, and what several `Rc`s share once. What is in a map
goes in the map's order, and its keys are left alone; what only a `Weak`, a `^`, a closure, a channel or a `#[thread_local]`
static leads to is not looked for, nor what an `Rc` shares with another thread.

Nothing calls `reload` by name (`DZ0520`): it may change all of its value and use plain
statics, and says neither. It ends nothing that a static holds (`DZ0415`), nor what an `Rc` shares where its value may be
(`DZ0940`), since that is where it is run from. `dz run` and a release build never run one.

