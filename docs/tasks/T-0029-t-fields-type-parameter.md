---
id: T-0029
title: `T::fields` of a type parameter
milestone: M10
status: done
kind: deferral
area: checker
where: `dz_check/src/check/field_for.rs`, `dz_hir/src/unroll.rs`, `dz_mono/src/fields.rs`
---

**What is missing.** Iterating a *type parameter's* fields at compile time:

```dz
fn dump<T>(value: &T) {
    #for f in T::fields { … }        // deferred
}
```

**Why it cannot be a macro.** Macros expand **before types exist** (§12.11, D-0074). That is
deliberate — it is what keeps expansion a syntactic operation and keeps macro errors pointing
at the invocation. So a macro cannot ask what `T`'s fields are; it has not been decided yet,
and in a generic function `T` is not one type at all.

§13.4 gives the mechanism that *does* work and is the answer for most of what people want
this for: a **per-field macro takes the declaration itself** and reads the fields from what
was written. `#serializable struct Transform { … }` generates a `Serialize` impl with the
fields written out, specialised and with no runtime lookup. That covers "generate code per
field for types I declare".

**What is genuinely missing**, then, is the other case: per-field code in a function generic
over a `T` the function does not declare. That is **not a macro** — it is a loop unrolled
once per instance, during monomorphization, when `T` is known. §13 already has the runtime
type table for the fully dynamic case (`TypeId`, reading and writing fields by name), so this
sits between the two: compile-time specialisation of code that was written generically.

**Why it matters.** This is what a generic serialiser, a generic editor-inspector or a
generic diff wants — `fn save<T>(v: &T)` that works for any struct without the author of `T`
having to opt in through `#serializable`. For a game that is the asset pipeline and the
debug UI. The workarounds are real, though: opt in with the §13.4 macro per type, or go
through the runtime table and pay the lookup.

**What it would take.** A `#for` over `T::fields` that `dz_mono` expands per instance, which
means a compile-time loop surviving into monomorphization rather than being resolved in the
checker — a new kind of deferred construct in HIR, and a decision about how far it can go
(a field's *type* is then known per instance, so the body can call type-specific methods,
which means the body is type-checked per instance and diagnostics have to point at the
written source, not the unrolling — spec principle 4 and invariant 5).

That is a large change, and worth weighing against simply making §13.4's declaration macro
the documented answer and saying so in §13.4 rather than leaving the deferral open-ended.
The user's call which.

**Decided 2026-12-06 (the user):** **build `#for` over `Self::fields`** (and `T::fields`), unrolled per instance at compile time, each copy type-checked, errors pointing at the loop as written. Its main use is a trait's **default method** that walks the fields of whatever implements it, which replaces derive: `impl Serialize for User {}` takes the default, as `impl Format for User {}` would if `Format` gains one (`Clone` needs nothing: it is already worked out from the fields, §6.3). **Measure it on serialization** against a hand-written `impl` and the `#serializable` macro; it should match the hand-written one. `#` keeps meaning "the compiler does this at compile time" (§12.8): `#for` is not a macro, it runs after types exist. Not to grow into compile-time function evaluation (`const fn`, a `pure` mark) without the user: noted as where such a mark would earn its place.

**Done 2026-12-23, r368, spec §13.6.** `#for f: Bound in T::fields { … }` works in a trait's default
method, a generic function and a type's own methods, reading and writing. The spellings and the
edges are D-0197, which the user confirmed as built. The one that narrows what
they said on 2026-12-06 is its first: the block is checked once against the loop's bound, and each
copy only for what an instance can answer, where they said "each copy type-checked".

## Where the code is

| Piece | Location |
|---|---|
| The statement | `crates/dz_ast/src/lib.rs`, `FieldForStmt`; `crates/dz_parse/src/stmt.rs`, `parse_field_for`, `parse_type_fields` |
| Names and scope | `crates/dz_resolve/src/walk.rs`, the `FieldFor` arm |
| The block checked once: `x[f]`, `f.name()`, `f::Type` | `crates/dz_check/src/check/field_for.rs` |
| Which types have fields to go over | `crates/dz_check/src/lib.rs`, `TypeTable::fields_not_walked` |
| In the tree until an instance: `Fields`, `FieldIndex`, `FieldName` | `crates/dz_hir/src/lib.rs`; `ty::Param::field` |
| The copies, and which node each was made from | `crates/dz_hir/src/unroll.rs`, `unroll`, `Copies` |
| The errors of an instance: bound, visibility | `crates/dz_mono/src/fields.rs`; `visit_whole` in `lib.rs` |
| `x[f]` as a place: any field | `crates/dz_flow/src/ties.rs`, `Index::Walked` |
| Where a copy's values are placed | `crates/dz_flow/src/placement.rs`, `BodyPlacement::with_copies` |
| No owner arena in a struct gone over | `crates/dz_flow/src/arenas.rs` |
| The C reads the copies | `crates/dz_c/src/lib.rs`, `lower`; `Hir::with` |
| The editor | `crates/dz_lsp/src/ide.rs`, `Ref::LoopField`, `loop_field` |
| Tests | `tests/run/field_for`, `field_for_shapes`; `tests/errors/field_for_*`; `tests/flow/field_for_*`; `tests/workspace/typed/src/field_loops.dz`; the feature matrix's `field_for` rows |

## Left out

None is needed for a trait's default to replace a derive, and each can be added later:

- a field's **tag** (`json:"hp"`), its index, and the number of fields. A tag is the first a real
  serializer will want: until then, one that renames a field reads the run-time table (§13.2);
- `#for` over `f::Type::fields`, a union's or an enum's variants, a tuple's parts;
- a `#for` outside a function, and one written in a macro's `expand`, where it is the macro's own;
- a label on a `#for`, and `break` or `continue` of one;
- one instance's moves, ties and placement worked out from its own fields: they are the generic
  body's, as everywhere (§8.1).

## Measured: serialization, three ways

**It costs what the hand-written `impl` costs.** One trait with a binary and a JSON writer, over a unit of
eight fields (numbers, a `bool`, a `String`, a `List<i32>` and a transform of three vectors), 64 of them,
114 bytes each in binary and 223 in JSON; `dz run --release`, clang, Windows, 25 passes of each in turn.
The time is for one unit:

| Written as | binary, fastest | median | JSON, fastest | median |
|---|---|---|---|---|
| an `impl` written by hand | 118 ns | 122 ns | 1.84 us | 1.86 us |
| `#serializable`, a macro as §13.4's | 118 ns | 121 ns | 1.83 us | 1.86 us |
| `impl Save for Unit {}`, `#for` in the default | 119 ns | 122 ns | 1.84 us | 1.86 us |

The three are within 1% of each other, which is this machine's noise. The C says why: it is the same
calls in the same order, and the `#for` only adds
braces round each field's lines, whose line numbers are the loop's. Compiled by clang at `-O2`
the three functions of a type come to the same number of instructions, 34 for a vector's binary writer, 77 for a
transform's, 7,338 for the unit's JSON. The one difference is where a default an `impl` takes is written, for
this as for any default: with the instances, in `<module>.inst.c`, so a build with no link-time
optimisation does not inline one into its caller's file. `--release` has it.
`a_field_loop_costs_what_the_lines_by_hand_do` (`crates/dz/tests/run.rs`) holds the C to the hand-written
one's.

Nothing without a `#for` changed: `tools/bench_ab.py` finds the same C for all sixteen bench programs, so
none was timed. Measured on Windows only.

Bugs older than this were met on the way, the first two writing the macro's side, and left as they are:

- a `decl` macro whose expansion has two `impl` blocks for one struct is refused, `DZ0533`, each method
  looked for in the other's trait: both blocks have the invocation's span;
- `#expr_text($f.name)` of a field that owns memory is `DZ0402`: the expression is checked as if it were
  moved, though only its text is wanted. §13.4's own example has it as soon as a field is a `String`;
- `a.cmp(a)` of a reference to a number, in a generic function, is C that gcc warns of,
  `-Wtautological-compare`: the generated C is meant to be warning-clean (seen with
  `fn h<T: Ord>(a: &T) -> bool { return a.cmp(a) == Ordering::Equal }`).
