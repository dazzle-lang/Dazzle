//! Where each allocation goes (spec §14.6, T-0117 stage 1): the proposer's rule, the
//! region check that is its safety net, and the two together over every program that checks.
//!
//! The cases are the prototype's (`tests/run/regions` at the tag `regions-prototype`), each a
//! function of [`SOURCE`] whose sites are looked up by the function's name.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use dz_driver::Analysis;
use dz_flow::placement::{self, Decision, Placements, Proposer, Site};
use dz_hir::BodyOwner;

#[path = "placement/blocks.rs"]
mod blocks;
#[path = "placement/clauses.rs"]
mod clauses;
#[path = "placement/drops.rs"]
mod drops;
#[path = "placement/stored.rs"]
mod stored;
#[path = "placement/threads.rs"]
mod threads;

const SOURCE: &str = r#"
struct Store {
    pub saved: List<i32>
    pub names: List<String>
}

// Placed: only borrowed, by its own methods and a `for`.
fn sum_squares(n: i32) -> i32 {
    let mut xs = List<i32>()
    for i in 0..n {
        xs.push(i * i)
    }
    let mut total = 0
    for &x in xs {
        total += x
    }
    return total
}

// Placed: a region per pass of the loop. What is pushed goes there too: the list keeps it.
fn rounds() -> i32 {
    let mut longest = 0
    for round in 0..50 {
        let mut words = List<String>()
        for i in 0..round {
            words.push(String::from("w"))
            if i > longest {
                longest = i
            }
        }
    }
    return longest
}

fn fill(xs: &mut List<i32>, n: i32) kills xs@items {
    for i in 0..n {
        xs.push(i)
    }
}

// Placed: lent to a callee that grows it.
fn lend() -> i32 {
    let mut grown = List<i32>()
    fill(&mut grown, 10)
    return grown.len() as i32
}

// Placed: printed, and copied, into a map and into another local; a copy is a new value.
fn printed() -> i32 {
    let s = String::from("a")
    println!("{}", s)
    let mut counts = HashMap<String, i32>()
    let word = String::from("w")
    counts.insert(word.clone(), 1)
    let copy = word.clone()
    return counts.len() as i32 + copy.byte_len() as i32
}

// Placed: in the region of an `if`, and of a nested block.
fn nested(flag: bool) -> usize {
    let mut n: usize = 0
    if flag {
        let path = Path("a/b")
        n = path.as_str().byte_len
    }
    {
        let set = HashSet<i32>()
        n += set.len()
    }
    return n
}

// Returned: built where the caller keeps it (stage 2), and with everything proposed
// in its own region, refused as returned.
fn evens() -> List<i32> {
    let mut xs = List<i32>()
    xs.push(2)
    return xs
}

// Heap: moved into a field of a parameter.
fn keep(store: &mut Store) kills store.saved {
    let xs = List<i32>()
    store.saved = xs
}

// Pushed into a container it was lent: built in that container's home (D-0097).
fn tag(names: &mut List<String>) kills names@items {
    let s = String::from("a")
    names.push(s)
}

fn consume(xs: List<i32>) -> usize {
    return xs.len()
}

// Placed: passed by value to a parameter that stays in the call.
fn give() -> usize {
    let xs = List<i32>()
    return consume(xs)
}

fn hoard(xs: List<i32>, store: &mut Store) kills store.saved sends xs to store {
    store.saved = xs
}

// In `store`'s home: passed by value to a function whose `sends xs to store` keeps it there.
fn handed(store: &mut Store) kills store.saved {
    let xs = List<i32>()
    hoard(xs, store)
}

// Placed: moved to an outer local, which is placed itself, so in its region (T-0146).
fn outer() -> usize {
    let mut kept = List<i32>()
    {
        let inner = List<i32>()
        kept = inner
    }
    return kept.len()
}

// Heap: reassigned in a loop (the loop rule).
fn looped() -> usize {
    let mut s = String()
    for _ in 0..3 {
        s = String::from("x")
    }
    return s.byte_len()
}

// Heap: an `Rc`, which a `Weak` can outlive.
fn counted() -> i32 {
    let _r = Rc<i32>(1)
    return 1
}

on start() {
    println!("{} {} {} {} {}", sum_squares(3), rounds(), lend(), printed(), nested(true))
    let mut store = Store{ saved: List<i32>(), names: List<String>() }
    keep(&mut store)
    handed(&mut store)
    tag(&mut store.names)
    println!("{} {} {} {} {}", evens().len(), give(), outer(), looped(), counted())
}
"#;

fn scratch() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    std::env::temp_dir().join(format!(
        "dz_flow_placement_{}_{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

/// `work` on a stack as large as the command gives itself: a test thread's 2 MiB is too little in
/// a debug build for the corpus's deepest program (`tests/run/nested_calls`).
fn on_a_large_stack(work: fn()) {
    let ran = std::thread::Builder::new().stack_size(64 << 20).spawn(work).unwrap().join();
    if let Err(e) = ran {
        std::panic::resume_unwind(e);
    }
}

fn analyse(source: &str) -> Analysis {
    let dir = scratch();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"placement\"\nsources = [\"src/**/*.dz\"]\n\n\
         [dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), source).unwrap();
    let a = dz_driver::analyse(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!a.diags.has_errors(), "{}", dz_diag::render_to_string(&a.map, &a.diags));
    a
}

fn place(a: &Analysis, proposer: Proposer) -> Placements {
    placement::place_with(
        a.hir.as_ref().unwrap(),
        a.table.as_ref().unwrap(),
        a.resolution.as_ref().unwrap(),
        proposer,
    )
}

/// The sites of the function `name`, in source order.
fn sites<'p>(a: &Analysis, p: &'p Placements, name: &str) -> Vec<&'p Site> {
    let res = a.resolution.as_ref().unwrap();
    let (_, body) = p
        .iter()
        .find(|(owner, _)| {
            matches!(owner, BodyOwner::Fn(s) if res.symbol(*s).name == name
                && res.symbol(*s).module != res.prelude)
        })
        .unwrap_or_else(|| panic!("`{name}` has no sites"));
    body.sites.iter().collect()
}

/// `name`'s sites as `callee: ` and the label the editor shows: `region: scope`, `result:
/// …` or `heap: why`.
fn decisions(a: &Analysis, p: &Placements, name: &str) -> Vec<String> {
    sites(a, p, name).into_iter().map(|s| format!("{}: {}", s.callee, s.decision.label())).collect()
}

fn body<'p>(a: &Analysis, p: &'p Placements, name: &str) -> &'p placement::BodyPlacement {
    let res = a.resolution.as_ref().unwrap();
    p.iter()
        .find(|(owner, _)| {
            matches!(owner, BodyOwner::Fn(s) if res.symbol(*s).name == name
                && res.symbol(*s).module != res.prelude)
        })
        .map(|(_, b)| b)
        .unwrap_or_else(|| panic!("`{name}` has no sites"))
}

/// Each case: the function, and what its sites print, in source order.
const PLACED: &[(&str, &[&str])] = &[
    ("sum_squares", &["List<i32>: region: `sum_squares`"]),
    (
        "rounds",
        &[
            "List<String>: region: each pass of a loop in `rounds`",
            // Pushed on every pass of the inner loop into a list that keeps it (T-0145).
            "String::from: region: each pass of a loop in `rounds`",
        ],
    ),
    ("lend", &["List<i32>: region: `lend`"]),
    (
        "printed",
        &[
            "String::from: region: `printed`",
            "HashMap<String, i32>: region: `printed`",
            "String::from: region: `printed`",
            // A copy builds its own value, here where the map and the local are (T-0140).
            "a copy of `word`: region: `printed`",
            "a copy of `word`: region: `printed`",
        ],
    ),
    ("nested", &["Path: region: an `if` in `nested`", "HashSet<i32>: region: a block in `nested`"]),
    ("give", &["List<i32>: region: `give`"]),
    (
        "looped",
        &["String: region: `looped`", "String::from: region: one of two used in turn by `s`"],
    ),
    ("outer", &["List<i32>: region: `outer`", "List<i32>: region: `outer`"]),
];

/// The wrong placements: the function, its site's index, and the proposer's reason.
const WRONG: &[(&str, usize, &str)] = &[("keep", 0, "List<i32>: heap: stored in `store.saved`")];

/// Heap by a fixed rule, whatever is proposed.
const FIXED: &[(&str, &str)] = &[("counted", "Rc<i32>: heap: a `Weak` can outlive the scope")];

#[test]
fn values_that_stay_in_their_scope_get_its_region() {
    let a = analyse(SOURCE);
    let p = place(&a, Proposer::Rules);
    for (f, expected) in PLACED {
        assert_eq!(decisions(&a, &p, f), *expected, "in `{f}`");
        assert!(body(&a, &p, f).demoted().is_empty(), "the check refused a placement in `{f}`");
    }
    // The region's block and where the placement is passed, as codegen reads them: the
    // hidden parameter past the last the callee writes.
    let lend = body(&a, &p, "lend");
    let site = &lend.sites[0];
    let Decision::Region { block, .. } = site.decision else { panic!() };
    assert_eq!(lend.region_for(site.call), Some((2, block)), "`List(capacity, loc)`");
    assert_eq!(lend.region_blocks(), vec![block]);
    let printed = body(&a, &p, "printed");
    assert_eq!(printed.sites[0].arg, 2, "`String::from(s, loc)`");
}

#[test]
fn values_that_leave_their_scope_keep_the_heap_and_say_why() {
    let a = analyse(SOURCE);
    let p = place(&a, Proposer::Rules);
    for (f, index, expected) in WRONG {
        let decided = decisions(&a, &p, f);
        assert_eq!(decided[*index], *expected, "in `{f}`");
        let Decision::Heap { at, .. } = &sites(&a, &p, f)[*index].decision else { panic!() };
        assert!(at.is_some(), "`{f}`: a reason found at a use says where");
    }
    for (f, expected) in FIXED {
        assert_eq!(decisions(&a, &p, f), [*expected], "in `{f}`");
    }
    // Pushed into a list it was lent, by `push`'s `sends v to self`: built where the list
    // lives, whatever its caller made of it (D-0097, T-0150).
    assert_eq!(decisions(&a, &p, "tag"), ["String::from: home: where `names` lives"]);
    // Given to a function whose `sends xs to store` hands it to a struct it was lent: built
    // where that struct lives, as for a method's `sends v to self` (T-0566). It was the heap.
    assert_eq!(decisions(&a, &p, "handed"), ["List<i32>: home: where `store` lives"]);
    // The lists `on start` builds are a struct literal's fields, placed where the struct is:
    // `store` is only lent, so in `on start`'s region (round 3). `evens().len()` reads a
    // temporary, which `on start`'s region holds until `on start` ends (T-0334).
    assert_eq!(
        decisions(&a, &p, "on start"),
        [
            "List<i32>: region: `on start`",
            "List<String>: region: `on start`",
            "evens: region: `on start`"
        ]
    );
}

/// A value assigned to a field of a local lives where the local does, as one assigned to
/// the whole local does, once no loop the local outlives is between them (T-0398). Each
/// decision is the region check's, not only the proposer's.
#[test]
fn a_value_assigned_to_a_field_of_a_local_lives_where_the_local_does() {
    let a = analyse(
        r#"
struct Node {
    pub left: Box<Node>
    pub right: Box<Node>
    pub item: i32
}

struct Pair {
    pub inner: Node
    pub names: List<String>
}

// `node` is returned, so its boxes are built where the caller keeps it.
fn tree(item: i32, depth: i32) -> Node {
    let mut node = Node{ item: item }
    if depth > 0 {
        node.left = Box<Node>(tree(item - 1, depth - 1))
        node.right = Box<Node>(tree(item + 1, depth - 1))
    }
    return node
}

fn count(node: &Node) -> i32 {
    let mut n = 1
    if let &l = node.left {
        n += count(l)
    }
    if let &r = node.right {
        n += count(r)
    }
    return n
}

// Through a field of a field, and a part of a tuple: the local's region.
fn nested() -> i32 {
    let mut p = Pair{ inner: Node{ item: 1 }, names: List<String>() }
    p.inner.left = Box<Node>(Node{ item: 2 })
    p.names = List<String>()
    let mut t = (0, List<i32>())
    t.1 = List<i32>()
    return count(&p.inner) + p.names.len() as i32 + t.1.len() as i32
}

// On every pass of a loop the local outlives, each would stay until the region ends.
fn replaced(n: i32) -> i32 {
    let mut node = Node{ item: 0 }
    for i in 0..n {
        node.left = Box<Node>(Node{ item: i })
    }
    return count(&node)
}

// Through a reference: where the referent lives is not this body's to say.
fn lent(node: &mut Node) kills node.left {
    node.left = Box<Node>(Node{ item: 3 })
}

on start() {
    let root = tree(0, 3)
    let mut other = Node{ item: 0 }
    lent(&mut other)
    println!("{} {} {} {}", count(&root), nested(), replaced(3), count(&other))
}
"#,
    );
    let p = a.placements.as_ref().unwrap();
    assert_eq!(
        decisions(&a, p, "tree"),
        [
            "Box<Node>: result: where `tree`'s caller keeps it",
            "tree: result: where `tree`'s caller keeps it",
            "Box<Node>: result: where `tree`'s caller keeps it",
            "tree: result: where `tree`'s caller keeps it",
        ]
    );
    let nested = decisions(&a, p, "nested");
    assert!(nested.iter().all(|d| d.contains("region: `nested`")), "{nested:?}");
    let replaced = decisions(&a, p, "replaced");
    assert!(replaced[0].contains("heap: assigned to `node.left` on every pass"), "{replaced:?}");
    let lent = decisions(&a, p, "lent");
    assert!(lent[0].contains("heap"), "{lent:?}");
    assert_eq!(decisions(&a, p, "on start")[0], "tree: region: `on start`");
}

/// The gate's last row (T-0117): with everything proposed, the region check alone refuses
/// every wrong placement, and still places every right one.
#[test]
fn the_region_check_alone_refuses_every_wrong_placement() {
    let a = analyse(SOURCE);
    let p = place(&a, Proposer::Everything);
    let checked: &[(&str, usize, &str)] = &[
        ("evens", 0, "List<i32>: heap: returned"),
        ("keep", 0, "List<i32>: heap: stored in `store.saved`"),
        ("tag", 0, "String::from: heap: passed to `names.push`"),
        ("handed", 0, "List<i32>: heap: passed to `hoard`"),
        ("outer", 1, "List<i32>: heap: stored in `kept`"),
        // The loop rule, from the check: the value goes into a local the pass outlives.
        ("looped", 1, "String::from: heap: stored in `s`"),
        // Proposed for the inner loop's region, but stored into a list declared outside it
        // (T-0145).
        ("rounds", 1, "String::from: heap: stored in `words`"),
    ];
    for (f, index, expected) in checked {
        assert_eq!(decisions(&a, &p, f)[*index], *expected, "in `{f}`");
        let site = sites(&a, &p, f)[*index];
        assert!(body(&a, &p, f).demoted().contains(&site.call), "`{f}`: refused by the check");
    }
    // `rounds`' pushed string, and `outer`'s inner list, are right where the proposer puts
    // them, the region of the local that keeps them, and wrong where everything is
    // proposed, their own block's: they are in `checked` above. So is `looped`'s, whose two
    // regions are never the block's own.
    for (f, expected) in PLACED.iter().filter(|(f, _)| !["rounds", "outer", "looped"].contains(f)) {
        assert_eq!(decisions(&a, &p, f), *expected, "in `{f}`");
    }
    for (f, expected) in FIXED {
        assert_eq!(decisions(&a, &p, f), [*expected], "in `{f}`");
    }
}

/// More wrong placements, each refused by the check with everything proposed: through a
/// block's value, an `or`, a struct moved out, a `while` condition and an element.
#[test]
fn the_region_check_follows_a_region_through_values() {
    let a = analyse(
        r#"
struct Holder {
    pub items: List<i32>
}
fn block_value() -> List<i32> {
    let xs = {
        let inner = List<i32>()
        inner
    }
    return xs
}
fn wrapped() -> Holder {
    let h = Holder{ items: List<i32>() }
    return h
}
fn into_element(lists: &mut List<List<i32>>) kills lists[*] {
    let xs = List<i32>()
    lists[0] = xs
}
fn condition() -> i32 {
    let mut n = 0
    while List<i32>().len() > 10 {
        n += 1
    }
    return n
}
fn optional() -> List<i32>? {
    let xs: List<i32>? = List<i32>()
    return xs
}
fn kept_inside() -> usize {
    let mut outer = List<i32>()
    let h = Holder{ items: List<i32>() }
    outer = h.items.clone()
    return outer.len() + h.items.len()
}
on start() {
    let mut lists = List<List<i32>>()
    lists.push(List<i32>())
    into_element(&mut lists)
    println!("{} {} {} {} {}", block_value().len(), wrapped().items.len(), condition(), (optional() or List<i32>()).len(), kept_inside())
}
"#,
    );
    let p = place(&a, Proposer::Everything);
    let refused = |f: &str, index: usize, why: &str| {
        let site = sites(&a, &p, f)[index];
        let Decision::Heap { why: found, .. } = &site.decision else {
            panic!("`{f}`: site {index} was placed")
        };
        assert_eq!(found, why, "in `{f}`");
        assert!(body(&a, &p, f).demoted().contains(&site.call), "`{f}`: refused by the check");
    };
    refused("block_value", 0, "outlives a block in `block_value`");
    refused("wrapped", 0, "returned");
    refused("into_element", 0, "stored in `lists[…]`");
    refused("condition", 0, "made on every pass of a loop");
    refused("optional", 0, "returned");
    // A copy carries no region: `h.items` copied into `outer` leaves both in place, and the
    // copy is built where `outer` lives, as a value assigned to it is (T-0604).
    assert_eq!(
        decisions(&a, &p, "kept_inside"),
        [
            "List<i32>: region: `kept_inside`",
            "List<i32>: region: `kept_inside`",
            "a copy of `h.items`: region: `kept_inside`"
        ]
    );
}

fn corpus_root() -> PathBuf {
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

/// Programs that take things out of values that calls made and keep them longer, which is the
/// region check's to see: the proposer does not follow what leaves a value a call returned, so
/// here it places what the check then sends to the heap (T-0784). What each of them prints is
/// their test, and the snapshot below pins where everything in them goes. The ledger is here for
/// its `t_c_list_swap`. `kept_out_of_sight` hands values to functions that keep them where no
/// clause can say, which the check reads from their bodies (T-0997), and `field_for_kept` does
/// so by `#for`. `array_for_moves_on` takes a value out of an array through a `for` (T-1068).
/// `error_messages_freed` fails in bodies with a value whose `drop` takes what it holds, where
/// an error's message is all that keeps its place (T-1094). `through_a_reference_in_a_view` puts
/// values behind a `&mut` that a view struct keeps, and only the ties say whose that is (T-1321);
/// `gathered_references` puts references there. `views_wrapped_by_a_generic` gives a function two
/// references into one list, for a list that is in both, which the check takes to keep that list.
/// `two_regions_in_turn` and `taken_before_replaced` are about who else holds a part of what a
/// local held (T-0398).
const CHECK_REFUSES: &[&str] = &[
    "taken_from_regions",
    "drop_ledger",
    "kept_out_of_sight",
    "field_for_kept",
    "array_for_moves_on",
    "error_messages_freed",
    "through_a_reference_in_a_view",
    "gathered_references",
    "views_wrapped_by_a_generic",
    "taken_from_temporary",
    "filled_and_given_back",
    "two_regions_in_turn",
    "taken_before_replaced",
];

/// The one call elsewhere that the check refuses so: what it is handed goes in an `Rc`, whose
/// other holders may outlive the caller's (T-0997).
const KEPT_IN_AN_RC: (&str, &str) = ("game/src/bestiary.dz", "passed to `out.add`");

/// The corpus: std and every program that checks clean. The check must refuse nothing the
/// proposer placed; if it does, one of the two is wrong, but for [`CHECK_REFUSES`].
#[test]
fn the_region_check_refuses_nothing_the_proposer_places_in_the_corpus() {
    on_a_large_stack(refuses_nothing_in_the_corpus);
}

fn refuses_nothing_in_the_corpus() {
    let root = corpus_root();
    let mut dirs = Vec::new();
    for sub in ["examples", "tests/run", "tests/bench_programs"] {
        dirs.extend(projects(&root.join(sub)));
    }
    let mut checked = 0;
    let mut std_seen = false;
    let mut refused = Vec::new();
    let mut std_sites = (0, 0);
    for dir in &dirs {
        let a = dz_driver::analyse(dir);
        // A vendor submodule missing from a fresh checkout, or a library this machine lacks.
        if a.diags.has_errors() || a.placements.is_none() {
            continue;
        }
        checked += 1;
        let res = a.resolution.as_ref().unwrap();
        let p = a.placements.as_ref().unwrap();
        let (mut sites, mut placed) = (0, 0);
        for (owner, b) in p.iter() {
            let prelude = owner_module(owner, &a) == res.prelude;
            if prelude && std_seen {
                continue;
            }
            let expected = CHECK_REFUSES.iter().any(|n| dir.ends_with(n)) && !prelude;
            for call in b.demoted().iter().filter(|_| !expected) {
                let site = b.sites.iter().find(|s| s.call == *call).unwrap();
                // Who else holds a part of what a local held is the check's alone to say
                // (T-0398).
                if matches!(&site.decision, Decision::Heap { why, .. } if why.ends_with("as it is replaced"))
                {
                    continue;
                }
                let file = a.map.get(b.file);
                let at = file.location(site.span.start as usize);
                let (within, kept) = KEPT_IN_AN_RC;
                if file.name().replace('\\', "/").ends_with(within)
                    && matches!(&site.decision, Decision::Heap { why, .. } if why == kept)
                {
                    continue;
                }
                refused.push(format!(
                    "{}:{}:{} {} {:?}",
                    file.name(),
                    at.line,
                    at.column,
                    site.callee,
                    site.decision
                ));
            }
            if prelude {
                std_sites.0 += b.sites.len();
                std_sites.1 += b
                    .sites
                    .iter()
                    .filter(|s| matches!(s.decision, Decision::Region { .. }))
                    .count();
            } else {
                sites += b.sites.len();
                placed += b
                    .sites
                    .iter()
                    .filter(|s| matches!(s.decision, Decision::Region { .. }))
                    .count();
            }
        }
        std_seen = true;
        if dir.parent().is_some_and(|d| d.ends_with("bench_programs")) {
            eprintln!(
                "{}: {placed} of {sites} sites placed",
                dir.file_name().unwrap().to_string_lossy()
            );
        }
    }
    assert!(checked > 0, "no program in the corpus checked");
    eprintln!("{checked} of {} programs checked", dirs.len());
    eprintln!("std: {} of {} sites placed", std_sites.1, std_sites.0);
    assert!(
        refused.is_empty(),
        "the check refused what the proposer placed:\n{}",
        refused.join("\n")
    );
}

/// Everything the corpus puts on the heap or in a shared region, and why, as `dz placements
/// --heap` prints it (T-0552). A change to placement, to std, or to a program here that sends
/// something new out of a region, or takes something back, changes this snapshot, and is
/// accepted on purpose (`cargo insta review`) or fixed: T-0550's stale rule sent a world to
/// the heap for a month, and was found by looking at one program by hand.
///
/// Programs that import C++ headers are left out: what libclang reads depends on the host.
/// Every other program must check clean, so none drops out of the snapshot unseen.
#[test]
fn what_the_corpus_sends_out_of_a_region_is_pinned() {
    on_a_large_stack(corpus_heap_is_pinned);
}

fn corpus_heap_is_pinned() {
    let root = corpus_root();
    let mut dirs = Vec::new();
    for sub in ["examples", "tests/run", "tests/bench_programs"] {
        dirs.extend(projects(&root.join(sub)));
    }
    let mut out = String::new();
    let mut failed = Vec::new();
    let (mut pinned, mut skipped) = (0, 0);
    for dir in &dirs {
        let rel = dir.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let toml = std::fs::read_to_string(dir.join("dazzle.toml")).unwrap_or_default();
        // A C++ import needs its header, and a dependency fetched with git its checkout,
        // which an offline analysis has only on a machine that fetched it already: the
        // snapshot would then depend on the host. (raylib's binding is such a dependency.)
        if toml.contains("cpp =") || toml.contains("cpp=") || toml.contains("{ git =") {
            skipped += 1;
            continue;
        }
        let a = dz_driver::analyse(dir);
        if a.diags.has_errors() || a.placements.is_none() {
            failed.push(rel);
            continue;
        }
        pinned += 1;
        if a.ws.as_ref().is_some_and(|ws| !ws.module(ws.root).build.regions) {
            out.push_str(&format!("{rel}: regions are off\n"));
            continue;
        }
        // The corpus root is reached through `..`, and the workspace may hold paths either way.
        let dir = dir.canonicalize().unwrap();
        let mut lines = Vec::new();
        for (_, b) in a.placements.as_ref().unwrap().iter() {
            // The project's own files, its libraries' included: std's are not on disk, and its
            // sites are the same in every program.
            let Some(file) = a.map.try_get(b.file) else { continue };
            let Ok(path) = file.path().canonicalize() else { continue };
            let Ok(name) = path.strip_prefix(&dir) else { continue };
            let name = name.to_string_lossy().replace('\\', "/");
            for s in &b.sites {
                if matches!(s.decision, Decision::Heap { .. } | Decision::Shared { .. }) {
                    let at = file.location(s.span.start as usize);
                    let mut label = s.label();
                    // Where it escapes, when that is another line, as `--heap` prints it.
                    if let Decision::Heap { at: Some(to), .. } = &s.decision {
                        let to = file.location(to.start as usize).line;
                        if to != at.line {
                            label.push_str(&format!(" (line {to})"));
                        }
                    }
                    lines.push((name.clone(), at.line, at.column, s.callee.clone(), label));
                }
            }
        }
        if lines.is_empty() {
            continue;
        }
        lines.sort();
        out.push_str(&format!("{rel}\n"));
        for (name, line, column, callee, label) in lines {
            out.push_str(&format!("  {name}:{line}:{column} {callee}  {label}\n"));
        }
    }
    assert!(failed.is_empty(), "these programs no longer check clean: {failed:?}");
    out.push_str(&format!(
        "\n{pinned} programs, {skipped} importing C++ or fetching with git left out\n"
    ));
    insta::assert_snapshot!("what_the_corpus_sends_out_of_a_region_is_pinned", out);
}

/// `astar`'s maps and path are locals of the functions that build them (T-0104).
#[test]
fn astar_places_its_queue_maps_and_path() {
    let a = dz_driver::analyse(&corpus_root().join("tests/bench_programs/astar"));
    assert!(!a.diags.has_errors(), "{}", dz_diag::render_to_string(&a.map, &a.diags));
    let p = a.placements.as_ref().unwrap();
    assert_eq!(
        decisions(&a, p, "find_path"),
        [
            // The queue, `std`'s heap: its constructor builds its list where it is (round 3).
            "BinaryHeap<Reverse<Node>>: region: `find_path`",
            "HashMap<Cell, i32>: region: `find_path`",
            "HashMap<Cell, Cell>: region: `find_path`",
        ]
    );
    assert_eq!(decisions(&a, p, "trace"), ["List<Cell>: region: `trace`"]);
}

/// Which of std's methods store what they are given into `self`, worked out from their
/// bodies, and which keep it on every call (T-0145).
#[test]
fn std_containers_store_what_they_are_given() {
    let a = analyse(
        "on start() {}
",
    );
    let res = a.resolution.as_ref().unwrap();
    let staying = a.placements.as_ref().unwrap().staying();
    let method = |ty: &str, name: &str| BodyOwner::Method {
        owner: res.lookup(res.prelude, ty).unwrap_or_else(|| panic!("no `{ty}` in std")),
        name: name.to_owned(),
    };
    // (type, method, parameter, stored, kept)
    for (ty, name, index, stored, kept) in [
        ("List", "push", 0, true, true),
        ("List", "insert_at", 1, true, true),
        ("SlotMap", "insert", 0, true, true),
        ("BinaryHeap", "push", 0, true, true),
        // It may drop the key it already had, or the value it replaces.
        ("HashMap", "insert", 0, true, false),
        ("HashMap", "insert", 1, true, false),
        ("HashMap", "get_or_insert", 1, true, false),
        ("HashSet", "insert", 0, true, false),
    ] {
        let owner = method(ty, name);
        assert_eq!(staying.param_stored(&owner, index), stored, "{ty}::{name} stores {index}");
        assert_eq!(staying.param_kept(&owner, index), kept, "{ty}::{name} keeps {index}");
    }
}

fn owner_module(owner: &BodyOwner, a: &Analysis) -> dz_project::ModuleId {
    let res = a.resolution.as_ref().unwrap();
    let sym = match owner {
        BodyOwner::Fn(s)
        | BodyOwner::Copy(s)
        | BodyOwner::Drop(s)
        | BodyOwner::Const(s)
        | BodyOwner::Static(s) => *s,
        BodyOwner::Method { owner, .. }
        | BodyOwner::Ctor { owner, .. }
        | BodyOwner::AssocConst { owner, .. }
        | BodyOwner::FieldDefault { owner, .. }
        | BodyOwner::PayloadDefault { owner, .. }
        | BodyOwner::TraitDefaults { owner, .. } => *owner,
        BodyOwner::ImplMethod { imp, .. } => {
            return a.table.as_ref().unwrap().impls()[*imp as usize].module;
        }
        BodyOwner::Closure { parent, .. } => return owner_module(parent, a),
    };
    res.symbol(sym).module
}
