//! A* path-finding on a generated grid: the Rust half of a whole-program benchmark
//! (tests/bench_programs/README.md). `src/main.dz` and `main.cpp` are the same program in
//! Dazzle and C++, and all must print the same checksum.
//!
//! Written as a Rust reviewer would accept it: `BinaryHeap` of `Reverse<Node>`, `HashMap`
//! with its default hasher and a derived `Hash` for the key, `Vec`, values and drops
//! throughout.
//!
//! Usage: idiomatic [side] [queries]

use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};

/// SplitMix64, the same generator the other halves write out.
struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Rng { state: seed }
    }

    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
struct Cell {
    x: i32,
    y: i32,
}

struct Grid {
    width: i32,
    height: i32,
    // One byte per cell, as in the other halves.
    walls: Vec<bool>,
}

impl Grid {
    fn new(width: i32, height: i32, rng: &mut Rng) -> Self {
        let cells = width as usize * height as usize;
        let walls = (0..cells).map(|_| rng.below(100) < 30).collect();
        Grid { width, height, walls }
    }

    fn is_open(&self, c: Cell) -> bool {
        if c.x < 0 || c.y < 0 || c.x >= self.width || c.y >= self.height {
            return false;
        }
        !self.walls[c.y as usize * self.width as usize + c.x as usize]
    }

    fn random_open(&self, rng: &mut Rng) -> Cell {
        loop {
            let c = Cell {
                x: rng.below(self.width as u64) as i32,
                y: rng.below(self.height as u64) as i32,
            };
            if self.is_open(c) {
                return c;
            }
        }
    }
}

/// The same total order as the other halves' `Node`: by f, then the deeper node, then
/// position.
#[derive(PartialEq, Eq)]
struct Node {
    f: i32,
    g: i32,
    cell: Cell,
}

impl Ord for Node {
    fn cmp(&self, other: &Self) -> Ordering {
        self.f
            .cmp(&other.f)
            .then_with(|| other.g.cmp(&self.g))
            .then_with(|| self.cell.y.cmp(&other.cell.y))
            .then_with(|| self.cell.x.cmp(&other.cell.x))
    }
}

impl PartialOrd for Node {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn distance(a: Cell, b: Cell) -> i32 {
    (a.x - b.x).abs() + (a.y - b.y).abs()
}

/// What one query found: the path's length in steps and a hash of the cells along it, or
/// `None` when the goal cannot be reached; and how many nodes were expanded either way.
#[derive(Default)]
struct Found {
    path: Option<(i32, u64)>,
    expanded: i32,
}

const STEPS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

/// Walk back from the goal, then hash the path from the start.
fn trace(came_from: &HashMap<Cell, Cell>, start: Cell, goal: Cell, width: i32) -> (i32, u64) {
    let mut path = Vec::new();
    let mut at = goal;
    path.push(at);
    while at != start {
        at = came_from[&at];
        path.push(at);
    }
    path.reverse();
    let mut h: u64 = 1469598103934665603;
    for c in &path {
        h = (h ^ (c.y * width + c.x) as u64).wrapping_mul(1099511628211);
    }
    ((path.len() - 1) as i32, h)
}

fn find_path(grid: &Grid, start: Cell, goal: Cell) -> Found {
    // The smallest `f` first: the heap gives the largest, so each node is reversed.
    let mut open = BinaryHeap::new();
    let mut best = HashMap::new();
    let mut came_from = HashMap::new();
    let mut found = Found::default();

    best.insert(start, 0);
    open.push(Reverse(Node { f: distance(start, goal), g: 0, cell: start }));
    while let Some(Reverse(node)) = open.pop() {
        // A stale entry: this cell was reached more cheaply after it was pushed.
        if node.g > best[&node.cell] {
            continue;
        }
        found.expanded += 1;
        if node.cell == goal {
            found.path = Some(trace(&came_from, start, goal, grid.width));
            return found;
        }
        for (dx, dy) in STEPS {
            let next = Cell { x: node.cell.x + dx, y: node.cell.y + dy };
            if !grid.is_open(next) {
                continue;
            }
            let g = node.g + 1;
            let cost = best.entry(next).or_insert(i32::MAX);
            if g >= *cost {
                continue;
            }
            *cost = g;
            came_from.insert(next, node.cell);
            open.push(Reverse(Node { f: g + distance(next, goal), g, cell: next }));
        }
    }
    found
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut arg = |default: i64| args.next().and_then(|a| a.parse().ok()).unwrap_or(default);
    let side = arg(400);
    let queries = arg(200);

    let mut rng = Rng::new(42);
    let grid = Grid::new(side as i32, side as i32, &mut rng);

    let mut checksum: u64 = 0;
    let mut reached: i64 = 0;
    let mut total_length: i64 = 0;
    let mut total_expanded: i64 = 0;
    for _ in 0..queries {
        let start = grid.random_open(&mut rng);
        let goal = grid.random_open(&mut rng);
        let found = find_path(&grid, start, goal);
        total_expanded += i64::from(found.expanded);
        checksum = checksum.wrapping_mul(31).wrapping_add(found.expanded as u64);
        if let Some((length, h)) = found.path {
            reached += 1;
            total_length += i64::from(length);
            checksum = (checksum ^ h).wrapping_mul(31).wrapping_add(length as u64);
        }
    }
    println!(
        "reached {reached} of {queries}, total length {total_length}, expanded {total_expanded}"
    );
    println!("checksum {checksum}");
}
