//! N-body gravity, the parallel benchmark (tests/bench_programs/README.md): every step, each
//! body's acceleration is computed from all the others on every core, and then the bodies
//! are moved on one. `src/main.dz` and `main.cpp` are the same program in Dazzle and C++, and
//! all must print the same checksum, so every float expression is written alike in each.
//!
//! Written as a Rust reviewer would accept it with the standard library alone: a scoped
//! thread per core each step, each given its own `chunks_mut` of the accelerations, all
//! joined as the scope ends. A thread pool such as rayon's is a dependency.
//!
//! Usage: idiomatic [bodies] [steps]

use std::num::NonZeroUsize;
use std::thread;

/// SplitMix64, the same generator the other halves write out.
struct Rng {
    state: u64,
}

impl Rng {
    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }

    /// A number in -1 to 1, in steps of a thousandth.
    fn unit(&mut self) -> f32 {
        (self.next() % 2001) as f32 / 1000.0 - 1.0
    }
}

#[derive(Clone, Copy)]
struct Body {
    x: f32,
    y: f32,
    z: f32,
    mass: f32,
}

#[derive(Clone, Copy, Default)]
struct Vec3 {
    x: f32,
    y: f32,
    z: f32,
}

const STEP: f32 = 0.01;
const SOFTENING: f32 = 0.01;

/// The acceleration on body `i` from every body.
fn acceleration(bodies: &[Body], i: usize) -> Vec3 {
    let b = bodies[i];
    let mut a = Vec3::default();
    for other in bodies {
        let dx = other.x - b.x;
        let dy = other.y - b.y;
        let dz = other.z - b.z;
        let d2 = dx * dx + dy * dy + dz * dz + SOFTENING;
        let inv = 1.0 / d2.sqrt();
        let s = other.mass * inv * inv * inv;
        a.x += dx * s;
        a.y += dy * s;
        a.z += dz * s;
    }
    a
}

/// Every acceleration, one contiguous range per core, the last on this thread.
fn accelerate(bodies: &[Body], out: &mut [Vec3], cores: usize) {
    let size = out.len().div_ceil(cores).max(1);
    let fill = |from: usize, part: &mut [Vec3]| {
        for (k, a) in part.iter_mut().enumerate() {
            *a = acceleration(bodies, from + k);
        }
    };
    thread::scope(|scope| {
        let mut parts = out.chunks_mut(size).enumerate().peekable();
        while let Some((n, part)) = parts.next() {
            if parts.peek().is_some() {
                scope.spawn(move || fill(n * size, part));
            } else {
                fill(n * size, part);
            }
        }
    });
}

/// The value's bits, so a difference in the last place shows.
fn mix(checksum: u64, value: f32) -> u64 {
    (checksum ^ u64::from(value.to_bits())).wrapping_mul(1099511628211)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut arg = |default: usize| args.next().and_then(|a| a.parse().ok()).unwrap_or(default);
    let count = arg(4000);
    let steps = arg(60);
    let cores = thread::available_parallelism().map_or(1, NonZeroUsize::get);

    let mut rng = Rng { state: 7 };
    let mut bodies = Vec::new();
    let mut velocities = Vec::new();
    let mut accelerations = Vec::new();
    for _ in 0..count {
        let x = rng.unit();
        let y = rng.unit();
        let z = rng.unit();
        bodies.push(Body { x, y, z, mass: 1.0 / count as f32 });
        velocities.push(Vec3::default());
        accelerations.push(Vec3::default());
    }

    for _ in 0..steps {
        accelerate(&bodies, &mut accelerations, cores);
        for ((body, v), a) in bodies.iter_mut().zip(&mut velocities).zip(&accelerations) {
            v.x += a.x * STEP;
            v.y += a.y * STEP;
            v.z += a.z * STEP;
            body.x += v.x * STEP;
            body.y += v.y * STEP;
            body.z += v.z * STEP;
        }
    }

    let mut checksum: u64 = 1469598103934665603;
    for (body, v) in bodies.iter().zip(&velocities) {
        for value in [body.x, body.y, body.z, v.x, v.y, v.z] {
            checksum = mix(checksum, value);
        }
    }
    println!("{count} bodies, {steps} steps");
    println!("checksum {checksum}");
}
