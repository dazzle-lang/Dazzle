//! Word frequencies over a generated text: the Rust half of a whole-program benchmark
//! (tests/bench_programs/README.md). `src/main.dz` and `main.cpp` are the same program in
//! Dazzle and C++, and all must print the same checksum.
//!
//! Written as a Rust reviewer would accept it: `String`, a reused buffer for the current
//! word, `HashMap<String, i32>` with its default hasher, a `Vec` of entries,
//! `sort_unstable_by`.
//!
//! Usage: idiomatic [words]

use std::collections::HashMap;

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

const SYLLABLES: [&str; 24] = [
    "ka", "lo", "mi", "ra", "ten", "sho", "vu", "en", "dar", "is", "po", "qua", "zel", "ne", "fi",
    "gor", "ul", "be", "tha", "xo", "rin", "ma", "cu", "dei",
];

/// `words` words of one to four syllables, favouring the first few syllables, as the other
/// halves do.
fn generate(words: i64) -> String {
    let mut rng = Rng::new(1234);
    let mut text = String::new();
    for i in 0..words {
        let syllables = 1 + rng.below(4);
        let capital = rng.below(8) == 0;
        for s in 0..syllables {
            let bound = rng.below(24) + 1;
            let syllable = SYLLABLES[rng.below(bound) as usize];
            if s == 0 && capital {
                text.push((syllable.as_bytes()[0] - 32) as char);
                text.push_str(&syllable[1..]);
            } else {
                text.push_str(syllable);
            }
        }
        let mark = rng.below(20);
        if mark == 0 {
            text.push(',');
        } else if mark == 1 {
            text.push('.');
        }
        text.push(if i % 12 == 11 { '\n' } else { ' ' });
    }
    text
}

struct Entry {
    word: String,
    count: i32,
}

fn main() {
    let total: i64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(2_000_000);

    let text = generate(total);

    let mut counts: HashMap<String, i32> = HashMap::new();
    let mut word = String::new();
    for piece in text.split_ascii_whitespace() {
        word.clear();
        for b in piece.bytes() {
            if b.is_ascii_alphabetic() {
                word.push(char::from(b.to_ascii_lowercase()));
            }
        }
        if word.is_empty() {
            continue;
        }
        // Looked up by `&str`, so a word already counted allocates nothing.
        if let Some(n) = counts.get_mut(word.as_str()) {
            *n += 1;
        } else {
            counts.insert(word.clone(), 1);
        }
    }

    // The words are copied out and the map kept, as in the other halves.
    let mut entries: Vec<Entry> =
        counts.iter().map(|(word, &count)| Entry { word: word.clone(), count }).collect();
    // More often first, and alphabetically among equals: a total order, since every word is
    // distinct, so every half sorts into exactly the same list.
    entries.sort_unstable_by(|a, b| b.count.cmp(&a.count).then_with(|| a.word.cmp(&b.word)));

    let mut checksum: u64 = 1469598103934665603;
    for e in &entries {
        for b in e.word.bytes() {
            checksum = (checksum ^ u64::from(b)).wrapping_mul(1099511628211);
        }
        checksum = (checksum ^ e.count as u64).wrapping_mul(1099511628211);
    }
    println!("{} bytes, {} words, {} distinct", text.len(), total, entries.len());
    for e in entries.iter().take(3) {
        println!("  {} {}", e.word, e.count);
    }
    println!("checksum {checksum}");
}
