// The Rust half of `server` (T-0473): the same requests, maps and cache, with the
// standard library's types on the system allocator.

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::mpsc::channel;
use std::thread;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn payload(rng: &mut Rng, lines: usize) -> String {
    let mut text = String::new();
    for _ in 0..lines {
        let (u, i, q) = (rng.below(5000), rng.below(300), 1 + rng.below(9));
        text.push_str(&format!("user{} item{} {}\n", u, i, q));
    }
    text
}

fn handle(rng: &mut Rng, lines: usize) -> u64 {
    let text = payload(rng, lines);
    let mut orders: Vec<String> = Vec::new();
    for line in text.split('\n') {
        if !line.is_empty() {
            orders.push(line.to_string());
        }
    }
    let mut totals: HashMap<String, u64> = HashMap::new();
    for order in &orders {
        let mut item = "";
        let mut n: i64 = 0;
        for (k, part) in order.split_whitespace().enumerate() {
            if k == 1 {
                item = part;
            } else if k == 2 {
                n = part.parse().unwrap_or(0);
            }
        }
        *totals.entry(item.to_string()).or_insert(0) += n as u64;
    }
    let mut response = String::new();
    let mut hash: u64 = 1469598103934665603;
    for i in 0..300 {
        let key = format!("item{}", i);
        if let Some(t) = totals.get(&key) {
            let _ = write!(response, "{}={};", key, t);
        }
    }
    for b in response.bytes() {
        hash = (hash ^ b as u64).wrapping_mul(1099511628211);
    }
    hash ^ orders.len() as u64
}

fn worker(id: u64, requests: usize, big: usize) -> u64 {
    let mut rng = Rng(id.wrapping_mul(7919).wrapping_add(1));
    let mut cache: HashMap<u64, u64> = HashMap::new();
    let mut sum: u64 = 0;
    for r in 0..requests {
        let lines = if r == requests / 5 { big } else { 200 + rng.below(4000) as usize };
        let h = handle(&mut rng, lines);
        cache.insert(r as u64, h);
        if r >= 1000 {
            cache.remove(&((r - 1000) as u64));
        }
        sum ^= h;
    }
    sum ^ cache.len() as u64
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |i: usize, d: usize| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    let (workers, requests, big) = (arg(1, 4), arg(2, 10000), arg(3, 100000));
    let (tx, rx) = channel();
    let threads: Vec<_> = (0..workers)
        .map(|w| {
            let tx = tx.clone();
            thread::spawn(move || tx.send(worker(w as u64, requests, big)).unwrap())
        })
        .collect();
    drop(tx);
    let mut checksum: u64 = 0;
    for s in rx {
        checksum ^= s;
    }
    for t in threads {
        t.join().unwrap();
    }
    println!("checksum {}", checksum);
}
