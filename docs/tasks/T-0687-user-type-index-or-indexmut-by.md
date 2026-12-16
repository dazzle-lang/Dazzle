---
id: T-0687
title: "A user type's Index or IndexMut by a non-integer is refused: \"an index must be an integer\""
milestone: none
status: done
kind: bug
area: checker
---

Valid code refused, found by the roguelike (T-0138) giving its `Grid<T>` an `Index<Point>`,
so a flood could write `steps[p]` for `steps.get(p)`. §11.2 declares `Index<I>` and
`IndexMut<I>` over any index type, and says `b[i]` on a user type calls `index`, or
`index_mut` where `b` is writable; nothing there limits `I` to the integers. The
implementations check, and every use is `DZ0501`:

```dz
struct Cell {
    pub x: i32 = 0
    pub y: i32 = 0
}

struct Board {
    m_cells: List<i32>

    pub Board() {
        for _ in 0..9 {
            m_cells.push(0)
        }
    }
}

impl Index<Cell> for Board {
    type Output = i32
    fn index(&self, c: Cell, loc: SourceLocation = #location) -> &i32 in self@* {
        return &m_cells[(c.y * 3 + c.x) as usize]
    }
}

impl IndexMut<Cell> for Board {
    type Output = i32
    fn index_mut(&mut self, c: Cell, loc: SourceLocation = #location) -> &mut i32 in self@* {
        return &mut m_cells[(c.y * 3 + c.x) as usize]
    }
}

fn main() {
    let mut b = Board()
    let c = Cell{ x: 1, y: 2 }
    b[c] = 5               // error[DZ0501]: an index must be an integer, found `Cell`
    println!("{}", b[c])   // the same; should print 5
}
```

The checker types the index first and refuses anything that is not an integer before it
looks for the base's `Index`; the code above it already reads the type a user type's
`Index` takes (`assign_operands("Index", …)`), and uses it only to type an integer literal.
The fix: where the base is a user type with an `Index`/`IndexMut` implementation, type the
index against the implementations' argument types and pick the one that matches, as an
operator's right-hand side picks its `impl` (§11.2, "One operator, several right-hand
types"); the integer rule is for arrays, slices and integer-indexed implementations. A test
in `tests/run` (a grid by a cell, read and written) and a `typed/` case, with the
`typeerrors/` case of an index type no implementation takes.

The game indexes its `Grid` by a cell's place in row-by-row order, an `Index<usize>`,
where it has the place already, and by `get` and `set` with a `Point` elsewhere
(`examples/roguelike/game/src/grid.dz`, naming this task).

**Done** (2026-12-16). The integer rule ran before the base's `Index` was looked for. Where
the base is a user type with `Index` or `IndexMut` implementations, it is skipped now, and
`operator_call` picks the implementation the index's type matches, as for any operator, so
an index no implementation takes is `DZ0501` against the type it takes (``expected `Lot`,
found `bool` ``). Arrays, slices, pointers and the containers' `usize` keep the integer
rule. `tests/run/index_by_value` reads and writes a board by a cell, `+=` included;
`typed/` has `plots_indexed`, `typeerrors/` an index of a type no implementation takes.
The roguelike's `Grid` keeps its `Index<usize>` and `get`/`set` by a `Point`; its comment no
longer names this task.

## Where the code is

| Piece | Location |
|---|---|
| The refusal: `an index must be an integer` after `self.expr(index, Some(&want))` | `crates/dz_check/src/check.rs`, `ExprKind::Index` in the expression checker |
| Where a user type's `Index` argument types are read | the same arm, `assign_operands("Index", "index", …)` |
| The traits | `crates/dz_project/src/std/core/ops.dz`, `Index` and `IndexMut` |
| Whether the integer rule applies: `by_impl` | the same arm, before `self.expr(index, Some(&want))` |
