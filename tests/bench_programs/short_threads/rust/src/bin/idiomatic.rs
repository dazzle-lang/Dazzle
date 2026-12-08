//! Short threads, one after another: the Rust half of a whole-program benchmark
//! (tests/bench_programs/README.md). `../../../src/main.dz` and `../../../main.cpp` are the
//! same program in Dazzle and C++, the first says what it measures, and all must print the
//! same checksum.
//!
//! Written as a Rust reviewer would accept it with the standard library alone: a
//! `thread::spawn` per job, joined before the next starts, each building its own `Vec` on
//! the default allocator and adding its sum to one `AtomicU64`. Sequentially consistent, as
//! Dazzle's `Atomic` and C++'s `std::atomic` are by default.
//!
//! Usage: short_threads [threads]

use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

static TOTAL: AtomicU64 = AtomicU64::new(0);

/// A small job on its own thread: a list of 1,000 numbers.
fn job(id: u64) {
    let mut xs = Vec::new();
    for i in 0..1000 {
        xs.push(i + id);
    }
    let sum: u64 = xs.iter().sum();
    TOTAL.fetch_add(sum, Ordering::SeqCst);
}

fn main() {
    let n: i64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(20000);
    for i in 0..n {
        let t = thread::spawn(move || job(i as u64));
        t.join().unwrap();
    }
    println!("checksum {}", TOTAL.load(Ordering::SeqCst));
}
