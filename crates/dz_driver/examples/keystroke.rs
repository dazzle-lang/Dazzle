//! What one keystroke costs the editor (T-0023, T-0025): analyse a project as the language
//! server does, then again after each of `N` edits inside a function body, and print the
//! median time of each phase.
//!
//! ```text
//! cargo run --release -p dz_driver --example keystroke -- <project dir> <file> <anchor> [N]
//! ```
//!
//! Each edit adds one more space after the first `anchor` in `file` (relative to the
//! project), so every analysis sees text it has not seen before, as typing does. The first
//! analysis, which checks everything, is printed on its own line.

use std::path::{Path, PathBuf};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("usage: keystroke <project dir> <file> <anchor> [N]");
        std::process::exit(2);
    }
    let dir = PathBuf::from(&args[1]);
    let manifest = dir.join("dazzle.toml");
    let file = dir.join(&args[2]);
    let anchor = &args[3];
    let n: usize = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(20);
    let text = std::fs::read_to_string(&file).expect("the file to edit");
    let at = text.find(anchor.as_str()).expect("the anchor in the file") + anchor.len();

    let analyse = |spaces: usize| {
        let edited = format!("{}{}{}", &text[..at], " ".repeat(spaces), &text[at..]);
        let overlay = |p: &Path| (p == file).then(|| edited.clone());
        let started = Instant::now();
        let a = dz_driver::analyse_with(&manifest, &overlay, dz_driver::Mode::Editor);
        (started.elapsed(), a)
    };

    let (first, a) = analyse(0);
    println!("first analysis: {:.1} ms, {} diagnostics", ms(first), a.diags.len());
    let mut wall = Vec::new();
    let mut phases: Vec<(&'static str, Vec<f64>)> = Vec::new();
    for i in 1..=n {
        let (t, a) = analyse(i);
        wall.push(ms(t));
        for (name, d) in &a.timings.phases {
            match phases.iter_mut().find(|(n, _)| n == name) {
                Some((_, v)) => v.push(ms(*d)),
                None => phases.push((name, vec![ms(*d)])),
            }
        }
    }
    println!("a keystroke, median of {n}:");
    for (name, v) in &mut phases {
        println!("  {name:<28} {:>7.1} ms", median(v));
    }
    println!("  {:<28} {:>7.1} ms", "wall", median(&mut wall));
}

fn ms(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}
