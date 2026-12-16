---
id: T-0714
title: dz bind run again re-adds what a binding leaves out on purpose, and a library type it names in lowercase
milestone: none
status: done
kind: bug
area: interop
---

Found checking T-0709 on raylib's binding 0.3.3 (2026-12-16). `dz bind native` run again on
the finished binding writes five functions and one struct to `src/added.dz`, none of which
the header added:

- **What the review left out on purpose**: `rlglInit` and `rlglClose`, which `InitWindow` and
  `CloseWindow` call and which would free the default shader's table twice;
  `rlLoadExtensions`, which replaces every GL function pointer with what a program passes;
  `rlEnableStatePointer` and `rlDisableStatePointer`, OpenGL 1.1's client arrays. A binding
  finds a function by the doc line `/// The library's `X`: `…`.` over a `fn`, and has no way
  to say "not bound, and why", so each run adds them again for a person to delete again.
- **`rlDrawCall`**, which `src/gl.dz` uses as `native::rlDrawCall`: `read_have` counts a
  `native::Name` as known only when it starts with a capital letter, as raylib's do, and
  rlgl's types start with `rl`.

**What to do.** A line a binding writes for what it leaves out, which `read_have` reads as
known: the draft already writes `// Not bound: `vlog`, `set_log`, which take a `va_list`.`
for what Dazzle cannot make, so the same form, `// Not bound: `rlglInit`, …: why`, read back,
would serve, the draft and the review spelling it alike (spec §15's "Run again, as the
library changes, it keeps what a person wrote"). And any `native::name` is a name the
binding knows, whatever its case. Then raylib's `src/gl.dz` says its five, and a rerun on
the binding adds nothing; `a_binding_follows_its_header` gets a case of each.

**Done** (2026-12-16). `read_have` reads a `// Not bound:` comment's names back, the
draft's for a `va_list` and a review's own, ``// Not bound: `rlglInit`, `rlglClose`: why.``,
a list that may run on to the next comment line, and counts them as known: a rerun adds none
of them, nor lists the draft's again. A `native::name` is known whatever its case.
`rlDrawCall` was not reached that way, as this task said: `gl.dz` reads it through a field
and copies it into its own `GlDrawCall`. The draft's `/// The library's `X`.` over a struct
now marks it known too, which `GlDrawCall` carries.

Running it on raylib's binding showed two more things a rerun got wrong, both fixed here.
`SetTraceLogCallback`, which raylib's binding calls through its shim, was marked gone, since
T-0709 the import leaves it out for its callback's `va_list`: a function the import skipped
is still the library's. And raygui's style functions write a call in prose, ``/// The
library's `GuiSetStyle(DEFAULT, property, value)`.``, which was taken for a C name, so all 34
were marked gone: a recorded name is an identifier now. Run again, raylib's binding and
raygui's change in nothing. raylib's `src/gl.dz` says its five in the `Not bound` form, and
`a_binding_follows_its_header` has a case of each; spec §15.2 says the form.

## Where the code is

| What | Where |
|---|---|
| What a binding already has, read back | `crates/dz/src/bind.rs`, `read_have` and `library_line` |
| The `Not bound` line the draft writes | `crates/dz/src/bind.rs`, near `"\n// Not bound: {}, which take{} a \`va_list\`"` |
| The test of a rerun | `crates/dz/tests/run.rs`, `a_binding_follows_its_header` |
| raylib's five | `../raylib/src/gl.dz`, its header comment and `README.md`'s rlgl bullet |
| A `Not bound` comment read back | `crates/dz/src/bind.rs`, `not_bound`, called from `read_have` |
| What the import skipped, not gone | `crates/dz/src/bind.rs`, `Gen::skipped`, read in `again` |
| A struct known by its doc line, and a recorded name that is a name | `crates/dz/src/bind.rs`, `is_type_line`; `library_line` |
