---
id: T-0733
title: A String passed as a &cstr checks clean and then fails to build: the C backend does not build it yet
milestone: M22
status: open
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

## Where the code is

| What | Where |
|---|---|
| `DZ0801`, what the C backend does not build | `crates/dz_c/src/lib.rs` (`unsupported`, the message at "the C backend does not build this yet") |
| Each construct the lowering gives up on | `crates/dz_c/src/lower.rs` (`fn unsupported` and its callers) |
| A `&cstr` read as text, `dz_cstr_as_str` | `crates/dz_c/src/lower.rs` |
| `String` and `Path` as a `&cstr` (`ImplicitAs<&cstr>`) | `crates/dz_project/src/std/` (`Path`'s `impl ImplicitAs<&cstr>`) |
| A C library to reproduce it with | `tests/run/cinterop` (`vendor/mini/include/mini.h`, `mini_length`) |
