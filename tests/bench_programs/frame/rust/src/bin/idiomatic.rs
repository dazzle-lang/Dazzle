//! A game's frame loop with a draw list: the Rust half of a whole-program benchmark
//! (tests/bench_programs/README.md). `../../../src/main.dz` and `../../../main.cpp` are the
//! same program in Dazzle and C++, and all must print the same checksum.
//!
//! Written as a Rust reviewer would accept it: a `Vec` of commands that is `clear`ed every
//! frame, each command owning a `String` label and a `Vec` trail, on the default allocator.
//! An arena crate could hold a frame's commands; that is not what Rust does unless asked.
//!
//! Usage: frame [frames]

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

const UNITS: i32 = 10000;
const WORLD: i32 = 4000;
const VIEW: i32 = 2000;

const KINDS: [&str; 6] = ["orc", "archer", "knight", "goblin", "wizard", "skeleton"];

#[derive(Clone, Copy)]
struct Point {
    x: i32,
    y: i32,
}

struct Unit {
    name: String,
    x: i32,
    y: i32,
    vx: i32,
    vy: i32,
    hp: i32,
}

/// A speed of -5 to 5 that is never 0, so every unit moves.
fn speed(rng: &mut Rng) -> i32 {
    let v = rng.below(10) as i32 - 5;
    if v >= 0 {
        v + 1
    } else {
        v
    }
}

/// One thing to draw: both its label and its trail own memory.
struct Command {
    label: String,
    trail: Vec<Point>,
    depth: i32,
}

/// The draw list, rebuilt every frame and emptied all at once by `begin`.
struct Renderer {
    commands: Vec<Command>,
    checksum: u64,
    drawn: i64,
}

impl Renderer {
    fn new() -> Self {
        Renderer { commands: Vec::new(), checksum: 1469598103934665603, drawn: 0 }
    }

    fn begin(&mut self) {
        self.commands.clear();
    }

    fn submit(&mut self, c: Command) {
        self.commands.push(c);
    }

    /// Fold every command into the checksum, as drawing would read it.
    fn flush(&mut self) {
        let fold = |sum: u64, v: u64| (sum ^ v).wrapping_mul(1099511628211);
        for c in &self.commands {
            for b in c.label.bytes() {
                self.checksum = fold(self.checksum, u64::from(b));
            }
            self.checksum = fold(self.checksum, i64::from(c.depth) as u64);
            for p in &c.trail {
                self.checksum = fold(self.checksum, i64::from(p.x + 100000) as u64);
                self.checksum = fold(self.checksum, i64::from(p.y + 100000) as u64);
            }
        }
        self.drawn += self.commands.len() as i64;
    }
}

/// Move a unit one step, turning back at the edges of the world.
fn step(u: &mut Unit) {
    u.x += u.vx;
    if u.x < 0 || u.x >= WORLD {
        u.vx = -u.vx;
        u.x += 2 * u.vx;
    }
    u.y += u.vy;
    if u.y < 0 || u.y >= WORLD {
        u.vy = -u.vy;
        u.y += 2 * u.vy;
    }
}

fn main() {
    let frames: i64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(600);

    let mut rng = Rng::new(1234);
    let mut units = Vec::with_capacity(UNITS as usize);
    for i in 0..UNITS {
        let name = format!("{}-{}", KINDS[(i % 6) as usize], i);
        let x = rng.below(WORLD as u64) as i32;
        let y = rng.below(WORLD as u64) as i32;
        let vx = speed(&mut rng);
        let vy = speed(&mut rng);
        units.push(Unit { name, x, y, vx, vy, hp: 100 });
    }

    let mut renderer = Renderer::new();
    for frame in 0..frames {
        for (i, u) in units.iter_mut().enumerate() {
            step(u);
            if (frame + i as i64) % 13 == 0 {
                u.hp -= 7;
                if u.hp <= 0 {
                    u.hp = 100;
                }
            }
        }

        let left = (frame * 3 % i64::from(WORLD - VIEW)) as i32;
        renderer.begin();
        for (i, u) in units.iter().enumerate() {
            if u.x < left || u.x >= left + VIEW {
                continue;
            }
            let length = 2 + i % 7;
            // A range knows its length, so `collect` allocates the trail once.
            let trail = (0..length)
                .map(|k| Point { x: u.x - k as i32 * u.vx, y: u.y - k as i32 * u.vy })
                .collect();
            let label = format!("{} {}/100", u.name, u.hp);
            renderer.submit(Command { label, trail, depth: u.y });
        }
        renderer.flush();
    }

    println!("{frames} frames, {UNITS} units, {} commands drawn", renderer.drawn);
    println!("checksum {}", renderer.checksum);
}
