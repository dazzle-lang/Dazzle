//! `or` inside `or`, 40 levels deep (T-1033): what a clause gives, a `T` or a `T?`, is known only by
//! checking it, and checking it again at every level is 2^40 checks. This ends only if it is not.
//!
//! What is wrong at the bottom is said as it is one level deep: once, with the same code.

use std::fmt::Write as _;

const BOTTOMS: [&str; 11] = [
    "none",
    "5",
    "\"text\"",
    "zork",
    "if c { 5 } else { none }",
    "if c { 5 } else { 6 }",
    "k",
    "&k",
    "spare",
    "return",
    "List()",
];

/// The left side at level `i`: a call that gives an `i32?`, a lookup, which gives an `(&i32)?` whose
/// value a plain fallback copies, or the two in turn.
fn left(kind: usize, i: usize) -> String {
    match kind {
        0 => "f(1)".into(),
        1 => "m.get(&1)".into(),
        _ => left(i % 2, i),
    }
}

/// One function per left side, type asked for, bottom and way of writing the clause.
fn functions(depth: usize) -> Vec<String> {
    let mut out = Vec::new();
    for kind in 0..3 {
        for ty in [": i32?", ": i32", ""] {
            for bottom in BOTTOMS {
                for (open, close) in [("{ ", " }"), ("(", ")")] {
                    if open == "(" && (bottom.starts_with("if") || bottom == "return") {
                        continue;
                    }
                    let mut value = bottom.to_owned();
                    for i in 0..depth {
                        value = format!("{} or {open}{value}{close}", left(kind, i));
                    }
                    out.push(format!(
                        "fn go{}(m: &HashMap<i32, i32>, c: bool, k: i32, spare: i32?) {{ let _x{ty} = {value} }}\n",
                        out.len()
                    ));
                }
            }
        }
    }
    out
}

/// The errors in each of `functions`, sorted.
fn errors(functions: &[String]) -> Vec<Vec<&'static str>> {
    let mut source = String::from("fn f(n: i32) -> i32? { return n }\non start() {}\n");
    let mut starts = Vec::new();
    for f in functions {
        starts.push(source.len());
        write!(source, "{f}").unwrap();
    }
    let dir = std::env::temp_dir().join(format!("dz_nested_or_{}", source.len()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("dazzle.toml"), "[module]\nname = \"nest\"\nsources = [\"src/main.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\noutput = \"executable\"\n").unwrap();
    std::fs::write(dir.join("src/main.dz"), &source).unwrap();
    // As `dz` gives itself: a test's own thread has 2 MiB.
    let at = dir.clone();
    let work = move || {
        let analysis = dz_driver::analyse(&at);
        let errors = analysis.diags.iter().filter(|d| d.severity == dz_diag::Severity::Error);
        let place = |d: &dz_diag::Diagnostic| d.labels.first().map_or(0, |l| l.span.start as usize);
        errors.map(|d| (place(d), d.code.unwrap_or("?"))).collect::<Vec<_>>()
    };
    let found =
        std::thread::Builder::new().stack_size(64 << 20).spawn(work).unwrap().join().unwrap();
    let mut out = vec![Vec::new(); functions.len()];
    for (at, code) in found {
        let of = starts.partition_point(|s| *s <= at);
        assert!(of > 0, "an error outside the functions: {code}");
        out[of - 1].push(code);
    }
    out.iter_mut().for_each(|codes| codes.sort_unstable());
    let _ = std::fs::remove_dir_all(&dir);
    out
}

#[test]
fn forty_levels_say_what_one_does() {
    let (one, forty) = (functions(1), functions(40));
    let differ: Vec<String> = one
        .iter()
        .zip(errors(&one).iter().zip(&errors(&forty)))
        .filter(|(_, (one, forty))| one != forty)
        .map(|(f, (one, forty))| format!("one level {one:?}, forty {forty:?}: {f}"))
        .collect();
    assert!(differ.is_empty(), "{} of {}:\n{}", differ.len(), one.len(), differ.concat());
}
