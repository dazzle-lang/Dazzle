---
id: T-0538
title: A Windows program can be a GUI app, with no console window
milestone: M12
status: done
kind: feature
area: build
---

Raised by the user, 2026-12-10, for later. A game or a GUI tool on Windows is a win32
program of the GUI subsystem: started from Explorer, it opens its window and nothing else.
Every program `dz` builds is linked for the console subsystem, so a raylib or SDL game opens
a console window beside its own, and there is no way to say otherwise. C does it with
`/SUBSYSTEM:WINDOWS` or `-mwindows`, Rust with `#![windows_subsystem = "windows"]`.

## What was built (2026-12-16)

The user's calls: a key on the build's target, in every build mode, and a panic shown in a
message box. `console = false` in `[build.target.windows]` (spec §3.1, §16.5, r293), the
root's counts; anywhere else, `[build]` or another system's table, it is an error, said on
every system, as a value that is not a bool is.

- **The link**: `/SUBSYSTEM:WINDOWS` for `cl.exe`, `-mwindows` for GCC (MinGW),
  `-Wl,-subsystem=windows` for TCC, and `/subsystem:windows` through `-Xlinker` for clang,
  which links with `lld-link` or `link.exe` there. The program's C gets a `WinMain` that
  runs `main`, declared as `<windows.h>` declares it, so every C runtime's GUI entry finds
  it and no `/ENTRY` is needed; `main` reads its arguments from `GetCommandLineW`
  already (T-0537).
- **Streams**: none are needed. `dz_write_stream` asks `GetStdHandle`, and a null handle is
  no console, so it falls to `fwrite`, which fails quietly. Started by `dz run`, the
  program inherits its streams and prints as before.
- **A panic**: every panic's text goes through `dz_say`, which writes it to the error stream
  and, on Windows, keeps its first 2 KiB; `dz_abort` then gives it to
  `OutputDebugStringW`, and, when the program has no error stream, shows it in
  `MessageBoxW`, from `user32.dll` loaded then, so a program that shows no box links
  nothing more. A stack overflow is still only written: its handler runs in the guard
  page's 32 KiB, not enough for a message box.
- **`examples/breakout`** names it, so `every_example_builds` links a program of no
  console on each Windows row.

Tested by `console_belongs_to_windows`, `a_program_of_no_console_has_a_winmain`, and on
Windows `a_program_of_no_console_is_a_gui_program`, which reads the PE header's
`Subsystem` (2 with the key, 3 without) on each compiler CI's Windows rows name and checks
the program still prints to the streams it is given. Written on Linux; **checked on
Windows on 2026-12-16**, with cl, clang, MinGW's gcc and the bundled TCC. Started from
Explorer, the program had no console and showed its panic in the box. `breakout` opened its
window alone. Its C warned on all three system compilers, which
[T-0718](T-0718-program-no-console-c-warns-on.md) fixed.

## What it took (as first written)

- **A way to ask for it.** Probably a `[build]` key in `dazzle.toml` (spec §3.1), such as
  `subsystem = "windows"`, the root's counting as `regions` does. Whether it is a key, a
  build flag, or follows `optimize` (many engines keep the console in debug and drop it in
  release) is the user's call, and a change to what `dazzle.toml` accepts is a §21 row.
- **The link, for each compiler.** MSVC and clang-cl: `/SUBSYSTEM:WINDOWS` with
  `/ENTRY:mainCRTStartup`, so the runtime's `main` stays the entry and no `WinMain` is
  needed. GCC and clang for MinGW: `-mwindows`. The bundled TCC: `-Wl,-subsystem=windows`.
  Each checked by building an example and reading the PE header's subsystem.
- **Where output and panics go.** A GUI program has no standard streams: the handles are
  null unless the program was started with them redirected. `println!` must not fail or
  crash (`dz_write_stream` in `crates/dz_c/src/runtime.rs` asks `GetStdHandle`), and a panic's
  message should reach someone: `OutputDebugStringW` for a debugger, a message box, or the
  streams when they exist. Which is a design question for the user.
- **Arguments** need nothing: the runtime splits `GetCommandLineW` itself (T-0537), which a
  GUI program has as well.
- **The examples** that open a window (`examples/` on raylib, SDL, RGFW, sokol) are what it
  is for; `every_example_builds` would build one of them this way.

## Where the code is

| What | Where |
|---|---|
| The key, and its refusals | `crates/dz_project/src/lib.rs` (`BuildConfig::console`) |
| The link, per compiler | `crates/dz/src/cbuild.rs` (`gui`, beside `msvc_link` and the GNU link) |
| `WinMain` | `crates/dz_c/src/lib.rs`, after the `main` it writes |
| A panic's text and its box | `crates/dz_c/src/runtime.rs` (`dz_say`, `dz_show_panic`, `dz_abort`) |
| Tests | `crates/dz/tests/run.rs` (`console_project` and the tests after it) |
| `dazzle.toml`, as specified | `docs/spec/03-projects-modules-and-imports.md` §3.1; §16.5 "A window and no console" |
