//! Bodies lowered to simple instructions (T-1390): what each construct becomes, and what holds
//! of every body there is, `steps/check.rs`'s rules.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dz_driver::Analysis;
use dz_flow::steps::{self, check, print, Old, Op};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every project directly under `dir`.
fn projects(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> =
        std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    out.retain(|p| p.join("dazzle.toml").is_file());
    out.sort();
    out
}

fn sources(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> =
        std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    out.retain(|p| p.extension().is_some_and(|e| e == "dz"));
    out.sort();
    out
}

/// `source` as a program of its own.
fn analyse_source(name: &str, source: &str) -> Analysis {
    let dir = std::env::temp_dir().join(format!("dz_steps_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let toml = "[module]\nname = \"steps\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    std::fs::write(dir.join("dazzle.toml"), toml).unwrap();
    std::fs::write(dir.join("src/main.dz"), source).unwrap();
    let a = dz_driver::analyse(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    a
}

/// What a corpus came to.
#[derive(Default)]
struct Tally {
    bodies: usize,
    blocks: usize,
    instrs: usize,
    names: usize,
    unknown: BTreeMap<&'static str, (usize, String)>,
    faults: BTreeMap<&'static str, Vec<String>>,
}

impl Tally {
    /// Lowers every body of `a` that `wanted` asks for, and gives the time that took.
    fn add(&mut self, at: &str, a: &Analysis, std_too: bool, strict: bool) -> Duration {
        let (Some(hir), Some(table), Some(res)) = (&a.hir, &a.table, &a.resolution) else {
            return Duration::ZERO;
        };
        let mut took = Duration::ZERO;
        for (_, body) in hir.bodies() {
            let file = a.map.try_get(body.file);
            let of_std = file.is_none_or(|f| f.name().starts_with('<'));
            if of_std && !std_too {
                continue;
            }
            for b in body.with_closures() {
                let start = Instant::now();
                let lowered = steps::lower_body(b, hir, table, res);
                took += start.elapsed();
                for s in lowered {
                    self.one(at, a, b, &s, strict);
                }
            }
        }
        took
    }

    fn one(&mut self, at: &str, a: &Analysis, b: &dz_hir::Body, s: &steps::Steps, strict: bool) {
        let table = a.table.as_ref().unwrap();
        let name = print::owner_name(&s.owner, table, a.resolution.as_ref().unwrap());
        self.bodies += 1;
        self.blocks += s.blocks.len();
        self.names += s.names.len();
        self.instrs += s.blocks.iter().map(|b| b.instrs.len()).sum::<usize>();
        let line = |span: dz_span::Span| {
            a.map.try_get(b.file).map_or(0, |f| f.location(span.start as usize).line)
        };
        for (why, span) in &s.unknown {
            let seen = self.unknown.entry(why).or_default();
            seen.0 += 1;
            if seen.1.is_empty() {
                seen.1 = format!("{at} `{name}` line {}", line(*span));
            }
        }
        let faults = check::check(s, table);
        if strict {
            for f in faults {
                let place =
                    format!("{at} `{name}` line {} b{}: {}", line(f.span), f.block.0, f.about);
                self.faults.entry(f.what).or_default().push(place);
            }
        }
    }

    fn show(&self) {
        eprintln!(
            "{} bodies, {} blocks, {} instructions, {} names",
            self.bodies, self.blocks, self.instrs, self.names
        );
        for (why, (n, first)) in &self.unknown {
            eprintln!("unknown, {n} times: {why}, first in {first}");
        }
        let most = std::env::var("DZ_STEPS_SHOW").ok().and_then(|n| n.parse().ok()).unwrap_or(6);
        for (what, at) in &self.faults {
            eprintln!("{} times: {what}", at.len());
            for a in at.iter().take(most) {
                eprintln!("    {a}");
            }
        }
    }
}

/// `f` on a stack a debug build has room in for the deepest program.
fn on_a_large_stack(f: fn()) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

#[test]
fn every_body_that_runs_is_lowered_as_the_rules_say() {
    on_a_large_stack(|| {
        dz_driver::generates_no_code();
        let root = root();
        let mut dirs = Vec::new();
        for sub in ["tests/run", "tests/bench_programs", "examples"] {
            dirs.extend(projects(&root.join(sub)));
        }
        let mut all = Tally::default();
        let mut std_seen = false;
        let mut longest = (Duration::ZERO, String::new(), 0);
        let only = std::env::var("DZ_STEPS_ONLY").ok();
        for dir in &dirs {
            let rel = dir.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            if only.as_ref().is_some_and(|o| !rel.contains(o.as_str())) {
                continue;
            }
            let start = Instant::now();
            let a = dz_driver::analyse(dir);
            let analysed = start.elapsed();
            // A library this machine has not fetched, or lacks.
            if a.diags.has_errors() {
                continue;
            }
            let before = all.bodies;
            let took = all.add(&rel, &a, !std_seen, true);
            if std_seen && took > longest.0 {
                longest = (took, rel.clone(), all.bodies - before);
            }
            std_seen = true;
            if std::env::var_os("DZ_STEPS_TIMES").is_some() {
                eprintln!("{rel}: {analysed:?}, {:?} with the checks", start.elapsed());
            }
        }
        all.show();
        eprintln!("longest: {} in {:?}, {} bodies", longest.1, longest.0, longest.2);
        assert!(only.is_some() || all.bodies > 5000, "this must read std and the whole corpus");
        assert!(all.faults.is_empty(), "a lowering breaks a rule of `steps/check.rs`");
    });
}

/// Of the codes ownership gives (`DZ04xx`), those of a value used where it is not: what the
/// lowering says of one is as wrong as the program.
const MOVED: &[&str] = &["DZ0401", "DZ0402", "DZ0403", "DZ0404", "DZ0405", "DZ0440"];

/// Whether every mistake of `a` is one a [`steps::Steps`] can be right beside.
fn is_well_formed(a: &Analysis) -> bool {
    let mut errors = a.diags.iter().filter(|d| d.severity == dz_diag::Severity::Error);
    errors.all(|d| d.code.is_some_and(|c| c.starts_with("DZ04") && !MOVED.contains(&c)))
}

/// A program with a mistake in it is lowered too, since the checker reads it to find the
/// mistake: every rule holds where that is of references, and nothing panics whatever it is.
#[test]
fn every_body_with_a_mistake_is_lowered() {
    on_a_large_stack(|| {
        let root = root();
        let mut all = Tally::default();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        for sub in ["tests/errors", "tests/flow"] {
            for file in sources(&root.join(sub)) {
                let source = std::fs::read_to_string(&file).unwrap();
                let name = file.file_stem().unwrap().to_string_lossy().into_owned();
                let a = analyse_source(&name, &source);
                if std::env::var_os("DZ_STEPS_TIMES").is_some() {
                    eprintln!("{sub}/{name}");
                }
                all.add(&format!("{sub}/{name}"), &a, false, is_well_formed(&a));
                seen.insert(file);
            }
        }
        all.show();
        assert!(seen.len() > 100, "the corpus of mistakes was not found");
        assert!(all.faults.is_empty(), "a lowering breaks a rule of `steps/check.rs`");
    });
}

// --- what each construct becomes ------------------------------------------------------------

/// What the small bodies below are about: a value whose end is seen, and calls that give, lend
/// and take one.
const NOISY: &str = r#"
pub struct Noisy {
    pub n: i32
    pub name: String
}
impl Drop for Noisy {
    fn drop(&mut self) {
        println!("drop {}", self.n)
    }
}
pub struct Pair { pub a: Noisy; pub b: Noisy; pub k: i32 }
pub union Shape { Circle { r: i32 }, Named { name: String }, Nothing {} }
fn make(n: i32) -> Noisy { return Noisy{ n: n } }
fn maybe(n: i32) -> Noisy? { return none }
fn risky(n: i32) !-> Noisy { return Noisy{ n: n } }
fn take(n: Noisy) -> bool { return n.n > 0 }
fn see(n: &Noisy) -> bool { return n.n > 0 }
fn touch(n: &mut Noisy) { n.n += 1 }
"#;

/// The bodies of `source` that are named `t_…`, as `dz steps` prints them, with every rule held.
fn lowered(name: &str, source: &str) -> String {
    let a = analyse_source(name, &format!("{NOISY}{source}"));
    let said: Vec<String> = a
        .diags
        .iter()
        .filter(|d| d.severity == dz_diag::Severity::Error)
        .map(|d| format!("{} {}", d.code.unwrap_or(""), d.message))
        .collect();
    assert!(said.is_empty(), "{name} does not check: {said:#?}");
    let (hir, table) = (a.hir.as_ref().unwrap(), a.table.as_ref().unwrap());
    let res = a.resolution.as_ref().unwrap();
    let mut out = String::new();
    for (_, body) in hir.bodies() {
        let owner = print::owner_name(&body.owner, table, res);
        if !owner.contains("t_")
            || a.map.try_get(body.file).is_none_or(|f| f.name().starts_with('<'))
        {
            continue;
        }
        for b in body.with_closures() {
            for s in steps::lower_body(b, hir, table, res) {
                let text = print::Printer { body: b, table, res }.print(&s);
                let faults = check::check(&s, table);
                assert!(faults.is_empty(), "{text}\n{faults:#?}");
                assert!(s.unknown.is_empty(), "{text}\n{:#?}", s.unknown);
                out.push_str(&text);
                out.push('\n');
            }
        }
    }
    out
}

macro_rules! topics {
    ($($(#[$doc:meta])* $name:ident: $source:expr;)*) => { $(
        $(#[$doc])*
        #[test]
        fn $name() {
            on_a_large_stack(|| {
                insta::assert_snapshot!(stringify!($name), lowered(stringify!($name), $source));
            });
        }
    )* };
}

topics! {
    /// A `break` out of two loops ends what each block holds; `continue` goes to the test.
    loops_and_their_jumps: r#"
fn t_labels(n: i32) {
    outer: while n > 0 {
        let a = make(1)
        while true {
            let b = make(2)
            if see(&b) { break outer }
            if see(&a) { continue outer }
            if n == 3 { break }
        }
    }
}
fn t_count(n: i32) -> i32 {
    let mut sum = 0
    for i in 0..n { sum += i }
    return sum
}
"#;
    /// A slice, a list by its iterator, an array taken apart, and the elements given names.
    loops_over_things: r#"
fn t_slice(xs: &[]Noisy) {
    for &x in xs { see(x) }
}
fn t_list(xs: &List<Noisy>) {
    for &x in xs { see(x) }
}
fn t_consumed() {
    let xs = [make(1), make(2)]
    for x in xs {
        if see(&x) { break }
        take(x)
    }
}
fn t_other_slice(first: &[]i32, second: &[]i32) -> i32 {
    let mut xs = first
    let mut sum = 0
    for x in xs { sum += x; xs = second }
    return sum
}
"#;
    or_in_each_form: r#"
fn t_value(n: i32) -> Noisy { return maybe(n) or make(2) }
fn t_return(n: i32) !-> bool {
    let a = make(1)
    let b = risky(n) or return
    return see(&b)
}
fn t_block(n: i32) -> bool {
    let b = risky(n) or { e ->
        println!("{}", e.message)
        return false
    }
    return take(b)
}
fn t_ignore(n: i32) { risky(n) or ignore }
fn t_unreachable(n: i32) -> bool {
    let b = maybe(n) or unreachable
    return see(&b)
}
"#;
    if_let_on_each_kind: r#"
fn t_made(n: i32) -> bool {
    if let v = maybe(n) { return take(v) }
    return false
}
fn t_lent(v: &Noisy?) -> bool {
    if let &x = v { return see(x) } else { return false }
}
fn t_reference(v: &Noisy?) -> i32 {
    return if let &x = v { x.n } else { 0 }
}
"#;
    switches: r#"
fn t_payloads(s: &Shape) -> i32 {
    switch s {
        case Circle(&c) { return c.r }
        case Named(&n) { return n.name.len() as i32 }
        case Nothing { return 0 }
    }
}
fn t_numbers(n: i32) -> i32 {
    let a = make(1)
    let mut out = 0
    switch n {
        case 1 { out = 5 }
        case 2, 3 { take(a) }
        default {}
    }
    return out
}
"#;
    defers_and_early_returns: r#"
fn t_defers(n: i32) -> bool {
    let mut a = make(1)
    defer touch(&mut a)
    if n > 1 { return see(&a) }
    let b = make(2)
    defer see(&b)
    return n == 0
}
"#;
    /// What a condition makes: `if`'s stays to the statement's end, `while`'s to the test, and the
    /// right of `&&` to its answer.
    temporaries_in_conditions: r#"
fn t_if(n: i32) -> bool {
    if see(&make(n)) { return true }
    return false
}
fn t_while(n: i32) {
    while see(&make(n)) { see(&make(3)) }
}
fn t_and(n: i32) -> bool {
    return see(&make(1)) && see(&make(2))
}
"#;
    moved_on_one_path_only: r#"
fn t_one_path(flag: bool) {
    let a = make(1)
    if flag { take(a) }
}
fn t_field(flag: bool, p: Pair) {
    if flag { take(p.a) }
}
fn t_put_back(flag: bool) {
    let mut a = make(1)
    if flag { take(a) }
    a = make(2)
}
"#;
    closures_and_what_they_hold: r#"
fn each(xs: &List<i32>, f: view fn(i32)) { for x in xs { f(x) } }
fn t_nested(xs: &List<i32>) -> i32 {
    let mut total = 0
    let k = 3
    each(xs, fn(x) {
        each(xs, fn(y) { total += x * y + k })
    })
    return total
}
"#;
    guards_of_an_rc: r#"
struct Sprite { pub skin: Rc<Noisy> = null }
fn t_if_let(s: &mut Sprite) -> i32 {
    if let &t = s.skin {
        s.skin = null
        return t.n
    }
    return 0
}
fn t_or(h: &Rc<Noisy>) -> bool {
    let t = h or return false
    return see(t)
}
fn t_while(h: &mut Rc<Noisy>) {
    while (h or return).n > 0 { h = null }
}
"#;
    view_structs_with_a_drop: r#"
view struct Lock { pub of: &mut Noisy }
impl Drop for Lock { fn drop(&mut self) { of.n = 0 } }
impl Pair {
    pub fn lock(&mut self) -> Lock in self.a { return Lock{ of: &mut self.a } }
}
fn t_lock(p: &mut Pair) {
    touch(p.lock().of)
    let l = p.lock()
    touch(l.of)
}
"#;
    formatting: r#"
fn t_format(a: &Noisy, n: i32) -> String {
    println!("{} of {}", a.n, make(n).n)
    return format!("{}", n)
}
"#;
    /// What a statement leaves is dropped at once, and what a tuple's names leave of it.
    values_nobody_keeps: r#"
fn t_dropped() {
    make(1)
    let _ = make(2)
    let (a, _) = (make(3), make(4))
    see(&a)
}
fn t_part() -> i32 { return make(1).n }
fn two(a: Noisy, b: Noisy) -> bool { return a.n > b.n }
fn t_leaves_in_the_middle(n: i32) -> bool { return two(make(1), maybe(n) or return false) }
"#;
    blocks_that_are_values: r#"
fn t_values(flag: bool) -> bool {
    let a = if flag { make(1) } else { let t = make(2); take(t); make(3) }
    let b = { let q = make(4); see(&q) }
    return see(&a) && b
}
fn t_or(n: i32) -> Noisy? {
    let a = maybe(n) or maybe(2)
    return a
}
"#;
    literals_and_defaults: r#"
struct Sized { pub n: i32 = 7; pub of: Noisy = make(1); pub m: i32 }
fn left(n: i32, by: i32 = 4, of: &str = "x") -> i32 { return n * by }
fn t_fields() -> Sized { return Sized{ m: 1 } }
fn t_call() -> i32 { return left(2) }
fn t_union() -> Shape { return Shape::Named{ name: String("a") } }
fn t_array() -> [2]Noisy {
    let a = make(1)
    return [a, make(2)]
}
"#;
    places_and_paths: r#"
struct Grid { pub rows: List<Pair>; pub at: [4]Pair; pub one: Box<Noisy> }
fn t_paths(g: &mut Grid, i: usize) kills g.at[*].a {
    touch(&mut g.at[i].a)
    g.at[i + 1].b.n = 3
    touch(&mut g.at[2].b)
    touch(&mut g.rows[i].a)
    g.at[i].a = make(1)
}
"#;
    at_the_same_time: r#"
fn t_parallel(p: &mut Pair) lends p {
    parallel {
        touch(&mut p.a)
        touch(&mut p.b)
    }
}
"#;
}

/// Each rule of `steps/check.rs` finds the mistake it is there for: every instruction of a few
/// bodies is taken out, said twice or changed, one at a time.
#[test]
fn the_rules_see_a_mistake() {
    on_a_large_stack(|| {
        let source = r#"
fn t_mix(flag: bool, p: Pair) -> Noisy {
    let mut a = make(1)
    if flag { take(p.a) }
    a = make(2)
    let b = maybe(3) or make(4)
    if see(&b) { take(a) }
    for &x in List<Noisy>() { if see(x) { return b } }
    return b
}
"#;
        let a = analyse_source("mistakes", &format!("{NOISY}{source}"));
        let (hir, table) = (a.hir.as_ref().unwrap(), a.table.as_ref().unwrap());
        let res = a.resolution.as_ref().unwrap();
        let (_, body) = hir
            .bodies()
            .find(|(_, b)| print::owner_name(&b.owner, table, res) == "t_mix")
            .expect("the body is there");
        let right = steps::lower_body(body, hir, table, res).remove(0);
        assert!(check::check(&right, table).is_empty());

        let mut found: BTreeMap<&str, usize> = BTreeMap::new();
        let mut missed = Vec::new();
        let printer = print::Printer { body, table, res };
        let mut wrong = |how: &str, with: steps::Steps| {
            let faults = check::check(&with, table);
            if faults.is_empty() {
                missed.push(format!("{how}:\n{}", printer.print(&with)));
            }
            for f in faults {
                *found.entry(f.what).or_default() += 1;
            }
        };
        for b in 0..right.blocks.len() {
            for i in 0..right.blocks[b].instrs.len() {
                let op = right.blocks[b].instrs[i].op.clone();
                // What gives nothing and takes nothing may go, or run twice, with nothing wrong.
                let tells = matches!(op, Op::End { .. } | Op::Write { .. })
                    || op.to().is_some_and(|n| right.names[n.index()].owns)
                    || op.operands().iter().any(|n| right.names[n.index()].owns);
                if tells {
                    let mut with = right.clone();
                    with.blocks[b].instrs.remove(i);
                    wrong("taken out", with);
                    if !matches!(op, Op::Write { .. }) {
                        let mut with = right.clone();
                        let again = with.blocks[b].instrs[i].clone();
                        with.blocks[b].instrs.insert(i, again);
                        wrong("twice", with);
                    }
                }
                let mut with = right.clone();
                match &mut with.blocks[b].instrs[i].op {
                    Op::End { maybe, .. } => *maybe = !*maybe,
                    Op::Write { old, .. } => {
                        *old = if *old == Old::None { Old::Value } else { Old::None };
                    }
                    Op::Read { moved, place, .. }
                        if *moved && right.names[place.root.index()].owns =>
                    {
                        *moved = false;
                    }
                    _ => continue,
                }
                wrong("said otherwise", with);
            }
        }
        assert!(missed.is_empty(), "nothing is said of\n{}", missed.join("\n"));
        insta::assert_snapshot!("the_rules_see_a_mistake", format!("{found:#?}"));
    });
}

/// What the check over these graphs says of `tests/steps` (T-1394): each program there is a mistake that
/// the check it takes the place of lets through, or a good one that a rule is needed to accept.
#[test]
fn what_the_check_says_of_its_corpus() {
    on_a_large_stack(|| {
        let mut out = String::new();
        for path in sources(&root().join("tests/steps")) {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let a = analyse_source(&name, &std::fs::read_to_string(&path).unwrap());
            let (Some(hir), Some(table), Some(res)) = (&a.hir, &a.table, &a.resolution) else {
                panic!("{name} is not a program: {:?}", a.diags);
            };
            let program = steps::ties::Program::of(hir, table, res);
            let mut said = Vec::new();
            for (_, body) in hir.bodies() {
                let Some(file) = a.map.try_get(body.file).filter(|f| !f.name().starts_with("<"))
                else {
                    continue;
                };
                let of = print::owner_name(&body.owner, table, res);
                for b in body.with_closures() {
                    for f in steps::ties::check(b, &program) {
                        let line = file.location(f.span.start as usize).line;
                        said.push((line, format!("    {} line {line}, in {of}\n", f.code)));
                    }
                }
            }
            for (i, imp) in table.impls().iter().enumerate() {
                let Some(file) = a.map.try_get(imp.file).filter(|f| !f.name().starts_with("<"))
                else {
                    continue;
                };
                for f in steps::ties::check_impl(i, &program) {
                    let line = file.location(imp.span.start as usize).line;
                    let (code, of) = (f.finding.code, print::owner_name(&f.of, table, res));
                    said.push((line, format!("    {code} line {line}, by taking {of}\n")));
                }
            }
            said.sort();
            said.dedup();
            assert_eq!(said.is_empty(), name.starts_with("good_"), "{name}: {said:?}");
            out += &format!("{name}\n");
            out.extend(said.into_iter().map(|(_, s)| s));
        }
        insta::assert_snapshot!(out);
    });
}

/// What is worked out of a type or of a call is kept for the bodies after it (`steps/ties/known.rs`),
/// so the bodies in the other order have to say the same.
#[test]
fn no_finding_depends_on_the_bodies_before() {
    on_a_large_stack(|| {
        let mut count = 0;
        for path in sources(&root().join("tests/steps")) {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let source = std::fs::read_to_string(&path).unwrap();
            let said = |backwards: bool| {
                let a = analyse_source(&format!("order_{name}"), &source);
                let (Some(hir), Some(table), Some(res)) = (&a.hir, &a.table, &a.resolution) else {
                    panic!("{name} is not a program: {:?}", a.diags);
                };
                let mut bodies: Vec<_> =
                    hir.bodies().flat_map(|(_, b)| b.with_closures()).collect();
                if backwards {
                    bodies.reverse();
                }
                let program = steps::ties::Program::of(hir, table, res);
                let check = |b| format!("{:?}", steps::ties::check(b, &program));
                let mut said: Vec<String> = bodies.into_iter().map(check).collect();
                if backwards {
                    said.reverse();
                }
                said
            };
            let (forwards, backwards) = (said(false), said(true));
            count += forwards.iter().filter(|s| *s != "[]").count();
            assert_eq!(forwards, backwards, "{name}");
        }
        assert!(count > 10, "{count} bodies have a finding, `std`'s among them");
    });
}

/// What each kind of finding says, with the names of the program and both of its places (T-1430).
#[test]
fn what_each_finding_says() {
    on_a_large_stack(|| {
        let a = analyse_source("words", WORDS);
        let (Some(hir), Some(table), Some(res)) = (&a.hir, &a.table, &a.resolution) else {
            panic!("not a program: {:?}", a.diags);
        };
        let mut out = String::new();
        let mut show = |file: &dz_span::SourceFile, d: &dz_diag::Diagnostic| {
            out += &format!("{}: {}\n", d.code.unwrap_or("-"), d.message);
            for l in &d.labels {
                let at = &WORDS[l.span.start as usize..l.span.end as usize];
                let line = file.location(l.span.start as usize).line;
                out += &format!("    line {line}, {}: {}\n", at.replace('\n', " "), l.message);
            }
        };
        let program = steps::ties::Program::of(hir, table, res);
        for (_, body) in hir.bodies() {
            let Some(file) = a.map.try_get(body.file).filter(|f| !f.name().starts_with("<")) else {
                continue;
            };
            for b in body.with_closures() {
                let found = steps::ties::check(b, &program);
                for d in steps::ties::tell(b, table, res, &found) {
                    show(file, &d);
                }
            }
        }
        for (i, imp) in table.impls().iter().enumerate() {
            let Some(file) = a.map.try_get(imp.file).filter(|f| !f.name().starts_with("<")) else {
                continue;
            };
            let found = steps::ties::check_impl(i, &program);
            for d in steps::ties::tell_impl(i, &program, &found) {
                show(file, &d);
            }
        }
        insta::assert_snapshot!(out);
    });
}

const WORDS: &str = r#"
struct Team {
    pub names: List<String> = List<String>()
    pub count: i32 = 0

    fn first(&self) -> &str in self.names[*]@text { return names[0].as_str() }
    fn clear_unsaid(&mut self) { names.clear() }
}

view struct Pair {
    pub a: &str
    pub b: &str
    tie @a = a
    tie @b = b
}

fn used(t: &mut Team) kills t {
    let first = t.first()
    t.names.clear()
    println!("{}", first)
}

fn used_on_the_next_pass(t: &mut Team) kills t {
    let mut last = ""
    for i in 0..3 {
        println!("{}", last)
        last = t.names[i].as_str()
        t.names.push(String("x"))
    }
}

fn moved(t: Team) {
    let first = t.first()
    let kept = t
    println!("{} {}", first, kept.count)
}

fn dies(o: &Team) -> &str in o@* {
    let t = Team{}
    return t.first()
}

fn not_kept(on: bool) -> usize {
    let s = if on { format!("{}", 1).as_str() } else { "none" }
    return s.len()
}

fn both(t: &mut Team, first: &str) kills t { t.names.clear() }

fn aliased(t: &mut Team) kills t { both(t, t.first()) }

fn kept_unsaid(p: &mut Pair, t: &Team) { p.a = t.first() }

fn returned_unsaid(a: &Team, b: &Team) -> &str in a@* { return b.first() }

fn emptied(h: &Rc<Team>) {
    let mut other = h.clone()
    if let &mut t = other { t.names.clear() }
}

fn freed_by_another_handle(h: &Rc<Team>) {
    if let &t = h {
        let first = t.first()
        emptied(h)
        println!("{}", first)
    }
}

fn held_no_longer(h: &Rc<Team>) {
    let mut last = ""
    if let &t = h { last = t.first() }
    println!("{}", last)
}

fn emptied_beside(h: &Rc<Team>, first: &str) { emptied(h) }

fn aliased_by_a_handle(h: &Rc<Team>) {
    if let &t = h { emptied_beside(h, t.first()) }
}

fn aliased_by_a_value(h: &Rc<Team>, f: fn(&Rc<Team>, &str)) {
    if let &t = h { f(h, t.first()) }
}

fn both_ways(t: &mut Team, h: &Rc<Team>) kills t {
    if let &other = h {
        let first = other.first()
        t.names.clear()
        println!("{}", first)
    }
}

fn opened_too(h: &mut Rc<Team>, g: &Rc<Team>) {
    if let &mut t = h { both_ways(&mut t, g) }
}

fn each(xs: &List<String>, f: view fn(&String)) {
    for &x in xs { f(x) }
}

fn grows_what_it_captured(t: &mut Team, xs: &List<String>) kills t {
    each(xs, fn(x) { t.names.push(x.clone()) })
}

static KEPT: List<String> = List<String>()

fn empties_a_static(xs: &List<String>) {
    each(xs, fn(_) { KEPT.clear() })
}

trait Again {
    fn again(&self) -> Self
    fn twice(&self) -> Self {
        let once = self.again()
        return once.again()
    }
}
view struct Noisy {
    of: &Team
    tie @of = of
}
impl Drop for Noisy {
    fn drop(&mut self) { println!("drop") }
}
impl Again for Noisy {
    fn again(&self) -> Noisy in self { return Noisy{ of: of } }
}

#[thread_local]
static MINE: List<i32> = List<i32>()

fn adds(xs: &mut List<i32>) kills xs@items { xs.push(1) }
fn counts(xs: &List<i32>) { println!("{}", xs.len()) }
fn adds_there(xs: &mut List<i32>, ys: &List<i32>) kills xs@items lends xs {
    parallel {
        adds(&mut xs)
        counts(ys)
    }
}
fn at_once(xs: &mut List<i32>) kills xs@items lends xs {
    parallel {
        adds(&mut xs)
        counts(&xs)
    }
}
fn lends_unsaid(xs: &mut List<i32>, ys: &List<i32>) kills xs@items {
    parallel {
        adds(&mut xs)
        counts(ys)
    }
}
fn lends_nothing(xs: &mut List<i32>) lends xs { counts(&xs) }
fn lent_twice(xs: &mut List<i32>) kills xs@items lends xs { adds_there(&mut xs, &xs) }
fn all_write(xs: &mut List<i32>, sum: &mut i32) lends xs {
    parallel for &mut x in xs {
        x = 1
        sum += x
    }
}
fn all_read(xs: &mut List<i32>) lends xs {
    parallel for &mut x in xs { x = xs[0] }
}
fn gives_its_own(ys: &List<i32>) {
    parallel {
        counts(&MINE)
        counts(ys)
    }
}

on start() {
    let mut h = Rc<Team>(Team{})
    let g = h.clone()
    aliased_by_a_value(&h, emptied_beside)
    opened_too(&mut h, &g)
}
"#;

/// The views in the slots of a chain lead to one another, and were followed anew from each (T-1630).
/// It took 47 seconds and takes less than one, so a slow machine passes too.
#[test]
fn a_chain_in_a_generic_function_is_checked_soon() {
    on_a_large_stack(|| {
        let start = Instant::now();
        let a = analyse_source(
            "chain",
            "fn long<view I: Iterate + Clone>(it: I, keep: view fn(I::Item) -> bool) -> i32 {
                let mut n = 0
                for _ in Filter<I>(it, keep).filter(keep) { n += 1 }
                return n
            }
            on start() {}",
        );
        assert!(!a.diags.has_errors());
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
    });
}

/// Three steps took minutes, and were refused at the end: what a function had captured was told apart for
/// each order of the types on the way to it, and one kept beside an `I` was taken to be of the struct that
/// keeps both (T-1631). Five take less than two seconds.
#[test]
fn a_long_chain_in_a_generic_function_is_accepted() {
    on_a_large_stack(|| {
        let start = Instant::now();
        let a = analyse_source(
            "long_chain",
            "fn long<view I: Iterate + Clone>(it: I, keep: view fn(I::Item) -> bool) -> i32 {
                let mut n = 0
                let of = Filter<I>(it, keep)
                for x in of.map(fn(_x) { return 1 }).filter(fn(x) { return x > 0 }).map(fn(x) { return x + 1 })\
                    .filter(fn(x) { return x > 1 }) {
                    n += x
                }
                return n
            }
            on start() {}",
        );
        assert!(!a.diags.has_errors());
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
    });
}
