# Dazzle for VS Code

Language support for [Dazzle](../../docs/spec/README.md). The extension only starts the compiler's
own language server, `dz lsp` (spec §17.4), so everything it knows comes from the compiler.

- **Highlighting**: a TextMate grammar, refined by the compiler's semantic tokens. Parameters,
  locals, fields, methods, variants and constants are coloured by what they resolve to, so
  the colour of a name matches what hover says about it.
- **Errors and warnings as you type**, with the compiler's codes (`DZ0412`) and related spans
  (a use-after-move also shows where the move was). While there is a syntax error, only
  syntax errors are shown; type errors come back once it parses.
- **Unused bindings** get a warning and are drawn faded. Name one `_x` to say it's unused
  on purpose, for example a guard kept only for its `drop`.
- **Hover**: the type of a local or expression, or a declaration's signature and `///` docs;
  at an allocation, where its memory goes; a type's size and alignment and a field's offset,
  as the C compiler lays them out; that a pointer to a trait is two words, and what an `own`
  field owns.
- **Go to definition, find references, highlight**: locals, functions, types, fields,
  methods (including `impl` methods and inherited trait defaults), variants, constructors.
- **Rename** across the project. A struct is renamed together with its constructors, and a
  trait method together with the methods implementing it.
- **Completion**: names in scope, keywords and builtins; after `.`, the members of whatever
  expression comes before it (`a.b().` included); after `::`, module items, variants and
  type queries. Names of a dependency your `dazzle.toml` does not open are offered too, and
  written with its key: typing `DrawLi` inserts `rl::DrawLine`. A name two opened
  dependencies share is offered once per key, since bare it would not compile. Inside a
  macro's invocation, the words its pattern may take next: `state` between a `#machine`'s
  states.
- **Links in `dazzle.toml`**: Ctrl+click a recipe's `import = ["raylib.h"]`, or a
  dependency's `cpp = "raylib"`, to open the header the compiler found; a dependency's
  `path` opens that project's manifest. In code, going to the definition of a key — `rl` in
  `rl::DrawLine` — does the same, and hover says what it names.
- **Doc comments**: typing `///` above a function, method or constructor offers a comment
  with an `@param` line for each parameter and an `@return` when it returns something;
  Enter takes it, and Tab moves from one line to the next. Hover lays the commands out.
- **Signature help** inside a call, with the `@param` of the argument being typed, and
  **inlay hints** showing inferred types on `let`,
  `for` and `case` bindings, the `kills` clause a body needs where none is written, what a
  body kills where its clause says more (`kills self`, then `body kills self.log@lines`),
  and what dies at the end of each block, last declared first (`drop snd, tex`; the
  `dazzle.inlayHints.drops` setting turns these off).
- Outline, **Go to Symbol in Workspace**, and Format Document.
- **Run**: the ▷ button in the editor's title bar (or Ctrl+F5) saves everything and runs
  `dz run` on the file's project, the nearest folder above it holding a `dazzle.toml`. **Check
  Project**, next to it, runs `dz check`. Output appears in the terminal panel.
- **Debug**: set breakpoints in `.dz` files and press F5 (or the **Debug Project** button).
  See [Debugging](#debugging).

Everything except rename keeps working next to a syntax error: the compiler still resolves
and types the code around it.

## Debugging

There is no Dazzle debugger, and none is needed. Every generated C statement carries a
`#line` pointing back at its `.dz` file and line (spec §16.3), so the debug information the
C compiler writes already talks about Dazzle source. A `dazzle` launch configuration runs
`dz build` and then starts a native debugger on the result:

| The build used | Debugger | Needs |
|---|---|---|
| clang or MSVC on Windows (writes a `.pdb`) | Visual Studio debugger (`cppvsdbg`) | C/C++ extension |
| Cranelift, the TCC shipped with `dz`, or GCC | gdb (`cppdbg`) | C/C++ extension, `gdb` on `PATH` |
| anything else | CodeLLDB | CodeLLDB extension |

A debug build that names no compiler is made with none but what `dz` has inside, which writes DWARF:
for the Visual Studio debugger on Windows, name clang in `DZ_CC`.

With no `launch.json`, F5 in a `.dz` file debugs that file's project. To customise, add a
**Dazzle: Debug project** configuration; it takes `project`, `args`, `cwd`, `stopAtEntry`,
and `debugger` (`auto`, `vsdbg`, `gdb` or `lldb`). The project must build in `debug` mode
(`[build] optimize = "debug"`, the default), which compiles with `-O0 -g`.

Stepping into `List`, `String` or `HashMap` opens the standard library: `dz` writes it to
its cache for the debugger (`~/.cache/dazzle` on Linux, `%LOCALAPPDATA%\dazzle` on
Windows), since it is otherwise compiled into `dz`.

With gdb, values show as Dazzle's: a `String` and a `&str` as their text, a `List` and a
slice as their elements, and `T?` as its value or `none` (`dazzle_gdb.py`, which the
extension loads). With the Visual Studio debugger, `str` shows as text (`dazzle.natvis`); a
slice shows as its `ptr` and `len`, and `T?` as `has` and `value`.

What still shows through:

- A name C keeps for itself has a `_` after it: `short_`.
- In a build through C (`--backend c`), variables named `t_4`, `recv_1`, `a_11` and similar
  are temporaries the compiler introduced, and not in your code; a second `v` of a function
  is `v__1`; and a function is `game__Player__hit`. In one by Cranelift the temporaries are
  left out, and the names are yours: `v`, `game::Player::hit`.
- Types appear under their C names: `game_Player`, `std_List_1_i32` for `List<i32>`,
  `opt_i32` for `i32?`. Outside gdb, a `List`'s elements are behind `m_data`, with `m_len`
  of them.
- Watch expressions are evaluated as C, not Dazzle.
- Step Into on a line that indexes or calls a small runtime helper can land in
  `build/c/dz_rt.h`; Step Out returns.

## Setup

Build the compiler, then build and install the extension:

```bash
cargo build -p dz
cd editors/vscode
npm install
npm run deploy
```

`deploy` packages `dazzle.vsix` and installs it with `--force`. The version stays 0.6.0, and
without `--force` VS Code keeps the build it already has. Then run **Developer: Reload
Window**.

The extension looks for `dz` in this order:

1. the `dazzle.server.path` setting (`${workspaceFolder}` is expanded),
2. `target/debug/dz` or `target/release/dz` inside an open workspace folder, whichever was
   built last,
3. `dz` on `PATH`.

A release build analyses several times faster than a debug one, which the editor feels on a
large project: `cargo build --release -p dz` and the server switches to it.

When you work on a Dazzle project outside this repository, point `dazzle.server.path` at the
compiler build, for example `C:/path/to/dazzle/target/release/dz.exe`.

The extension runs a copy of `dz`, so `cargo build` can replace the binary while the editor is
open. When the binary changes, the server restarts on its own (turn this off with
`dazzle.server.restartOnRebuild`). **Dazzle: Restart Language Server** restarts it by hand.
Server output, including any compiler panic, is in the **Dazzle** output channel.

## Limits

These are open tasks in the backlog, `docs/tasks.md`, under M9:

- Rename waits until the project parses, because code that doesn't parse could hide uses
  of the name.
- Not yet available: code actions where there is no error, such as adding an `impl Drop`.
