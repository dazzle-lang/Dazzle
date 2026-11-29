//! Generic code instantiated many times: the Rust half of a whole-program benchmark
//! (tests/bench_programs/README.md). `../../../src/main.dz` and `../../../main.cpp` are the
//! same program in Dazzle and C++, and all must print the same checksum.
//!
//! The same generic code as the other halves, as Rust generics with trait bounds: an AVL
//! tree map in one `Vec`, a quicksort, a binary search and a count of distinct elements, a
//! `Pair`, and a driver taking the key and value it makes as function pointers, each
//! instantiated for six key types. They are written out rather than taken from `BTreeMap`
//! and `sort` because the question is what instantiating the program's own generic code
//! costs, at run time and at build time (T-0075).
//!
//! Usage: generics [n]

use std::cmp::Ordering;
use std::ops::AddAssign;

/// SplitMix64, the same generator the other halves write out.
struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Rng { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
}

/// Two numbers as one, where the order matters: the checksum's step.
fn mix(seed: u64, h: u64) -> u64 {
    (seed ^ h).wrapping_mul(1099511628211)
}

/// What a value adds to the checksum.
trait Digest {
    fn digest(&self) -> u64;
}

impl Digest for i64 {
    fn digest(&self) -> u64 {
        *self as u64
    }
}

impl Digest for i32 {
    fn digest(&self) -> u64 {
        i64::from(*self) as u64
    }
}

impl Digest for u64 {
    fn digest(&self) -> u64 {
        *self
    }
}

impl Digest for u32 {
    fn digest(&self) -> u64 {
        u64::from(*self)
    }
}

impl Digest for u16 {
    fn digest(&self) -> u64 {
        u64::from(*self)
    }
}

impl Digest for f64 {
    fn digest(&self) -> u64 {
        // Every value is a whole number of halves, so twice it is exact.
        (self * 2.0) as i64 as u64
    }
}

impl Digest for String {
    fn digest(&self) -> u64 {
        self.bytes().fold(1469598103934665603, |h, b| mix(h, u64::from(b)))
    }
}

/// A grid position, ordered by row and then by column.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Cell {
    x: i16,
    y: i16,
}

impl Ord for Cell {
    fn cmp(&self, other: &Self) -> Ordering {
        self.y.cmp(&other.y).then(self.x.cmp(&other.x))
    }
}

impl PartialOrd for Cell {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Digest for Cell {
    fn digest(&self) -> u64 {
        mix(i64::from(self.x) as u64, i64::from(self.y) as u64)
    }
}

/// Two values ordered by the first, then the second: the order the derives give.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Pair<A, B> {
    first: A,
    second: B,
}

impl<A: Digest, B: Digest> Digest for Pair<A, B> {
    fn digest(&self) -> u64 {
        mix(self.first.digest(), self.second.digest())
    }
}

/// No node: where a link leads nowhere.
const NONE: i32 = -1;

struct Node<K, V> {
    key: K,
    value: V,
    left: i32,
    right: i32,
    height: i32,
}

/// An ordered map: an AVL tree whose nodes live in one `Vec`, linked by their index in it,
/// so a node is never allocated or freed on its own. Adding a key that is there already
/// adds the two values.
struct TreeMap<K, V> {
    nodes: Vec<Node<K, V>>,
    root: i32,
}

impl<K: Ord + Digest, V: AddAssign + Digest> TreeMap<K, V> {
    fn new() -> Self {
        TreeMap { nodes: Vec::new(), root: NONE }
    }

    fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Where the node of `key` is in `nodes`, if it is in the map.
    fn position(&self, key: &K) -> Option<usize> {
        let mut at = self.root;
        while at >= 0 {
            let node = &self.nodes[at as usize];
            if *key < node.key {
                at = node.left;
            } else if node.key < *key {
                at = node.right;
            } else {
                return Some(at as usize);
            }
        }
        None
    }

    /// The value of `key`, if it is in the map.
    fn find(&self, key: &K) -> Option<&V> {
        self.position(key).map(|at| &self.nodes[at].value)
    }

    fn find_mut(&mut self, key: &K) -> Option<&mut V> {
        self.position(key).map(|at| &mut self.nodes[at].value)
    }

    /// `value` under `key`: a new entry, or added to the value already there.
    fn add(&mut self, key: K, value: V) {
        if let Some(old) = self.find_mut(&key) {
            *old += value;
            return;
        }
        let fresh = self.nodes.len() as i32;
        self.nodes.push(Node { key, value, left: NONE, right: NONE, height: 1 });
        self.root = self.link(self.root, fresh);
    }

    /// A digest of every entry, in the order of the keys.
    fn checksum(&self) -> u64 {
        let mut sum = 0;
        let mut stack = Vec::new();
        let mut at = self.root;
        while at >= 0 || !stack.is_empty() {
            while at >= 0 {
                stack.push(at);
                at = self.nodes[at as usize].left;
            }
            at = stack.pop().expect("a node to come back to");
            let node = &self.nodes[at as usize];
            sum = mix(mix(sum, node.key.digest()), node.value.digest());
            at = node.right;
        }
        sum
    }

    /// Hang the node at `fresh` under the subtree at `at`, and balance it again on the way
    /// back up: the subtree's new root.
    fn link(&mut self, at: i32, fresh: i32) -> i32 {
        if at < 0 {
            return fresh;
        }
        if self.nodes[fresh as usize].key < self.nodes[at as usize].key {
            let left = self.link(self.nodes[at as usize].left, fresh);
            self.nodes[at as usize].left = left;
        } else {
            let right = self.link(self.nodes[at as usize].right, fresh);
            self.nodes[at as usize].right = right;
        }
        self.balance(at)
    }

    fn height(&self, at: i32) -> i32 {
        if at < 0 {
            0
        } else {
            self.nodes[at as usize].height
        }
    }

    fn update(&mut self, at: i32) {
        let left = self.height(self.nodes[at as usize].left);
        let right = self.height(self.nodes[at as usize].right);
        self.nodes[at as usize].height = left.max(right) + 1;
    }

    fn rotate_right(&mut self, at: i32) -> i32 {
        let top = self.nodes[at as usize].left;
        self.nodes[at as usize].left = self.nodes[top as usize].right;
        self.nodes[top as usize].right = at;
        self.update(at);
        self.update(top);
        top
    }

    fn rotate_left(&mut self, at: i32) -> i32 {
        let top = self.nodes[at as usize].right;
        self.nodes[at as usize].right = self.nodes[top as usize].left;
        self.nodes[top as usize].left = at;
        self.update(at);
        self.update(top);
        top
    }

    fn balance(&mut self, at: i32) -> i32 {
        self.update(at);
        let left = self.nodes[at as usize].left;
        let right = self.nodes[at as usize].right;
        let lean = self.height(left) - self.height(right);
        if lean > 1 {
            if self.height(self.nodes[left as usize].left)
                < self.height(self.nodes[left as usize].right)
            {
                self.nodes[at as usize].left = self.rotate_left(left);
            }
            return self.rotate_right(at);
        }
        if lean < -1 {
            if self.height(self.nodes[right as usize].right)
                < self.height(self.nodes[right as usize].left)
            {
                self.nodes[at as usize].right = self.rotate_right(right);
            }
            return self.rotate_left(at);
        }
        at
    }
}

/// Sort `items` by `<`: quicksort on the median of three, and insertion sort below 16.
/// The range being sorted is the slice itself, so its ends are 0 and `len`.
fn quicksort<T: Ord>(mut items: &mut [T]) {
    while items.len() > 16 {
        let last = items.len() - 1;
        let mid = items.len() / 2;
        if items[mid] < items[0] {
            items.swap(mid, 0);
        }
        if items[last] < items[0] {
            items.swap(last, 0);
        }
        if items[mid] < items[last] {
            items.swap(mid, last);
        }
        // The median of the three is at `last` now, the pivot.
        let mut store = 0;
        for i in 0..last {
            if items[i] < items[last] {
                items.swap(i, store);
                store += 1;
            }
        }
        items.swap(store, last);
        // The smaller side by recursion, the larger by the loop, so the depth is `log n`.
        let left_is_smaller = store < items.len() - store;
        let (left, rest) = items.split_at_mut(store);
        let right = &mut rest[1..];
        if left_is_smaller {
            quicksort(left);
            items = right;
        } else {
            quicksort(right);
            items = left;
        }
    }
    for i in 1..items.len() {
        let mut j = i;
        while j > 0 && items[j] < items[j - 1] {
            items.swap(j, j - 1);
            j -= 1;
        }
    }
}

/// Where the first element not less than `x` is in the sorted `items`.
fn lower_bound<T: Ord>(items: &[T], x: &T) -> usize {
    let mut lo = 0;
    let mut hi = items.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if items[mid] < *x {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

/// How many different elements the sorted `items` holds; it panics when they are not sorted.
fn distinct<T: Ord>(items: &[T]) -> usize {
    if items.is_empty() {
        return 0;
    }
    let mut count = 1;
    for pair in items.windows(2) {
        if pair[1] < pair[0] {
            panic!("not sorted");
        }
        if pair[1] != pair[0] {
            count += 1;
        }
    }
    count
}

/// One instance of everything: `n` keys made by `key` from numbers below `n / 2` added to
/// a map with values made by `value`, `n` lookups of which about half miss, then `n` more
/// keys sorted, counted and searched `n / 4` times.
fn run<K: Ord + Digest, V: AddAssign + Digest>(
    name: &str,
    n: u64,
    seed: u64,
    key: fn(u64) -> K,
    value: fn(u64) -> V,
) -> u64 {
    let mut rng = Rng::new(seed);
    let range = n / 2 + 1;

    let mut map = TreeMap::new();
    for _ in 0..n {
        let k = key(rng.below(range));
        let v = value(rng.next_u64());
        map.add(k, v);
    }

    let mut found = 0;
    for _ in 0..n {
        let k = key(rng.below(range * 2));
        if let Some(v) = map.find(&k) {
            found = mix(found, v.digest());
        }
    }

    let mut items: Vec<K> = (0..n).map(|_| key(rng.below(range))).collect();
    quicksort(&mut items);
    let different = distinct(&items);
    let mut ranks: u64 = 0;
    for _ in 0..n / 4 {
        let k = key(rng.below(range));
        ranks += lower_bound(&items, &k) as u64;
    }

    let sum = mix(mix(mix(map.checksum(), found), ranks), different as u64);
    println!(
        "{name}: {} keys, {} sorted of which {different} distinct, {sum}",
        map.len(),
        items.len()
    );
    sum
}

const SYLLABLES: [&str; 24] = [
    "ka", "lo", "mi", "ra", "ten", "sho", "vu", "en", "dar", "is", "po", "qua", "zel", "ne", "fi",
    "gor", "ul", "be", "tha", "xo", "rin", "ma", "cu", "dei",
];

/// A word for `r`: its digits in base 24, a syllable each, the lowest first.
fn word(r: u64) -> String {
    let mut text = String::new();
    let mut rest = r;
    loop {
        text.push_str(SYLLABLES[(rest % 24) as usize]);
        rest /= 24;
        if rest == 0 {
            break;
        }
    }
    text
}

fn key_i64(r: u64) -> i64 {
    r as i64 * 7 - 1000
}

fn key_u32(r: u64) -> u32 {
    (r * 2654435761) as u32
}

fn key_cell(r: u64) -> Cell {
    Cell { x: (r % 1000) as i16, y: (r / 1000) as i16 }
}

fn key_word(r: u64) -> String {
    word(r)
}

fn key_pair(r: u64) -> Pair<i32, i32> {
    Pair { first: (r % 64) as i32, second: (r / 64) as i32 }
}

fn key_named(r: u64) -> Pair<String, u16> {
    Pair { first: word(r % 500), second: (r / 500) as u16 }
}

fn value_i64(r: u64) -> i64 {
    (r % 1000) as i64 - 500
}

fn value_f64(r: u64) -> f64 {
    (r % 1000) as f64 * 0.5
}

fn value_u64(r: u64) -> u64 {
    r >> 40
}

fn value_i32(_r: u64) -> i32 {
    1
}

fn value_u16(r: u64) -> u16 {
    (r % 7) as u16
}

fn main() {
    let n: u64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(200000);

    let mut checksum = 0;
    checksum = mix(checksum, run("i64 -> i64", n, 1, key_i64, value_i64));
    checksum = mix(checksum, run("u32 -> f64", n, 2, key_u32, value_f64));
    checksum = mix(checksum, run("Cell -> u64", n, 3, key_cell, value_u64));
    checksum = mix(checksum, run("String -> i32", n, 4, key_word, value_i32));
    checksum = mix(checksum, run("Pair<i32, i32> -> i64", n, 5, key_pair, value_i64));
    checksum = mix(checksum, run("Pair<String, u16> -> u16", n, 6, key_named, value_u16));
    println!("checksum {checksum}");
}
