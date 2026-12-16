---
id: D-0177
title: Any parameter may be passed by name, name: value
status: decided
---

**Decided by the user, 2026-12-16 (T-0068), r294: spec §7.2, §20.** Revises D-0072, which
passed by name only the parameters after a variadic one, and spelled it `name = value`.

**Any parameter may be passed by name, written `name: value`**, as a struct literal writes a
field: `rl::draw_rectangle(10, 20, width: 50, height: 50, color: RED)`. The user chose `:` over
`=` once the two were set side by side (2026-12-16): one spelling for naming a value, in a
literal and in a call, where about 1,200 literals already wrote `:` and four calls `=`. The
parameters after a variadic one are passed this way still, and only this way.

- **Those passed by position come first, then those passed by name, in any order.** A
  positional argument after a named one is an error, as are a name the function does not
  have and a parameter passed twice, by position and by name or by name twice (`DZ0558`).
- **A parameter with a default may be left out anywhere**, before others given by name; one
  with no default must be passed one way or the other (`DZ0504`). A declaration's defaults
  are still trailing (`DZ0921`): a name skips one, nothing else does.
- **Arguments run in the order they are written**, as a struct literal's fields do (D-0049),
  and are passed in the order of the parameters. A default left out runs after every
  argument given.
- **Through a trait, the trait's names; on the type, the implementation's** (the user's
  call, 2026-12-16). `t.area(scale: 2)` where `t: &T` and `T: Shape`, or `t: &Shape`, names
  the trait's parameter; `sq.area(factor: 1)` on the concrete type names the one its `impl`
  wrote. What the caller can see is what it may name.
- **Names choose among a type's constructors**, as the count and types of the arguments do:
  `Box2(side: 5)` and `Box2(h: 3, w: 4)` pick different ones.
- **A function value, a closure and a C parameter its header leaves unnamed have no names**
  (`DZ0558`). A function value's type lists types only, and the import calls an unnamed C
  parameter `arg0`, `arg1`, … to show it, which is not a name its header gave.
- **A public function's parameter names are part of its interface**: renaming one breaks a
  caller that names it.

Why: a call of many numbers or flags says what each is only where its parameters are named,
`draw_rectangle(10, 20, 50, 50, RED)` against the above, and a long list of defaults could
only be skipped from the end. D-0072 kept one way to pass each argument and said naming could
be widened later without breaking a program; it is, and only `name = value` changes, which
`dz fix` rewrites.
