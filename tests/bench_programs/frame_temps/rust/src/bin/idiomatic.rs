//! A game's per-frame temporaries: the Rust half of a whole-program benchmark
//! (tests/bench_programs/README.md). `../../../src/main.dz` is the same program in Dazzle and
//! says what it measures; it and `../../../main.cpp` must print the same checksum as this.
//!
//! Written as a Rust reviewer would accept it: each frame's particles and labels are a `Vec`
//! and a `Vec<String>` made in the loop's body, on the default allocator, so their buffers
//! are allocated and freed every frame. `reuse` hoists them out of the loop and `clear`s
//! them, so their buffers grow once and are kept. The particles are pushed one at a time,
//! with no `with_capacity`, as the Dazzle half grows its list.
//!
//! Usage: frame_temps [frames] [fresh|reuse]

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

/// 32 bytes, so 131,072 of them are 4 MiB.
struct Particle {
    x: i32,
    y: i32,
    vx: i32,
    vy: i32,
    life: i32,
    // Read by nothing: it is there to make a particle the size the Dazzle half's is.
    #[allow(dead_code)]
    kind: i32,
    #[allow(dead_code)]
    seed: u64,
}

/// How many particles frame `frame` spawns: 100,000 to 129,999.
fn count(frame: i64) -> usize {
    (100000 + frame * 7919 % 30000) as usize
}

fn spawn(particles: &mut Vec<Particle>, labels: &mut Vec<String>, rng: &mut Rng, frame: i64) {
    for i in 0..count(frame) {
        let r = rng.next_u64();
        particles.push(Particle {
            x: (r & 0xFFFF) as i32,
            y: (r >> 16 & 0xFFFF) as i32,
            vx: (r >> 32 & 15) as i32 - 8,
            vy: (r >> 36 & 15) as i32 - 8,
            life: (r >> 40 & 255) as i32,
            kind: (i % 6) as i32,
            seed: r,
        });
        if i % 64 == 0 {
            labels.push(format!("p{}-{}", frame, r & 0xFFF));
        }
    }
}

/// Step every particle once and fold the frame into `sum`, as drawing would read it.
fn fold(particles: &mut [Particle], labels: &[String], sum: u64) -> u64 {
    let mut h = sum;
    for p in particles.iter_mut() {
        p.x += p.vx;
        p.y += p.vy;
        p.life -= 1;
        h = (h ^ (p.x ^ p.y ^ p.life) as u64).wrapping_mul(1099511628211);
    }
    for s in labels {
        h = (h ^ s.len() as u64).wrapping_mul(1099511628211);
    }
    h
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let frames: i64 = args.get(1).map_or(500, |a| a.parse().unwrap_or(500));
    let reuse = args.get(2).is_some_and(|a| a == "reuse");

    let mut rng = Rng::new(1234);
    let mut sum: u64 = 1469598103934665603;
    if reuse {
        let mut particles = Vec::new();
        let mut labels = Vec::new();
        for frame in 0..frames {
            particles.clear();
            labels.clear();
            spawn(&mut particles, &mut labels, &mut rng, frame);
            sum = fold(&mut particles, &labels, sum);
        }
    } else {
        for frame in 0..frames {
            let mut particles = Vec::new();
            let mut labels = Vec::new();
            spawn(&mut particles, &mut labels, &mut rng, frame);
            sum = fold(&mut particles, &labels, sum);
        }
    }
    println!("{} frames, {}", frames, if reuse { "reuse" } else { "fresh" });
    println!("checksum {sum}");
}
