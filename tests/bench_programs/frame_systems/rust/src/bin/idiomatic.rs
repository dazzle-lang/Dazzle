//! A game's frame of several systems whose temporaries come and go at different sizes and
//! rates: the Rust half of a whole-program benchmark (tests/bench_programs/README.md).
//! `../../../src/main.dz` and `../../../main.cpp` are the same program in Dazzle and C++; the
//! Dazzle half describes it in full, and all must print the same checksum.
//!
//! Written as a Rust reviewer would accept it: each system builds its `Vec`, `HashMap` (with
//! its default hasher), `BinaryHeap` and `String` temporaries fresh in the function that uses
//! them, on the default allocator, and they are dropped when it returns. An arena crate
//! could give each system one; that is not what Rust does unless asked.
//!
//! Usage: idiomatic [frames] [each]

use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};
use std::time::Instant;

/// FNV-1a's prime, which every fold into the checksum multiplies by, wrapping.
const PRIME: u64 = 1099511628211;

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

/// 32 bytes. `life`, `kind` and `seed` are never read: they are there so a particle is the
/// size the other halves' is.
#[allow(dead_code)]
struct Particle {
    x: i32,
    y: i32,
    vx: i32,
    vy: i32,
    life: i32,
    kind: i32,
    seed: u64,
}

/// Every frame: spawn the frame's particles, step them, sort their keys, fold them in.
fn movement(rng: &mut Rng, sum: u64) -> u64 {
    let n = 70000 + rng.below(30000) as usize;
    let mut particles = Vec::new();
    for i in 0..n {
        let r = rng.next();
        particles.push(Particle {
            x: (r & 0xFFFF) as i32,
            y: (r >> 16 & 0xFFFF) as i32,
            vx: (r >> 32 & 15) as i32 - 8,
            vy: (r >> 36 & 15) as i32 - 8,
            life: (r >> 40 & 255) as i32,
            kind: (i % 6) as i32,
            seed: r,
        });
    }
    let mut keys = Vec::new();
    for p in &mut particles {
        p.x += p.vx;
        p.y += p.vy;
        keys.push((p.y as u32 & 0xFFFF) << 16 | p.x as u32 & 0xFFFF);
    }
    keys.sort_unstable();
    keys.iter().step_by(64).fold(sum, |h, &k| (h ^ u64::from(k)).wrapping_mul(PRIME))
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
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
        let walls = (0..cells).map(|_| rng.below(100) < 25).collect();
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

/// The open set's entry, in the same total order as the other halves' `Node`: by f, then
/// the deeper node, then position.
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

const STEPS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

/// One A* query: the path's length and a hash of its cells, or the nodes expanded when the
/// goal cannot be reached.
fn find_path(grid: &Grid, start: Cell, goal: Cell) -> u64 {
    // The smallest `f` first: the heap gives the largest, so each node is reversed.
    let mut open = BinaryHeap::new();
    let mut best = HashMap::new();
    let mut came_from = HashMap::new();
    let mut expanded: u64 = 0;
    best.insert(start, 0);
    open.push(Reverse(Node { f: distance(start, goal), g: 0, cell: start }));
    while let Some(Reverse(node)) = open.pop() {
        // A stale entry: this cell was reached more cheaply after it was pushed.
        if node.g > best[&node.cell] {
            continue;
        }
        expanded += 1;
        if node.cell == goal {
            let mut h = node.g as u64;
            let mut at = goal;
            while at != start {
                h = (h ^ (at.y * grid.width + at.x) as u64).wrapping_mul(PRIME);
                at = came_from[&at];
            }
            return h;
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
    expanded
}

/// On about half the frames, 2 to 12 queries.
fn plan(grid: &Grid, rng: &mut Rng, sum: u64) -> u64 {
    if rng.below(2) == 0 {
        return sum;
    }
    let queries = 2 + rng.below(11);
    let mut h = sum;
    for _ in 0..queries {
        let start = grid.random_open(rng);
        let goal = grid.random_open(rng);
        h = (h ^ find_path(grid, start, goal)).wrapping_mul(PRIME);
    }
    h
}

/// A spike: a map of 150,000 to 400,000 flows and the sorted list of its keys.
fn flows(rng: &mut Rng, sum: u64) -> u64 {
    let n = 150000 + rng.below(250000);
    let mut amounts = HashMap::new();
    for i in 0..n {
        *amounts.entry(rng.below(n * 2)).or_insert(0u64) += i;
    }
    let mut keys = Vec::new();
    for &k in amounts.keys() {
        keys.push(k);
    }
    keys.sort_unstable();
    keys.iter().step_by(256).fold(sum, |h, k| (h ^ k ^ amounts[k]).wrapping_mul(PRIME))
}

/// Every frame: the labels a window draws.
fn ui(rng: &mut Rng, frame: i64, sum: u64) -> u64 {
    let mut labels = Vec::new();
    for i in 0..300 {
        labels.push(format!("unit {} hp {} frame {}", i, rng.below(100), frame));
    }
    labels.iter().fold(sum, |h, s| (h ^ s.len() as u64).wrapping_mul(PRIME))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // `str::parse` reads an optional sign and digits, nothing else, as the Dazzle half's
    // `parse_i64` does.
    let frames: i64 = args.get(1).map_or(600, |a| a.parse().unwrap_or(600));
    // `each` prints every frame: its time and whether the flow field's spike ran in it.
    let each = args.get(2).is_some_and(|a| a == "each");
    let mut rng = Rng::new(2026);
    let grid = Grid::new(192, 192, &mut rng);
    let mut sum: u64 = 1469598103934665603;
    let mut times = Vec::new();
    let mut quiet: u64 = 0;
    for frame in 0..frames {
        let began = Instant::now();
        sum = movement(&mut rng, sum);
        sum = plan(&grid, &mut rng, sum);
        let spike = quiet == 0;
        if spike {
            sum = flows(&mut rng, sum);
            quiet = 1 + rng.below(4);
        } else {
            quiet -= 1;
        }
        sum = ui(&mut rng, frame, sum);
        let took = began.elapsed().as_nanos() as u64;
        times.push(took);
        if each {
            println!("frame {} {} {}", frame, took / 1000, u8::from(spike));
        }
    }
    times.sort_unstable();
    let at = |q: usize| times[(times.len() - 1) * q / 100] / 1000;
    println!("frame_us p50 {} p99 {} max {}", at(50), at(99), times[times.len() - 1] / 1000);
    println!("checksum {sum}");
}
