---
id: D-0195
title: A module says which versions of Dazzle it is for
status: decided
---

**Decided by the user, 2026-12-23: spec §3.1.** Built by T-0936. They raised it while the bindings of
the `dazzle-lang` organisation were being checked: each is a released library, and none could say
which Dazzle it needs.

**`dazzle = "0.5"` in `[module]` is 0.5.0 or any newer one**, and `">=0.5, <0.7"` is a range.
A module read by another version is one error, `DZ0011`, before anything else is said of the program.

- **The end is for a version known to break the module.** Guessed ahead, it would lock out every
  module that still works each time Dazzle is released.
- **What a newer Dazzle does with an older line** is D-0196.
- **Each module's own line counts**, so a library says what it needs and its users need not know.
- **No patch number unless it matters** (the user, the same day): a patch release mostly fixes
  things, so a module that says 0.5.1 for no reason is refused by 0.5.0 for no reason. `dz new` and
  `dz bind` write `"0.5"` in every 0.5.N, and `"0.5.1"` is for a module that uses what 0.5.1 added.
- **It may be left out**, which is any version.
- **No `^`, `~` or `<=`**: before 1.0 what they would mean is not agreed between tools, and `<=0.6`
  reads as if it took 0.6.1.

It is in 0.5.1 because from that release on a key `dazzle.toml` does not have is an error
(T-0848): added later, a library using it could not be read by 0.5.1. 0.5.0 reads past the key.

**How others do it** (read 2026-12-23). Cargo's `rust-version`, Go's `go` line and Zig's
`minimum_zig_version` are a minimum and nothing else; Go refuses a module that asks for a newer one, and
Cargo has a flag to build it anyway. npm's `engines` and Python's `requires-python` take a range, and
Python's packaging guide says to avoid an upper end. So a plain version is a minimum here too, and an
end is there for a break that is known.
