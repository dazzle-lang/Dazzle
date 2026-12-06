---
id: T-0451
title: The bundled TCC warns a function whose switch returns on every arm might return no value
milestone: M12
status: open
kind: bug
area: codegen
---

Seen building the roguelike's window through the TCC a release ships (T-0138, 2026-12-06):
`dz build examples/roguelike` prints `main.dz:580: warning: function might return no value:
'roguelike__read_action'`, whose body is one `switch` on an enum, every arm a `return`. Clang
and gcc say nothing. Invariant 7 wants the generated C warning-clean; this is the TCC's
warning, and it also names a line past the end of the function (580 in a function that ends
at 551), and, in the program below, line 23 of a file of 19 lines.

```dz
enum Mode {
    Play
    Look
}

fn pick(m: Mode) -> i32 {
    switch m {
        case Play {
            return 1
        }
        case Look {
            return 2
        }
    }
}

fn main() {
    println!("{}", pick(Mode::Look))
}
```

`dz run` of it, with the bundled TCC (`target/release/lib/tcc/tcc` beside a release `dz`):
`main.dz:23: warning: function might return no value: 'tuplefilter__pick'`, then `2`. The C
ends the function with `switch (m) { case 0: { return 1; } break; … default: dz_panic_enum(…);
break; } dz_unreachable();`, and `dz_unreachable` is declared `DZ_NORETURN`, which is
`__attribute__((noreturn))` for TCC too. A plain C file of the same shape draws no warning
from the same TCC, so what differs is in the generated file: the `#line`s, or how the
declaration reaches the function. Start by compiling the generated `build/c/*.c` with the
bundled TCC by hand, with and without `--no-line-directives`.

## Where the code is

| What | Where |
|---|---|
| A `switch` on an enum, its panicking `default` | `crates/dz_c/src/lower.rs`, the end of the switch lowering (`dz_panic_enum`, T-0379) |
| `dz_unreachable`, `DZ_NORETURN`, `DZ_UNREACHABLE` | `crates/dz_c/src/runtime.rs` |
| Where TCC is run, and told where its headers are | `crates/dz/src/toolchain.rs`, `bundled_tcc` and the command beside it |
