---
id: T-1438
title: An index_mut that writes a field runs in every pass of a parallel for
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-27
---

Found 2026-12-27 by the new reference checker (T-1436); accepted by `dz check` until then. `index_mut` is chosen wherever the list may be written, so each pass runs it, and this one writes a field of what every pass shares. It should print
100000: four runs printed 65930, 31145, 30180 and 45467.

```dz
struct Grid {
    pub cells: [4]i32
    pub hits:  i32
}

impl Index<usize> for Grid {
    type Output = i32
    fn index(&self, i: usize, loc: SourceLocation = #location) -> &i32 in self@* {
        return &self.cells[i]
    }
}

impl IndexMut<usize> for Grid {
    type Output = i32
    fn index_mut(&mut self, i: usize, loc: SourceLocation = #location) -> &mut i32 in self@* {
        self.hits += 1
        return &mut self.cells[i]
    }
}

fn main() {
    let mut g = Grid{ cells: [1, 2, 3, 4], hits: 0 }
    let mut xs = List<i32>()
    xs.resize(100000)
    parallel for &mut x in xs {
        x += g[0]
    }
    println!("{}", g.hits)
}

```

Fixed by T-1436, whose check asks the body of `index_mut` what it writes: `DZ0430`. `tests/errors/index_mut_that_counts_in_a_pass.dz`, and beside it one that only finds the element, which is right:
`tests/flow/index_mut_that_only_finds_in_a_pass.dz`.
