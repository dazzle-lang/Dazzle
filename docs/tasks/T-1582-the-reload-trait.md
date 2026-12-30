---
id: T-1582
title: "`Reload`: what a type does after its program's code was swapped"
milestone: M13
status: done
kind: feature
area: language
filed: 2026-12-30
---

The third part of D-0282, agreed with the user on 2026-12-30: `impl Reload for Device { fn reload(&mut self) { … } }`, run after a swap and before the next tick, for the state's
fields top to bottom, a list's items first to last, and then for their owner; `drop` is the reverse. Most types need none, as what a C library holds stays.

Built 2026-12-30 (r540). What was decided on the way, each open to change: the statics' go before the state's, which may use them; `reload` is called by no name and says no `kills` and no
`#[main_thread]`; and it ends nothing that a static holds, as a `drop` does not, nor what an `Rc` shares where its value may be, since it is run from there.

Left as they are: an `Rc<Plain>` of a type that inherits `Plain` with nothing `virtual` runs `Plain`'s alone; a container of a program's own on raw pointers implements `Reload` itself; and what
a `reload` calls through a type parameter's method is not followed for `DZ0940`.

## Where the code is

| Piece | Where |
|---|---|
| The trait, and what `List`, `Deque`, `HashMap`, `Box`, `Rc` and `Mutex` do for what they hold | `crates/dz_project/src/std/core/reload.dz` |
| Which types have anything to reload, in a `dz dev` build alone (`BuildOptions::hot`) | `crates/dz_check/src/reload.rs` |
| A `reload` that ends what an `Rc` shares, `DZ0940` | `crates/dz_flow/src/reload.rs` |
| The C that walks a type, and each table's `dz_reload` | `crates/dz_c/src/reload.rs`, `poly.rs` |
| When it runs, and an `Rc` met once | `dz_hot_main` and `dz_native_reload_first` in `crates/dz_c/src/runtime/hot.c`; `dz_on_reload` in `hot.rs` |
