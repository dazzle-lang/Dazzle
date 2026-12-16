---
id: T-0733
title: A String passed as a &cstr checks clean and then fails to build: the C backend does not build it yet
milestone: M22
status: done
kind: bug
area: codegen
---

**Reported by the user, 2026-12-16**: passing a `String` to a C function that takes a
`&cstr` shows no error in the editor (`dz check` and the language server accept it), but
building it fails, saying it is not built yet. That is `DZ0801`, the C backend's "the C
backend does not build this yet" (`crates/dz_c/src/lib.rs`, `Emitted::unsupported`), which
only a construct the checker accepts and `dz_c` has no lowering for can reach. A program the
checker accepts must build, or be refused by the checker with its own code (invariant 5:
errors point at user code); an editor that shows nothing and a build that fails is the
worst of both.

**Not reproduced yet.** The exact program was not given. Each of these checks clean and
builds and runs on `master` at ac2aec2e, through `tests/run/cinterop`'s `mini` library,
whose `mini_length(const char *s)` Dazzle reads as taking a `^cstr`:

- a `String` local, a `&String`, a `String` field, a `format!` result and a string literal
  given to `mini::mini_length`;
- a function of the program's own taking `s: &cstr` (`#[main_thread]`, since it calls
  `mini`), given a `String`, a `&String` or a literal, which passes it on to C.

So the failing shape is something else. Likely candidates to try: a binding's function
whose Dazzle signature takes `&cstr` (`dazzle-lang/raylib`, or one `dz bind` generated,
T-0679), a `(&cstr)?` parameter, a `&cstr` struct field or a constructor taking one, a
default argument of type `&cstr`, a method call, a call through a function value or a
`fn` type with a `&cstr` parameter, a variadic C function, or a `String` that is the result
of a call. **First, ask the user for the program**, or the call and the binding it came
from, and the full `DZ0801` message, which names the construct (`{u}: the C backend does not
build this yet`).

Also check the editor was running a current `dz`: that day the user's VS Code was pinned by
`dazzle.server.path` to a `target/release/dz.exe` from 2026-12-14, two days behind
`master`. If the build that failed was from that `dz` too, the bug may already be gone;
if only the editor's was old, the check side may refuse it now.

Done when the program builds and runs, or the checker refuses it with a code of its own
and a help, and a `tests/run/` program (or a `tests/errors/` case) holds it.

## Done (2026-12-16)

The user added that it was raylib's shader loading given a `String`. Every shape of that
was tried at 649c64de, through the raylib binding (`Shader::load`,
`load_vertex`, `load_fragment`, the `*_from_memory` ones, `gl_load_shader_program`,
`gl_load_shader`, `get_location`), through raylib's header imported directly
(`LoadShader(vs, null)`), and through `mini`: a `String` local, `&String`, `format!`, a
`Path`, a call's result, named arguments, a constructor, a method, a trait method, a
generic, a closure, `defer`, a field default, a `!->` function, every build mode and `--target
web`. Each builds and runs, or is refused by the checker with its own code (a `String` given
to a `(&cstr)?` or a `const &cstr` is `DZ0501`). No `DZ0801` was reached. The editor that day
ran a `dz` from 2026-12-14, which cannot read today's raylib binding at all, so what it said
was not what a build said.

One shape did check clean and fail to build, as the user saw: a text default on a `&cstr`
parameter, `fn load(vs: &cstr, fs: &cstr = "")`, or on a `(&cstr)?`, `= "abc"`. A wrapper
of the user's own over `Shader::load` written that way fails whatever it is given.
`default_arg` wrote every text literal as a `dz_str`, so the C compiler refused the call
(`expected 'const char *' but argument is of type 'dz_str'`). It now writes a C string's, and
an optional C string's, as the bare literal, as a written argument is.

`tests/run/cinterop`: `lengths(a: &cstr, b: &cstr = "four")` and `maybe(a: (&cstr)? =
"three")` called with the default left out and given, debug and release under clang and
gcc. If the user meets the failure again, its `DZ0801` text names the construct.

Found on the way and filed: T-0738, a `String` moved into the result after a C call read it
refused as `DZ0421`.

## Where the code is

| What | Where |
|---|---|
| `DZ0801`, what the C backend does not build | `crates/dz_c/src/lib.rs` (`unsupported`, the message at "the C backend does not build this yet") |
| Each construct the lowering gives up on | `crates/dz_c/src/lower.rs` (`fn unsupported` and its callers) |
| A `&cstr` read as text, `dz_cstr_as_str` | `crates/dz_c/src/lower.rs` |
| `String` and `Path` as a `&cstr` (`ImplicitAs<&cstr>`) | `crates/dz_project/src/std/` (`Path`'s `impl ImplicitAs<&cstr>`) |
| A C library to reproduce it with | `tests/run/cinterop` (`vendor/mini/include/mini.h`, `mini_length`) |
| A default argument's C | `crates/dz_c/src/lower.rs`, `default_arg` |
