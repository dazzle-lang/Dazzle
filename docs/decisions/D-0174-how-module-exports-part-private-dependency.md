---
id: D-0174
title: How a module exports part of a private dependency
status: decided
---

**Decided 2026-12-15, the user's call (T-0679, T-0680).** A module exports chosen
declarations of a private dependency with `export = […]` on that dependency in its
`dazzle.toml`. Spec §3.2, "Exporting part of a dependency".

**Why it came up.** A binding for raylib (D-0173) needs raylib's types in its `pub`
signatures, and a private dependency's types may not be there (`DZ0311`, D-0058). The only
way out was `pub = true`, which hands dependents the whole library, so they could call it
around the binding. The user: "we should be able to export types, and other things from inner
libs, Rust can do that", and "on dazzle.toml, on the lib properties".

**Options weighed.** `pub import native::{ Color }` in a source file, as Rust's `pub use` is,
and the list in the manifest, beside where the dependency is declared, as `pub = true` is.
The user chose the manifest.

**The rules.**

1. **`export = ["Color", "DrawText"]` names `pub` declarations of the dependency**: types,
   functions, constants, statics. A dependent reaches each as `module::Name`, as if the
   module declared it, and nothing else of the dependency.
2. **A name the dependency does not have** is `DZ0301` on the entry. **A name the module
   already has**, its own or one another dependency exports, is `DZ0302` on the entry.
3. **It is the same declaration**, not a copy: one type, so values pass between the
   dependency's functions and the module's.
4. **An exported type may be in the module's `pub` signatures** (no `DZ0311`), and `DZ0311`'s
   help offers `export` first.
5. **Exported names are the module's names**: seen bare in its own files, reached through
   `open`, `[names]` and `via` like its declarations, and exported again by a module that
   depends on it.

6. **A name in a C++ namespace is exported by its path** (the user's call, 2026-12-15,
   for Jolt's binding, T-0688): `export = ["JPH::EMotionType"]`, reached as
   `jolt::JPH::EMotionType`, the user's choice over the last segment alone, `jolt::EMotionType`
   ("makes more sense"): two namespaces' same names stay apart, and the path reads as the
   library's documentation writes it. The module's `JPH` holds only what was exported
   through it.

Renaming on export, `"Rectangle as Rect"`, was not asked for and is not part of it.
