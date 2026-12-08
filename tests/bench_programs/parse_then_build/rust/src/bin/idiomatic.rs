//! A file parsed into many small strings, then the data the program keeps built: the Rust
//! half of a whole-program benchmark (tests/bench_programs/README.md). `../../../src/main.dz`
//! and `../../../main.cpp` are the same program in Dazzle and C++, the first says what it
//! measures, and all must print the same checksum.
//!
//! Written as a Rust reviewer would accept it: a `Vec<String>` for the parse, dropped as
//! `parse` returns, and another for the world, returned by value, all on the default
//! allocator. An arena crate could hold the parse; that is not what Rust does unless asked.
//!
//! Usage: parse_then_build [strings]

/// A name of 22 to 33 bytes: the prefix, then one letter per base-4 digit of `i`.
fn piece(i: usize) -> String {
    let mut s = String::from("tile-entity-component-");
    let mut k = i;
    while k > 0 {
        s.push(if k % 2 == 0 { 'a' } else { 'b' });
        k /= 4;
    }
    s
}

/// The temporary: many small strings, gone when it returns.
fn parse(n: usize) -> usize {
    let mut parts = Vec::new();
    for i in 0..n {
        parts.push(piece(i));
    }
    parts.iter().map(String::len).sum()
}

/// The data the program keeps.
fn build(n: usize) -> Vec<String> {
    let mut world = Vec::new();
    for i in 0..n {
        world.push(piece(i + 7));
    }
    world
}

fn main() {
    let n: i64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(2000000);
    let seed = parse(n as usize);
    let world = build(n as usize);
    let sum = seed + world.iter().map(String::len).sum::<usize>();
    println!("checksum {sum}");
}
