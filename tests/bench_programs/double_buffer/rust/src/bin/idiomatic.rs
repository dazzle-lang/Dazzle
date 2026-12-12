//! A game's event queue as a double buffer: the Rust half of a whole-program benchmark
//! (tests/bench_programs/README.md). `../../../src/main.dz` is the same program in Dazzle and
//! says what it measures; it and `../../../main.cpp` must print the same checksum as this.
//!
//! Written as a Rust reviewer would accept it: the queue is a `Vec<Event>`, taken each frame
//! with `std::mem::take`, which leaves it empty with no buffer, so it grows again on the
//! default allocator as the frame's handlers queue the next frame's events. `level` makes the
//! queue in a function called once a level; `run` makes one in `main` and `clear`s it at
//! each level's start. Both cost the same here: the two forms are for the Dazzle half, whose
//! queue is in a region.
//!
//! Usage: double_buffer [frames] [level|run]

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

/// 16 bytes and a label, which every sixteenth event has.
struct Event {
    kind: i32,
    target: u32,
    amount: i64,
    label: String,
}

/// The events of this frame and the next.
#[derive(Default)]
struct Queue {
    pending: Vec<Event>,
}

impl Queue {
    fn push(&mut self, e: Event) {
        self.pending.push(e);
    }

    fn len(&self) -> usize {
        self.pending.len()
    }

    /// Every event queued so far, and the queue left empty for the next frame's.
    fn drain(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.pending)
    }

    fn clear(&mut self) {
        self.pending.clear();
    }
}

const UNITS: usize = 4096;
const LEVELS: i64 = 8;

/// How many events frame `frame` spawns besides those queued: 30,000 to 49,999.
fn count(frame: i64) -> usize {
    (30000 + frame * 7919 % 20000) as usize
}

fn spawn(queue: &mut Queue, rng: &mut Rng, frame: i64) {
    let n = count(frame);
    for i in 0..n {
        let r = rng.next_u64();
        let kind = (r & 3) as i32;
        let target = (r >> 8 & 4095) as u32;
        let amount = (r >> 20 & 63) as i64 - 16;
        let label = if i % 16 == 0 { format!("e{}-{}", frame, r & 0xFFF) } else { String::new() };
        queue.push(Event { kind, target, amount, label });
    }
}

/// Handles every event taken from the queue: a hit or a heal changes a unit, and a hit that
/// leaves it below zero queues its death for the next frame, which queues a respawn.
fn handle(queue: &mut Queue, hp: &mut [i64], batch: &[Event], sum: u64) -> u64 {
    let mut h = sum;
    for e in batch {
        let t = e.target as usize;
        if e.kind == 0 || e.kind == 1 {
            hp[t] -= e.amount;
            if hp[t] < 0 {
                queue.push(Event { kind: 2, target: e.target, amount: hp[t], label: String::new() });
            }
        } else if e.kind == 2 {
            queue.push(Event { kind: 3, target: e.target, amount: 100, label: format!("r{t}") });
        } else {
            hp[t] = e.amount;
        }
        h = (h ^ (e.kind as u64 ^ e.target as u64 ^ e.amount as u64) ^ e.label.len() as u64)
            .wrapping_mul(1099511628211);
    }
    h
}

fn frames_of(queue: &mut Queue, rng: &mut Rng, level: i64, frames: i64, sum: u64) -> u64 {
    let mut hp = Vec::new();
    for _ in 0..UNITS {
        hp.push(100i64);
    }
    let mut h = sum;
    for frame in 0..frames {
        spawn(queue, rng, level * frames + frame);
        let batch = queue.drain();
        h = handle(queue, &mut hp, &batch, h);
    }
    (h ^ queue.len() as u64).wrapping_mul(1099511628211)
}

/// One level, its queue made in this call.
fn level(rng: &mut Rng, level: i64, frames: i64, sum: u64) -> u64 {
    let mut queue = Queue::default();
    frames_of(&mut queue, rng, level, frames, sum)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let frames: i64 = args.get(1).map_or(100, |a| a.parse().unwrap_or(100));
    let run = args.get(2).is_some_and(|a| a == "run");

    let mut rng = Rng::new(1234);
    let mut sum: u64 = 1469598103934665603;
    if run {
        let mut queue = Queue::default();
        for l in 0..LEVELS {
            queue.clear();
            sum = frames_of(&mut queue, &mut rng, l, frames, sum);
        }
    } else {
        for l in 0..LEVELS {
            sum = level(&mut rng, l, frames, sum);
        }
    }
    println!("{} frames, {}", frames * LEVELS, if run { "run" } else { "level" });
    println!("checksum {sum}");
}
