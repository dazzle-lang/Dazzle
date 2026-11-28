---
id: T-0282
title: "A query keyed by type: one Query<ref ..A> over a pack, in a library"
milestone: M19
status: open
kind: design
area: concurrency
---

**Where it stands (2026-11-28).** §22.8's language pieces are built: `ref A` and `A::Target`,
and `tie @[T]` with keyed steps `@[X]` and `[X]`, so two types' parts of one value are apart
to the ties check, `self@[A::Target]` keyed by what each call chose. `std`'s `TypeMap` has
`tie @[T] = m_entries[T]@value` and `get<T>`, `get_mut<T>` in `self@[T]`, and two types' parts
of one map can be written by two calls of a `parallel` block (`tests/run/keyed_parts`), the
same type's twice cannot (`tests/errors/parallel_one_type_part_twice.dz`). Two calls can also
read one type's part while each writes its own (`tests/run/shared_reads`). The query itself is
not built.

**What the user chose (2026-11-28).**

- The ECS is an example of what the language can do and does not belong in `std`.
- One query over a pack, `..A`, never `Query2`, `Query3`.
- Spelled `world.query<&Position, &mut Velocity>()`, as §22.8 and D-0096 write it. A bare
  `Position` or `mut Velocity` was considered and dropped.
- `Read<T>`/`Write<T>` wrappers are not what a system or a caller writes. A library may use
  them inside.

**The design proposed for it** (a sketch, never compiled):

```dz
view struct Query<ref ..A: Access> {
    pools: (..A::Pool)            // a Read<T> holding `&`, or a Write<T> holding `&mut`
    row:   usize = 0
}

impl<ref ..A: Access> Iterate for Query<..A> {
    type Item = (Key<Entity>, ..A)
}

pub fn query<ref ..A: Access>(&mut self) -> Query<..A> in self@[..A::Target] {
    return Query<..A>{ pools: (..A::open(self)) }
}

impl<T> Access for &T     { type Pool = Read<T>  … }
impl<T> Access for &mut T { type Pool = Write<T> … }
```

No raw pointer and no `unsafe`, so §22.2 needs no change: a `&` field only reads.

**Language changes it needs, not yet approved.**

1. `ref ..A`, a pack of `ref` parameters. It does not parse.
2. A trait implemented for `&T` and `&mut T` (DZ0539 today), which D-0096 was designed to
   avoid. It could be limited to traits with no `self` receiver (associated types and
   functions such as `A::open`), so method calls on a reference never have two places to
   look.
3. Repeating over types alone: `(..A::open(self))` with no tuple of values (§8.7 repeats only
   over a pack's tuple), and a tie once per type, `self@[..A::Target]` (DZ0902).

**Compiler work, no language change.**

- `..P::Item` is DZ0902 ("names no pack"), though §8.7 says `..R` takes any `R` naming the pack.
- `record_parallel` counts a view struct passed by value as written whole unless it is `Share`,
  so a query passed to a call writes every component (DZ0424). It has to read each part's
  access off the `&` and `&mut` fields inside, which also replaces §22.8's last paragraph
  ("type arguments are its access").

**Already works:** a view struct over `(..P)`; repeating a call over that field inside the
struct's own methods (`all(..pools.has(row))`, not through `q.pools`); explicit type arguments.

**Then:** `examples/ecs` on a `TypeMap` world, its systems in a `parallel` block (M19's proof).

## Where the code is

| Piece | Location |
|---|---|
| `ref A`, `A::Target` | `GenericParam::is_ref` (`dz_ast`), `parse_generics` (`dz_parse`); `ty::Param::reference` and `assignable` (`dz_hir`); `Reference` in `crates/dz_project/src/std/core/reference.dz`; `reference_trait`, `param_bounds`, `project` in `crates/dz_check/src/lib.rs`; the refusal in `check_bounds` (`check.rs`) |
| `tie @[T]` and keyed steps | `TieName::Keyed`, `TieStep::Keyed` (`dz_ast`); `parse_tie_path`, `parse_tie_decl` (`dz_parse`); `StructSig::keyed_tie`, `TieSig::key`, `FnSig::tie_keys`, `tie_keys` (`dz_check/src/lib.rs`); `Step::KeyedTie`, `Step::KeyedElements`, `Key`, `Walker::key_at`, `export_keyed_path` (`dz_check/src/ties.rs`); `Index::Type`, `keyed_element`, `keyed_tie_steps` (`dz_flow/src/ties.rs`); `substitute_signature` (`dz_flow/src/ties/body.rs`) |
| `TypeMap` keyed | `crates/dz_project/src/std/collections/type_map.dz` |
| What a parallel call writes | `record_parallel` in `crates/dz_flow/src/ties/body.rs` |
| Reads shared under a covering tie | `Step::Part` and `canonicalize_with` in `crates/dz_flow/src/ties.rs`; `tests/run/shared_reads` |
| The proof to come | `examples/ecs` |
