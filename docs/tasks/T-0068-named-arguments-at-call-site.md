---
id: T-0068
title: Named arguments at the call site
milestone: none
status: done
kind: design
area: language
---

**design: named arguments at the call site**, e.g. `DrawRectangle(x: 10, y: 20,
w: 50, h: 50)`. Argument order is a classic model mistake, worst against C APIs taking
six floats in a row. Dazzle has default arguments (§7.2) but no names; names would also
strengthen 18.5's case for leaving overloading out.

**Decided 2026-12-06 (the user):** **named arguments are wanted** (`draw_rect(x: 10, y: 20, w: 50, h: 50)`, and with defaults `window(title: "Game", vsync: true)`). Write the design for the user to review before building anything.

**Built 2026-12-16, r294, D-0177** (revising D-0072): any parameter may be passed by name,
`name: value`, as a struct literal writes a field.

## What the user settled (2026-12-16)

- **`:`, not `=`.** The user was shown both spellings, `:` everywhere and `=` everywhere,
  and chose `:`. `=` would have rewritten some 1,200 struct literals; `:` rewrote the
  handful of calls that named an argument after a variadic parameter, `name = value`
  (D-0072). `name = value` is now a parse error, `DZ0224`, whose fix `dz fix` applies.
- **Through a trait, the trait's names; on the type, the `impl`'s.** The other way, an
  `impl` held to the trait's names, would have refused code that compiles today.

The rest of the design was proposed and built as written: positional first, then named in
any order; a default left out anywhere (a declaration's defaults stay trailing, `DZ0921`);
arguments run as written and are passed as declared, a default left out running after
them; the parameters after a variadic one stay name-only; names choose among constructors;
a function value, a closure and a C parameter its header leaves unnamed have no names; a
`pub` function's parameter names are part of its interface. D-0177 has each with its
reason.

## How it is built

- **The parser** reads `name: value` in an argument list as `ExprKind::Named`: no
  expression begins with an identifier and a `:`. `name = value` is read the same way and
  refused, with the certain fix to `:`.
- **The checker** matches a call that names an argument in `check_named_call`: each
  argument checked against its parameter in the order written, then passed in parameter
  order, a parameter left out between as `DefaultArg`. Where the two orders differ, the
  body records the order they run in, `hir::Body::arg_orders`. Generic inference pairs a
  named argument with its parameter (`paired_args`), overload choice keeps only the
  candidates with every name given (`pick_by_args`), and a method reached on its type takes
  its `impl`'s names (`trait_method_call`). An unnamed C parameter is one the import named
  `arg{k}` in a function with `kills_unknown` (`unnamed_in_c`).
- **The order they run in** is read by `dz_flow`, so a move is checked in that order, by the
  ties check's `call_inner`, which holds each argument from when it runs, and by the C
  backend's `args_in_order`, which evaluates them so.

Found on the way, each its own commit or task: T-0723 (a literal's fields checked for moves
out of the order they run), T-0724 (a default that calls a function, of a function
returning a `String`, was C that did not compile), T-0726 (`f(s.clone(), s)` refused), and
T-0727, open (a clone passed by value is placed in a region the region check refuses).

Not built: completion of parameter names in the editor; T-0725.

## Where the code is

| What | Where |
|---|---|
| Parsing `name: value`, refusing `name = value` | `crates/dz_parse/src/expr.rs`, `parse_call_args` |
| Matching a named call | `crates/dz_check/src/check.rs`, `check_named_call`, `param_arg`, `unnamed_in_c` |
| After a variadic parameter | `crates/dz_check/src/check.rs`, `check_variadic_args`, `named_args` |
| Inference, overloads, an `impl`'s names | `check.rs`: `solve_call` with `paired_args`, `pick_by_args`, `trait_method_call` |
| The order arguments run in | `crates/dz_hir/src/lib.rs`, `Body::arg_orders`; `crates/dz_check/src/build.rs`, `mark_arg_order` |
| Moves checked in that order | `crates/dz_flow/src/lib.rs`, `value`'s `Call` arm; `crates/dz_flow/src/ties/body.rs`, `call_inner` |
| C evaluating in that order | `crates/dz_c/src/lower.rs`, `args_in_order`, `run_order` |
| Formatting, signature help | `crates/dz_fmt/src/lib.rs`; `crates/dz_lsp/src/ide.rs`, `signature_help` |
| Tests | `tests/run/named_arguments`, `tests/flow/named_arguments_*.dz`, `tests/errors/named_argument_*.dz`, the feature matrix's `named_*` rows, `typed.dz`'s `named_anywhere`, `errors.dz`'s `bad_names_anywhere` |
