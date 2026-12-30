---
id: D-0210
title: What a program's main may be, and what its failure does
status: decided
revised: r538 (D-0282)
---

`fn main() !-> void` passed `dz check` and failed in the C compiler (GAME-01, T-1000), and the spec said
nothing of `main`'s form. **Revised by D-0282 (2026-12-30): there is no `main`.** What was built:

1. `fn main()` and `fn main() !-> void`, and nothing else. A `main` with arguments, a result or type
   parameters is refused (`DZ0546`). Refusing can be lifted later without breaking a program.
2. A `main` that fails writes `error: <message>` and `  at file:line:col`, where the error was made, to
   standard error, drops what it holds and the statics, and exits with 1. A panic writes the same two
   lines and aborts, so a script can tell the two apart by the exit code.
3. A library's `main` cannot fail. Its init is a C function that returns nothing, and it threw the error
   away.

**Open:**

- **`fn main() -> i32`**, the exit code as the result, as C has it. `Process::exit(code)` gives one today,
  but it ends the program without dropping anything. The other way is an error's own `code` as the exit
  code. Suggested: leave both out until a program needs one.
- **A library whose setup can fail.** The init could return a `bool` or the message. Suggested: with the
  first library that needs it, since it changes the C signature of every init.
