//! What another thread is given or may grow.

use super::*;

/// What a thread is given outlives every region, and another thread would grow it, so it is
/// built on the heap, never in the region of the code that started the thread (spec §22.6).
#[test]
fn what_a_thread_is_given_is_built_on_the_heap() {
    let a = analyse(
        r#"
struct Job {
    pub names: List<String> = List<String>()
}
fn sums(xs: List<i32>) {
    let mut ys = xs
    ys.push(1)
}
fn named(job: Job) {
}
fn start() {
    let mut xs = List<i32>()
    xs.push(7)
    let mut t = spawn(sums, xs)
    let mut job = Job{}
    job.names.push(String::from("a"))
    let mut u = spawn(named, job)
    t.join()
    u.join()
}
on start() {
    start()
}
"#,
    );
    // The rules propose the heap; proposing a region for everything, the check is what
    // refuses it, so either way nothing a thread is given stays in `start`'s region.
    for proposer in [Proposer::Rules, Proposer::Everything] {
        let p = place(&a, proposer);
        let ds = decisions(&a, &p, "start");
        assert!(ds.len() >= 2, "{proposer:?}: the list and the job are placed: {ds:?}");
        for d in ds {
            assert!(d.contains(": heap: "), "{proposer:?}: {d}");
        }
    }
    let p = place(&a, Proposer::Rules);
    assert!(body(&a, &p, "start").demoted().is_empty(), "the check refused a placement");
}

/// What a call of a `parallel` block is lent `&mut` is in the shared region of the block it
/// would be in, which any thread may grow; what it is given by value, and what is made for it,
/// is on the heap (spec §22.6, §22.12, D-0161). What it is only lent `&` stays in the region,
/// and so does a list lent to a plain call.
#[test]
fn what_a_parallel_call_is_lent_is_in_a_shared_region() {
    let a = analyse(
        r#"
fn fill(xs: &mut List<i32>) kills xs@items {
    xs.push(1)
}
fn keep(xs: List<i32>) {
}
fn count(xs: &List<i32>) {
}
fn start() {
    let mut lent = List<i32>()
    let given = List<i32>()
    let read = List<i32>()
    let mut alone = List<i32>()
    parallel {
        fill(&mut lent)
        keep(given)
        count(&read)
        keep(List<i32>())
    }
    fill(&mut alone)
}
on start() {
    start()
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    assert_eq!(
        decisions(&a, &p, "start"),
        [
            "List<i32>: shared region: `start`, lent to another thread",
            "List<i32>: heap: given to a call in `parallel`",
            "List<i32>: region: `start`",
            "List<i32>: region: `start`",
            "List<i32>: heap: given to a call in `parallel`",
        ]
    );
    assert!(body(&a, &p, "start").demoted().is_empty(), "the check refused a placement");
}

/// What a caller gives a function that `lends` it is in the shared region of the block it
/// would be in, so no thread's own region is ever grown by another (spec §22.12, D-0161); and
/// so is what a block's call reaches through a reference local, which the tie walk follows. A
/// list lent to an ordinary call stays in the region.
#[test]
fn what_is_lent_to_a_block_is_built_in_a_shared_region() {
    let a = analyse(
        r#"
fn fill(xs: &mut List<i32>) kills xs@items {
    xs.push(1)
}
fn both(a: &mut List<i32>, b: &mut List<i32>) kills a@items, b@items lends a, b {
    parallel {
        fill(a)
        fill(b)
    }
}
fn start() {
    let mut first = List<i32>()
    let mut second = List<i32>()
    both(&mut first, &mut second)
    let mut third = List<i32>()
    let r = &mut third
    let mut fourth = List<i32>()
    parallel {
        fill(r)
        fill(&mut fourth)
    }
    let mut alone = List<i32>()
    fill(&mut alone)
}
on start() {
    start()
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    let ds = decisions(&a, &p, "start");
    assert_eq!(ds.len(), 5, "{ds:?}");
    eprintln!("DS {ds:?}");
    for d in &ds[..4] {
        assert_eq!(d, "List<i32>: shared region: `start`, lent to another thread");
    }
    assert_eq!(ds[4], "List<i32>: region: `start`");
    assert!(body(&a, &p, "start").demoted().is_empty(), "the check refused a placement");
}

/// Only what a lending call may grow is lent: its `kills` clause says which part, here
/// `w.names`, not `w.units`, which `age` writes in place (spec §22.12, T-0529). So is what a
/// `parallel` block in the body grows itself. A list stored where nothing grows it stays in
/// the body's own region.
#[test]
fn only_the_part_a_lending_call_grows_is_lent() {
    let a = analyse(
        r#"
struct Unit {
    pub hp: i32
}
struct World {
    pub units: List<Unit>
    pub names: List<String>
}
fn add_names(names: &mut List<String>) kills names@items {
    names.push(String::from("new"))
}
fn age(units: &mut List<Unit>) {
    for &mut u in units {
        u.hp -= 1
    }
}
fn frame(w: &mut World) kills w.names@items lends w {
    parallel {
        add_names(&mut w.names)
        age(&mut w.units)
    }
}
fn start() {
    let mut w = World{ units: List<Unit>(), names: List<String>() }
    frame(&mut w)
    let mut v = World{ units: List<Unit>(), names: List<String>() }
    parallel {
        add_names(&mut v.names)
        age(&mut v.units)
    }
}
on start() {
    start()
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    let ds = decisions(&a, &p, "start");
    let shared = ": shared region: `start`, lent to another thread";
    assert_eq!(
        ds,
        [
            "List<Unit>: region: `start`".to_owned(),
            format!("List<String>{shared}"),
            "List<Unit>: region: `start`".to_owned(),
            format!("List<String>{shared}"),
        ],
    );
    assert!(body(&a, &p, "start").demoted().is_empty(), "the check refused a placement");
}

/// `parallel for` (spec §22.3, §22.6): a list whose elements the passes grow is lent to the
/// loop's threads, so it and its elements' lists are in the shared region (D-0161); a list a
/// pass makes and drops is in the pass's region, which the worker running it opens (T-0624);
/// a list only read by the passes, and one the loop does not touch, stay in the region.
#[test]
fn what_a_parallel_for_grows_is_built_in_a_shared_region() {
    let a = analyse(
        r#"
struct Unit {
    pub seen: List<i32>
}
fn start() {
    let mut units = List<Unit>()
    units.push(Unit{ seen: List<i32>() })
    let mut limits = List<i32>()
    limits.push(3)
    parallel for &mut u in units {
        let mut kept = List<i32>()
        kept.push(limits.len() as i32)
        u.seen.push(kept.len() as i32)
    }
    let mut alone = List<i32>()
    alone.push(1)
}
on start() {
    start()
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    let ds = decisions(&a, &p, "start");
    let shared = ": shared region: `start`, lent to another thread";
    assert_eq!(
        ds.iter().filter(|d| d.ends_with(shared)).count(),
        2,
        "the units and their lists: {ds:?}"
    );
    assert!(ds.iter().any(|d| d == "List<i32>: region: each pass of a loop in `start`"), "{ds:?}");
    assert_eq!(ds.iter().filter(|d| d.contains(": region: `start`")).count(), 2, "{ds:?}");
    assert!(body(&a, &p, "start").demoted().is_empty(), "the check refused a placement");
}

/// A closure grows nothing that it captured (`DZ0438`), so what a function lends only to closures that
/// run together stays where its caller has it: `lends` alone, with no `kills`, moves nothing (spec §22.12,
/// T-1437).
#[test]
fn what_only_closures_write_on_another_thread_stays_in_the_region() {
    let a = analyse(
        r#"
fn one_more(xs: &mut List<i32>) {
    xs[0] += 1
}
fn both(a: &mut List<i32>, b: &mut List<i32>) lends a, b {
    let f = fn() { one_more(&mut a) }
    let g = fn() { one_more(&mut b) }
    parallel {
        f()
        g()
    }
}
fn start() {
    let mut first = List<i32>()
    first.push(1)
    let mut second = List<i32>()
    second.push(2)
    both(&mut first, &mut second)
}
on start() {
    start()
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    let ds = decisions(&a, &p, "start");
    assert_eq!(ds, ["List<i32>: region: `start`", "List<i32>: region: `start`"]);
    assert!(body(&a, &p, "start").demoted().is_empty(), "the check refused a placement");
}
