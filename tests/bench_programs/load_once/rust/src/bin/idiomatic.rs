//! A large temporary used once, then data the program keeps: the Rust half of a
//! whole-program benchmark (tests/bench_programs/README.md). `../../../src/main.dz` is the
//! same program in Dazzle and says what it measures; it and `../../../main.cpp` must print
//! the same checksum as this.
//!
//! Written as a Rust reviewer would accept it: `load`'s scratch `Vec` is dropped when it
//! returns, and `build` returns the `Vec` `main` keeps, moved into place. Both grow one
//! `push` at a time, with no `with_capacity`, as the Dazzle half's lists do.
//!
//! Usage: load_once [elements] [passes]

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
}

/// The temporary, dropped on return.
fn load(rng: &mut Rng, n: usize) -> u64 {
    let mut scratch = Vec::new();
    for _ in 0..n {
        scratch.push(rng.next_u64());
    }
    scratch.iter().fold(0, |h, &v| h ^ v)
}

/// The data the program keeps.
fn build(rng: &mut Rng, n: usize) -> Vec<u64> {
    let mut world = Vec::new();
    for _ in 0..n {
        world.push(rng.next_u64());
    }
    world
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg =
        |i: usize, default: i64| args.get(i).map_or(default, |a| a.parse().unwrap_or(default));
    let n = arg(1, 16000000);
    let passes = arg(2, 1);

    let mut rng = Rng::new(7);
    let seed = load(&mut rng, n as usize);
    let mut world = Vec::new();
    for _ in 0..passes {
        world = build(&mut rng, n as usize);
    }
    let sum = world.iter().fold(seed, |sum, &v| (sum ^ v).wrapping_mul(1099511628211));
    println!("checksum {sum}");
}
