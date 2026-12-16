---
id: T-0690
title: An indexed element of a type with Eq cannot be compared with a value of it (DZ0514)
milestone: none
status: done
kind: bug
area: checker
---

Valid code refused, found by the roguelike's tests (T-0138): `cells[0] == Point{ x: 2, y: 3
}` on a `List<Point>`. An element read by index compares with a value when it is a number,
and not when it is a struct with `Eq`:

```dz
struct Cell {
    pub x: i32 = 0
}

impl Eq for Cell {
    fn eq(&self, rhs: &Cell) -> bool {
        return x == rhs.x
    }
}

fn main() {
    let mut ns = List<i32>()
    ns.push(3)
    let mut cells = List<Cell>()
    cells.push(Cell{ x: 1 })
    let fixed = cells.clone()
    println!("{}", ns[0] == 3)                // fine: true
    println!("{}", fixed[0] == Cell{ x: 1 })  // DZ0514: cannot compare `&Cell` with `Cell`
    println!("{}", cells[0] == Cell{ x: 1 })  // DZ0514: cannot compare `&mut Cell` with `Cell`
    let first = cells[0]
    println!("{}", first == Cell{ x: 1 })     // fine: true
}
```

§11.2's "Indexing" reads `xs[i]` as the element: `let was = xs[i]` takes its value, and an
`if` arm whose value is such a read is the element's value. Comparing it is the same read,
and `==` takes both sides by reference anyway (`Eq::eq(&self, rhs: &Self)`), so nothing is
copied or moved. T-0079 made a comparison read through a reference on each side for the
primitive types only; an indexed element of a user type is still typed as the reference
`index` or `index_mut` returns, so it meets a value of its own type as a mismatch, with a
help about binding by value that does not apply to an index.

The fix: a comparison of an index expression reads the element, whatever its type, as
`let` does, so `xs[i] == v` calls `eq(&xs[i], &v)`; `typed/` gains the two refused lines
above, and `typeerrors/` keeps `&Cell == Cell` written with an explicit `&`.

The game's test binds the element first, `let first = cells[0]`, with a comment naming
this task (`examples/roguelike/game/src/grid_test.dz`).

**Done** (2026-12-16). A comparison whose side is an index expression, typed as the
reference `index` or `index_mut` lends, and whose other side is a value of the element's
type, reads the element there: the checker puts a `Deref` over it, so `xs[i] == v` is
`eq(&xs[i], &v)`, on either side, from a writable list and a read-only one. Only an index
expression is read so; `&xs[i] == v`, a reference written as one, is still `DZ0514`, which
`typeerrors/` holds. `tests/run/element_eq` runs it, a `String` element included, which the
comparison only reads; `typed/` has `rooks_compared`. The roguelike's test compares
`cells[0]` directly now.

## Where the code is

| Piece | Location |
|---|---|
| The refusal, `cannot compare` | `crates/dz_check/src/check.rs`, the binary comparison operators (`DZ0514`) |
| T-0079's peeling of a reference off a primitive operand | the same place |
| How an index is typed, `&Output` from `index` / `&mut Output` from `index_mut` | `crates/dz_check/src/check.rs`, `ExprKind::Index` |
| The element read, a `Deref` over an index operand | `crates/dz_check/src/check.rs`, the `element` closure before `want_from_operand` in the comparison operators |
