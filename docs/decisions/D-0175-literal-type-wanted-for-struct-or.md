---
id: D-0175
title: "A literal of the type wanted: .{…} for a struct or a set of flags, .NAME for a type's constant, and #[flags] enums"
status: decided
---

Raised writing raylib's binding with C enums as parameter types (2026-12-15). D-0024 lets a
variant be written `.KEY_LEFT` wherever its enum is wanted; the user wants the same for
structs, constants, and sets of flags, so that no path is needed where the compiler already
knows the type. Settled by the user, 2026-12-15.

**A struct literal may leave its type out where one is wanted**: `.{ x: 10, y: 20 }`, or
positionally `.{10, 20}`, as in `rl::draw_circle_v(.{10, 20}, 8, .MAROON)`. The rule is
D-0024's: where nothing says which type, `let p = .{1, 2}`, it is `DZ0521`. The dot is needed
because a bare `{` starts a block.

**`.NAME` is a constant of the type wanted**, as it is a variant of the enum wanted: `.MAROON`
where a `Color` is wanted is `Color::MAROON`. An enum has no constants of its own (no `impl
Enum`, §7.4), so `.X` never means two things. raylib's colours become associated constants,
`rl::Color::MAROON`.

**`#[flags]` on an enum makes its values any combination of its variants**, as C's flag
enums are:

```dz
#[flags]
pub enum ConfigFlags : u32 {
    FLAG_VSYNC_HINT = 0x40
    FLAG_WINDOW_RESIZABLE = 0x4
}

rl::set_config_flags(.FLAG_VSYNC_HINT)                              // one, as it is
rl::set_config_flags(.{ .FLAG_VSYNC_HINT, .FLAG_WINDOW_RESIZABLE }) // several
if flags.has(.FLAG_VSYNC_HINT) { … }
```

- Each variant is zero or a single bit, checked where the enum is declared.
- `.{ .A, .B }` is the combination where the flags enum is wanted, the same literal of the
  type wanted as a struct's; `.{}` is none of them. Its members are values of the enum, `.A`
  or a local holding one: the inner dots stay (a bare name would need a rule for a local of
  the same name, and the user kept the dots).
- `f.has(e)` is whether every flag of `e` is in `f`; `f.insert(e)` and `f.remove(e)` change
  `f`. `==` compares whole values.
- There is no `switch` over one, since a combination matches no arm, and no `name()`,
  `from_value` or `from_name`, which are about one variant.
- A number of its backing type converts to one with `as`, any bits, as C's results need; one
  converts to its backing type as any enum does.

**Weighed and not taken:**

- *Any enum whose values are bits is a flags enum.* Dazzle numbers variants 0, 1, 2 by
  default, which are all zero or single bits, so `Direction { Up, Down, Left }` would become
  one by accident, and adding a variant would turn it back.
- *Any enum may hold a combination.* Every enum would lose its closed `switch` and the
  guarantee that a value is one variant.
- *A `std` set type over a closed enum, `Flags<E>`*, Odin's `bit_set[E]`: one flag would be
  written `.{ .A }`, and a flag and its set would be two types.
- *A keyword*: `flags` as a keyword would stop it being a name, and it is one of the most
  common parameter names; `flags enum` as a keyword only there works, but the change is to
  one enum's values, the size of `#[raw]` on a union (§7.5), not of `view`.
- *`|` on flags*: `|` takes integers alone and is not overloaded (§11.2), and an operator
  gives its operands no wanted type for `.A` to be read from.
