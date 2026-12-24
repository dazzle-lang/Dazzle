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

fn main() {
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
    ("outer", &["List<i32>: region: `outer`", "List<i32>: region: `outer`"]),
];

/// The wrong placements: the function, its site's index, and the proposer's reason.
const WRONG: &[(&str, usize, &str)] = &[
    ("keep", 0, "List<i32>: heap: stored in `store.saved`"),
    ("looped", 1, "String::from: heap: assigned to `s` on every pass of a loop"),
];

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
    // The lists `main` builds are a struct literal's fields, placed where the struct is:
    // `store` is only lent, so in `main`'s region (round 3). `evens().len()` reads a
    // temporary, which `main`'s region holds until `main` ends (T-0334).
    assert_eq!(
        decisions(&a, &p, "main"),
        ["List<i32>: region: `main`", "List<String>: region: `main`", "evens: region: `main`"]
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

fn main() {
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
    assert_eq!(decisions(&a, p, "main")[0], "tree: region: `main`");
}

/// A value given by value to a function whose clauses say where it goes lives there, as a
/// method's `sends v to self` does (T-0579): `sends name to names`, into the local lent
/// `&mut` as `names`, and `-> String in (a@home, b@home)`, where the result goes. Each
/// decision is the region check's, not only the proposer's.
#[test]
fn a_free_functions_clauses_place_what_it_is_given() {
    let a = analyse(
        r#"
fn keep(names: &mut List<String>, name: String) kills names@items sends name to names {
    names.push(name)
}

fn longer(a: String, b: String) -> String in (a@home, b@home) {
    if a.len() >= b.len() {
        return a
    }
    return b
}

// Returned: where the caller keeps the result.
fn pick() -> String {
    return longer(String("one"), String("three"))
}

// Stored by `keep` on every pass. `push`'s body says it keeps what it is given on every
// call; `keep`'s `sends` says only that it may, so its value is not left in the region
// on each pass (D-0097).
fn many(n: i32) -> usize {
    let mut names = List<String>()
    let mut pushed = List<String>()
    for i in 0..n {
        keep(&mut names, String("a name"))
        pushed.push(String("a name"))
    }
    return names.len() + pushed.len()
}

// Made in an inner block, but `longer`'s result is stored in `names`: where `names` is.
fn outlived() -> usize {
    let mut names = List<String>()
    {
        let first = String("first")
        names.push(longer(first, String("second")))
    }
    return names.len()
}

fn main() {
    let mut names = List<String>()
    let name = String("Ada Lovelace, the first programmer")
    keep(&mut names, name)
    let first = String("Ada Lovelace, the first programmer")
    let second = String("Grace Hopper, who wrote the first compiler")
    let kept = longer(first, second)
    println!("{} {} {} {} {}", names.len(), kept, pick(), many(2), outlived())
}
"#,
    );
    let p = a.placements.as_ref().unwrap();
    assert_eq!(
        decisions(&a, p, "main")[..4],
        [
            "List<String>: region: `main`",
            "String: region: `main`",
            "String: region: `main`",
            "String: region: `main`",
        ]
    );
    let pick = decisions(&a, p, "pick");
    assert!(pick.iter().all(|d| d.contains("result: where `pick`'s caller keeps it")), "{pick:?}");
    assert_eq!(
        decisions(&a, p, "many")[2..],
        ["String: heap: stored in `names` on every pass of a loop", "String: region: `many`"]
    );
    let outlived = decisions(&a, p, "outlived");
    assert!(outlived.iter().all(|d| d.ends_with("region: `outlived`")), "{outlived:?}");
}

/// A trait's symbol, by name, in the program's own module.
fn trait_sym(a: &Analysis, name: &str) -> dz_resolve::SymbolId {
    let res = a.resolution.as_ref().unwrap();
    let hir = a.hir.as_ref().unwrap();
    hir.bodies()
        .find_map(|(_, b)| match &b.owner {
            BodyOwner::TraitDefaults { owner, .. } | BodyOwner::Method { owner, .. }
                if res.symbol(*owner).name == name =>
            {
                Some(*owner)
            }
            _ => None,
        })
        .or_else(|| {
            a.table.as_ref().unwrap().impls().iter().find_map(|i| {
                (res.symbol(i.trait_ref.trait_sym).name == name).then_some(i.trait_ref.trait_sym)
            })
        })
        .unwrap_or_else(|| panic!("no trait `{name}`"))
}

/// Stage 2 (T-0117): a result function builds what it returns where its caller keeps it,
/// and each caller says where that is — its region, its own result placement, the heap.
/// What takes a result placement is decided from signatures alone, so every call agrees.
#[test]
fn a_returned_value_is_built_where_the_caller_keeps_it() {
    let a = analyse(
        r#"
struct Keeper {
    pub saved: List<i32>

    // A method returns into its caller's placement too.
    pub fn fresh(&self) -> List<i32> {
        return List<i32>()
    }
}

trait Maker {
    fn make(&self) -> List<i32>
}

impl Maker for Keeper {
    // Decided by the trait: every implementation and the vtable slot take one alike.
    fn make(&self) -> List<i32> {
        return List<i32>()
    }
}

fn evens() -> List<i32> {
    let mut xs = List<i32>()
    xs.push(2)
    return xs
}

// Passes its own caller's placement on.
fn again() -> List<i32> {
    return evens()
}

// Made on every pass of a loop the caller's placement outlives: the heap, as the check would
// refuse it (T-0397).
fn found(n: i32) -> List<i32> {
    for i in 0..n {
        let xs = List<i32>()
        if i == 3 {
            return xs
        }
    }
    return List<i32>()
}

// Made and returned in one block inside the loop: the pass that makes it returns it, so it
// is made once, and goes where the caller keeps it (T-0138).
fn found_once(n: i32) -> List<i32> {
    for i in 0..n {
        if i == 3 {
            let mut xs = List<i32>()
            for j in 0..i {
                xs.push(j)
            }
            return xs
        }
    }
    return List<i32>()
}

// The same with a `continue` between them: a pass may make it and go on.
fn found_unless(n: i32) -> List<i32> {
    for i in 0..n {
        if i > 1 {
            let xs = List<i32>()
            if i == 2 {
                continue
            }
            return xs
        }
    }
    return List<i32>()
}

// Made on every pass and kept through a local returned after the loop: the passes that do not
// keep it drop it, so it is not built where the caller keeps the result (T-0397).
fn loop_carried(n: i32) -> List<i32> {
    let mut acc = List<i32>()
    for i in 0..n {
        let piece = List<i32>()
        if i % 2 == 0 {
            acc = piece
        }
    }
    return acc
}

// An optional result: what `or` unwraps is what was built, placed as the `or` is.
fn maybe(n: i32) -> List<i32>? {
    if n > 0 {
        return List<i32>()
    }
    return none
}

fn forward(n: i32) -> List<i32>? {
    let xs = maybe(n) or return none
    return xs
}

fn direct(n: i32) -> List<i32>? {
    return maybe(n) or return none
}

// Used as a function value: its type passes a placement as a call by name does.
fn valued() -> List<i32> {
    return List<i32>()
}

// A bare `T` hands back a value that exists already: no placement.
fn last<T>(xs: &mut List<T>) -> T? in xs@home kills xs@items, xs[*] {
    return xs.pop()
}

fn main() {
    let kept = evens()
    let mut k = Keeper{ saved: List<i32>() }
    k.saved = again()
    let made = k.fresh()
    let f = valued
    let from_value = f()
    let other = k.make()
    let mut nums = List<i32>()
    let popped = last(&mut nums)
    let unwrapped = maybe(1) or List<i32>()
    let n = unwrapped.len() + (forward(1) or List<i32>()).len() + (direct(1) or List<i32>()).len()
    println!("{} {} {} {} {} {} {}", kept.len(), made.len(), from_value.len(), other.len(),
        found(4).len() + found_once(4).len() + found_unless(4).len() + loop_carried(4).len(),
        popped or 0, n)
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    let res = a.resolution.as_ref().unwrap();
    let takes = |name: &str| {
        p.iter().any(|(owner, _)| match owner {
            BodyOwner::Fn(s) => res.symbol(*s).name == name && p.takes_result(owner),
            _ => false,
        }) || {
            let hir = a.hir.as_ref().unwrap();
            hir.bodies().any(|(_, b)| {
                matches!(&b.owner, BodyOwner::Fn(s) if res.symbol(*s).name == name)
                    && p.takes_result(&b.owner)
            })
        }
    };
    for f in ["evens", "again", "found", "valued"] {
        assert!(takes(f), "`{f}` takes a result placement");
    }
    for f in ["last", "main"] {
        assert!(!takes(f), "`{f}` takes none");
    }

    assert_eq!(decisions(&a, &p, "evens"), ["List<i32>: result: where `evens`'s caller keeps it"]);
    assert_eq!(decisions(&a, &p, "again"), ["evens: result: where `again`'s caller keeps it"]);
    assert_eq!(
        decisions(&a, &p, "found"),
        [
            "List<i32>: heap: made on every pass of a loop",
            "List<i32>: result: where `found`'s caller keeps it"
        ]
    );
    // The proposer's own decision, not the check's demotion (T-0397).
    assert!(body(&a, &p, "found").demoted().is_empty());
    assert_eq!(
        decisions(&a, &p, "loop_carried"),
        [
            "List<i32>: result: where `loop_carried`'s caller keeps it",
            "List<i32>: heap: made on every pass of a loop"
        ]
    );
    assert!(body(&a, &p, "loop_carried").demoted().is_empty());
    assert_eq!(
        decisions(&a, &p, "found_once"),
        [
            "List<i32>: result: where `found_once`'s caller keeps it",
            "List<i32>: result: where `found_once`'s caller keeps it"
        ]
    );
    assert!(body(&a, &p, "found_once").demoted().is_empty());
    assert_eq!(
        decisions(&a, &p, "found_unless"),
        [
            "List<i32>: heap: made on every pass of a loop",
            "List<i32>: result: where `found_unless`'s caller keeps it"
        ]
    );
    assert_eq!(
        decisions(&a, &p, "valued"),
        ["List<i32>: result: where `valued`'s caller keeps it"]
    );
    assert_eq!(decisions(&a, &p, "maybe"), ["List<i32>: result: where `maybe`'s caller keeps it"]);
    assert_eq!(decisions(&a, &p, "forward"), ["maybe: result: where `forward`'s caller keeps it"]);
    assert_eq!(decisions(&a, &p, "direct"), ["maybe: result: where `direct`'s caller keeps it"]);
    let main = decisions(&a, &p, "main");
    assert!(main.contains(&"maybe: region: `main`".into()), "through `or`: {main:?}");

    // The method's body, and the trait implementation's.
    let method = |pick: fn(&BodyOwner) -> bool| {
        p.iter().find(|(o, _)| pick(o)).map(|(_, b)| b.sites[0].decision.label()).unwrap()
    };
    assert_eq!(
        method(|o| matches!(o, BodyOwner::Method { name, .. } if name == "fresh")),
        "result: where `fresh`'s caller keeps it"
    );
    assert_eq!(
        method(|o| matches!(o, BodyOwner::ImplMethod { name, .. } if name == "make")),
        "result: where `make`'s caller keeps it"
    );
    let trait_methods = |name: &str| {
        p.takes_result(&BodyOwner::TraitDefaults {
            owner: trait_sym(&a, "Maker"),
            name: name.into(),
        })
    };
    assert!(trait_methods("make"), "the trait's own slot");

    // Each caller says where: kept, borrowed and assigned to a field of a local, its
    // region (T-0398).
    let main = decisions(&a, &p, "main");
    assert_eq!(main[0], "evens: region: `main`");
    assert!(main.contains(&"again: region: `main`".into()), "{main:?}");
    assert!(main.contains(&"k.fresh: region: `main`".into()), "{main:?}");
    // Through a trait method and a function value, as by name.
    assert!(main.contains(&"k.make: region: `main`".into()), "{main:?}");
    assert!(main.contains(&"a function value: region: `main`".into()), "{main:?}");
    // The arguments: one past each callee's last written parameter.
    let evens_call = sites(&a, &p, "main")[0];
    assert_eq!(evens_call.arg, 0);
    let fresh_call = sites(&a, &p, "main").into_iter().find(|s| s.callee == "k.fresh").unwrap();
    assert_eq!(fresh_call.arg, 0, "`self` is not counted");
}

/// Stage 2, round 3 (T-0117): a value's owned parts live where the value lives. A struct
/// literal's fields, a tuple's parts and a `Box`'s contents are placed by what becomes of
/// the value holding them, followed into the local a `let` moves it to; and the check
/// follows a region into a `Box` as into a struct, so every escape of the holder is still
/// refused, by the check alone too.
#[test]
fn owned_parts_live_where_their_value_lives() {
    let source = r#"
struct Pair {
    pub left: List<i32>
    pub right: List<i32>
}

struct Holder {
    pub kept: Pair = Pair{ left: List<i32>(), right: List<i32>() }
}

// Only lent: both fields in the block's region.
fn lent() -> usize {
    let p = Pair{ left: List<i32>(), right: List<i32>() }
    return p.left.len() + p.right.len()
}

// Moved on to another local, which is only lent.
fn handed_on() -> usize {
    let first = List<i32>()
    let p = Pair{ left: first, right: List<i32>() }
    return p.left.len()
}

// Returned: both fields where the caller keeps the pair.
fn built() -> Pair {
    return Pair{ left: List<i32>(), right: List<i32>() }
}

// A box and its contents, placed together.
fn boxed() -> usize {
    let b = Box(List<i32>())
    let held = &b
    return if held.is_null() { 0 } else { 1 }
}

// Stored where the block's region cannot reach: the heap, by the proposer and the check.
fn stored(h: &mut Holder) kills h.kept {
    let p = Pair{ left: List<i32>(), right: List<i32>() }
    h.kept = p
}

// A box given away: its contents with it.
fn given(xs: &mut List<Box<List<i32>>>) kills xs@items {
    let b = Box(List<i32>())
    xs.push(b)
}

fn main() {
    let mut h = Holder{}
    stored(&mut h)
    let mut boxes = List<Box<List<i32>>>()
    given(&mut boxes)
    let p = built()
    println!("{} {} {} {} {}", lent(), handed_on(), boxed(), p.left.len(), boxes.len())
}
"#;
    let a = analyse(source);
    let p = place(&a, Proposer::Rules);
    assert_eq!(
        decisions(&a, &p, "lent"),
        ["List<i32>: region: `lent`", "List<i32>: region: `lent`"]
    );
    assert_eq!(
        decisions(&a, &p, "handed_on"),
        ["List<i32>: region: `handed_on`", "List<i32>: region: `handed_on`"]
    );
    assert_eq!(
        decisions(&a, &p, "built"),
        [
            "List<i32>: result: where `built`'s caller keeps it",
            "List<i32>: result: where `built`'s caller keeps it"
        ]
    );
    assert_eq!(
        decisions(&a, &p, "boxed"),
        ["Box<List<i32>>: region: `boxed`", "List<i32>: region: `boxed`"]
    );
    for d in decisions(&a, &p, "stored") {
        assert!(d.ends_with("heap: stored in `h.kept`"), "{d}");
    }
    for d in decisions(&a, &p, "given") {
        assert!(d.ends_with("home: where `xs` lives"), "{d}");
    }

    // The check alone, with every site proposed for its block.
    let p = place(&a, Proposer::Everything);
    for d in decisions(&a, &p, "stored") {
        assert!(d.ends_with("heap: stored in `h.kept`"), "the check: {d}");
    }
    for d in decisions(&a, &p, "given") {
        assert!(d.ends_with("heap: passed to `xs.push`"), "the check: {d}");
    }
    assert_eq!(
        decisions(&a, &p, "boxed"),
        ["Box<List<i32>>: region: `boxed`", "List<i32>: region: `boxed`"]
    );
}

/// Stage 2, round 3 (T-0117): a constructor builds its fields where the value it makes is
/// placed, so it takes a placement as a result function does and each call passes one.
/// A field rebuilt on every pass of a loop, and a value passed away, are refused. A
/// constructor can neither move a field out of `self` nor change what its parameters
/// reach, so those escapes cannot be written.
#[test]
fn a_constructor_builds_where_its_value_is_placed() {
    let a = analyse(
        r#"
struct Bag {
    pub items: List<i32>
    pub spare: List<i32>

    pub Bag(n: i32) {
        items = List<i32>()
        for i in 0..n {
            items.push(i)
        }
        spare = List<i32>()
    }
}

struct Looping {
    pub items: List<i32>

    // Rebuilt on every pass: the placement would grow with each.
    pub Looping(n: i32) {
        items = List<i32>()
        for _ in 0..n {
            items = List<i32>()
        }
    }
}

// Keeps what it is given, so a value passed to it leaves the caller.
fn consume(xs: List<i32>) -> usize {
    let mut kept = List<List<i32>>()
    kept.push(xs)
    return kept.len()
}

struct Giving {
    pub count: usize
    pub items: List<i32>

    // Passed away by value: whoever takes it may keep it anywhere.
    pub Giving() {
        count = consume(List<i32>())
        items = List<i32>()
    }
}

fn kept() -> usize {
    let b = Bag(3)
    return b.items.len()
}

fn made() -> Bag {
    return Bag(2)
}

fn main() {
    let l = Looping(3)
    let b = made()
    let g = Giving()
    println!("{} {} {} {}", kept(), l.items.len(), b.items.len(), g.count + g.items.len())
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    let ctor = |owner: &str| {
        let res = a.resolution.as_ref().unwrap();
        p.iter()
            .find(|(o, _)| {
                matches!(o, BodyOwner::Ctor { owner: s, .. } if res.symbol(*s).name == owner)
            })
            .map(|(o, b)| {
                assert!(p.takes_result(o), "`{owner}`'s constructor takes a placement");
                b.sites.iter().map(|s| format!("{}: {}", s.callee, s.decision.label())).collect()
            })
            .unwrap_or_else(Vec::<String>::new)
    };
    assert_eq!(
        ctor("Bag"),
        [
            "List<i32>: result: where the `Bag` constructor's caller keeps it",
            "List<i32>: result: where the `Bag` constructor's caller keeps it"
        ]
    );
    // The field rebuilt in a loop is refused by the check, and the value passed away by
    // the proposer; what is built into `self` once and stays there is placed.
    let looping = ctor("Looping");
    assert!(looping[0].contains("result:"), "{looping:?}");
    assert!(looping[1].contains("heap: made on every pass of a loop"), "{looping:?}");
    let giving = ctor("Giving");
    assert!(giving[0].contains("heap: passed to `consume`"), "{giving:?}");
    assert!(giving[1].contains("result:"), "{giving:?}");

    // Each call passes where the value goes.
    assert_eq!(decisions(&a, &p, "kept"), ["Bag: region: `kept`"]);
    assert_eq!(decisions(&a, &p, "made"), ["Bag: result: where `made`'s caller keeps it"]);
}

/// A `virtual` method and its overrides share one C++ signature, so the base that declares
/// it `virtual` decides for all of them, as a trait's signature does (T-0141): each takes
/// a result placement or none alike, a call through the base and one on the derived type
/// pass one alike, and the region check holds every override to building only its result
/// there.
#[test]
fn a_virtual_method_and_its_overrides_take_the_bases_placement() {
    let a = analyse(
        r#"
struct Shape {
    pub size: i32 = 1

    // Abstract: no body, and still a placement in its signature.
    pub virtual fn name(&self) -> String

    pub virtual fn corners(&self) -> List<i32> {
        return List<i32>()
    }

    pub virtual fn count(&self) -> i32 {
        return 0
    }
}

struct Triangle : Shape {
    pub override fn name(&self) -> String {
        return String::from("triangle")
    }

    // Made on every pass of a loop the caller's placement outlives: the check refuses it.
    pub override fn corners(&self) -> List<i32> {
        for i in 0..size {
            let xs = List<i32>()
            if i == 2 {
                return xs
            }
        }
        return List<i32>()
    }
}

struct Square : Shape {
    pub override fn name(&self) -> String {
        return String::from("square")
    }

    pub override fn corners(&self) -> List<i32> {
        let mut xs = List<i32>()
        xs.push(size)
        return xs
    }
}

// An override of an override: still `Shape`'s signature.
struct Tile : Square {
    pub override fn name(&self) -> String {
        return String::from("tile")
    }
}

// A base whose result is its parameter: it keeps no allocator, whatever an override's type
// argument is, so no override takes a placement.
struct Holder<T> {
    pub virtual fn get(&self) -> T? {
        return none
    }
}

struct Named : Holder<String> {
    pub override fn get(&self) -> String? {
        return String::from("named")
    }
}

fn through_base(s: &Shape) -> usize {
    let n = s.name()
    let c = s.corners()
    return n.len() + c.len()
}

fn direct(t: &Triangle, q: &Tile) -> usize {
    let n = t.name()
    // `Tile` inherits `Square`'s.
    let c = q.corners()
    return n.len() + c.len()
}

fn handed(s: &Shape) -> String {
    return s.name()
}

fn looped(s: &Shape, n: i32) -> usize {
    let mut total: usize = 0
    for _ in 0..n {
        total += s.name().len()
    }
    return total
}

fn main() {
    let t = Triangle{ size: 3 }
    let q = Tile{}
    let h = Named{}
    let got = h.get() or String()
    println!("{} {} {} {} {}", through_base(&t), direct(&t, &q), handed(&q), looped(&t, 2), got)
    println!("{}", t.count())
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    let res = a.resolution.as_ref().unwrap();
    let takes = |owner: &str, name: &str| {
        let sym = res
            .symbols
            .iter()
            .position(|s| s.name == owner && s.module != res.prelude)
            .unwrap_or_else(|| panic!("no `{owner}`"));
        let sym = dz_resolve::SymbolId(sym as u32);
        p.takes_result(&BodyOwner::Method { owner: sym, name: name.into() })
    };
    for (owner, name) in [
        ("Shape", "name"),
        ("Shape", "corners"),
        ("Triangle", "name"),
        ("Triangle", "corners"),
        ("Square", "name"),
        ("Square", "corners"),
        ("Tile", "name"),
    ] {
        assert!(takes(owner, name), "`{owner}::{name}` takes a result placement");
    }
    for (owner, name) in [("Shape", "count"), ("Holder", "get"), ("Named", "get")] {
        assert!(!takes(owner, name), "`{owner}::{name}` takes none");
    }

    // The overrides' bodies build their result where the caller keeps it, and the check
    // refuses what one makes on every pass of a loop, as in any result function.
    let method = |owner: &str, name: &str| {
        p.iter()
            .find(|(o, _)| {
                matches!(o, BodyOwner::Method { owner: s, name: n }
                    if res.symbol(*s).name == owner && n == name)
            })
            .map(|(_, b)| b.sites.iter().map(|s| s.decision.label()).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    assert_eq!(method("Square", "name"), ["result: where `name`'s caller keeps it"]);
    assert_eq!(method("Shape", "corners"), ["result: where `corners`'s caller keeps it"]);
    assert_eq!(
        method("Triangle", "corners"),
        ["heap: made on every pass of a loop", "result: where `corners`'s caller keeps it"]
    );
    assert_eq!(method("Named", "get"), ["heap: returned"]);

    // Each caller says where, through the base and on the derived type alike.
    assert_eq!(
        decisions(&a, &p, "through_base"),
        ["s.name: region: `through_base`", "s.corners: region: `through_base`"]
    );
    assert_eq!(
        decisions(&a, &p, "direct"),
        ["t.name: region: `direct`", "q.corners: region: `direct`"]
    );
    assert_eq!(decisions(&a, &p, "handed"), ["s.name: result: where `handed`'s caller keeps it"]);
    assert_eq!(decisions(&a, &p, "looped"), ["s.name: region: each pass of a loop in `looped`"]);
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
    // proposed, their own block's: they are in `checked` above.
    for (f, expected) in PLACED.iter().filter(|(f, _)| *f != "rounds" && *f != "outer") {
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
fn main() {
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

/// A temporary goes in the region of the block it is made in, and the value of a `switch` or
/// `if` where the `let` or call it goes to puts it (T-0334). A pass's temporaries are in the
/// pass's region, a `while` condition's keep the heap, and an arm's value is never stored as
/// surely as an argument is, so one pushed on every pass keeps the heap too.
#[test]
fn a_temporary_and_a_block_value_go_where_their_scope_puts_them() {
    let a = analyse(
        r#"
struct Thing {
    pub name: String
}
fn label(t: &Thing) -> String {
    return switch t.name.byte_len() {
        case 0 { format!("({})", t.name) }
        default { t.name.clone() }
    }
}
fn by_call(t: &Thing) -> usize {
    let line = format!("1 {}", label(t))
    return line.len() + label(t).len()
}
fn by_switch(t: &Thing, k: i32) -> usize {
    let line = switch k {
        case 0 { format!("1 {}", t.name) }
        default { label(t) }
    }
    return line.len()
}
fn by_if(t: &Thing, k: i32) -> usize {
    let line = if k > 0 {
        if k > 1 {
            label(t)
        } else {
            format!("{}", k)
        }
    } else {
        t.name.clone()
    }
    return line.len()
}
fn per_pass(t: &Thing, n: i32) -> usize {
    let mut total: usize = 0
    for i in 0..n {
        total += label(t).len()
    }
    return total
}
fn condition(t: &Thing) -> usize {
    let mut n: usize = 0
    while label(t).len() > n {
        n += 1
    }
    return n
}
fn pushed(t: &Thing, n: i32) -> usize {
    let mut names = List<String>()
    for i in 0..n {
        names.push(if i > 0 {
            label(t)
        } else {
            String()
        })
    }
    return names.len()
}
fn appended(t: &Thing, n: i32) -> usize {
    let mut out = String()
    for i in 0..n {
        out += format!("{} {}, ", i, t.name)
        out += label(t)
    }
    return out.len()
}
fn main() {
    let t = Thing{ name: String("strong healing potion") }
    let n = by_call(&t) + by_switch(&t, 1) + by_if(&t, 2) + per_pass(&t, 3) + condition(&t)
    println!("{}", n + pushed(&t, 2) + appended(&t, 2))
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    assert_eq!(
        decisions(&a, &p, "label"),
        [
            "String: result: where `label`'s caller keeps it",
            "a copy of `t.name`: result: where `label`'s caller keeps it",
        ]
    );
    assert_eq!(
        decisions(&a, &p, "by_call"),
        ["String: region: `by_call`", "label: region: `by_call`", "label: region: `by_call`"]
    );
    assert_eq!(
        decisions(&a, &p, "by_switch"),
        ["String: region: `by_switch`", "label: region: `by_switch`"]
    );
    assert_eq!(
        decisions(&a, &p, "by_if"),
        [
            "label: region: `by_if`",
            "String: region: `by_if`",
            "a copy of `t.name`: region: `by_if`"
        ]
    );
    assert_eq!(decisions(&a, &p, "per_pass"), ["label: region: each pass of a loop in `per_pass`"]);
    assert_eq!(
        decisions(&a, &p, "condition"),
        ["label: heap: made by a `while` condition, on every pass"]
    );
    assert_eq!(
        decisions(&a, &p, "pushed")[1..],
        [
            "label: heap: stored in `names` on every pass of a loop",
            "String: heap: stored in `names` on every pass of a loop"
        ]
    );
    // `String`'s `AddAssign<String>` only reads what it is given: a temporary of the pass,
    // though the call is through a trait and `std` is another module.
    assert_eq!(
        decisions(&a, &p, "appended")[1..],
        ["String: region: a block in `appended`", "label: region: a block in `appended`"]
    );
    for f in ["label", "by_call", "by_switch", "by_if", "per_pass", "pushed", "appended"] {
        assert!(body(&a, &p, f).demoted().is_empty(), "the check refused a placement in `{f}`");
    }

    // With every site proposed in its own block, the check alone sends the condition's to
    // the heap: it runs on every pass, outside the pass's region.
    let p = place(&a, Proposer::Everything);
    assert_eq!(decisions(&a, &p, "condition"), ["label: heap: made on every pass of a loop"]);
}

/// What a block's value is built from goes where the value goes, as it does outside a block:
/// an arm's local moved into the arm's value, and the arguments of the call that is the value
/// when its result is in their home (T-0670). In a loop, a pass's arm still gives up its
/// parts only as surely as the loop keeps the value.
#[test]
fn what_a_block_value_is_built_from_goes_where_the_value_goes() {
    let a = analyse(
        r#"
union Node {
    Leaf { name: String }
    Pair { a: Box<Node>, b: Box<Node> }
}
fn leaf(name: &str) -> Box<Node> {
    return Box(Node::Leaf{ name: String(name) })
}
fn pair(a: Box<Node>, b: Box<Node>) -> Box<Node> in (a@home, b@home) {
    return Box(Node::Pair{ a: a, b: b })
}
fn direct(k: i32) -> Box<Node> {
    return switch k {
        case 0 { leaf("zero") }
        default {
            let x = leaf("x")
            pair(x, leaf("y"))
        }
    }
}
fn by_if(k: i32) -> Box<Node> {
    return if k == 0 { leaf("zero") } else { pair(leaf("x"), leaf("y")) }
}
fn by_let(k: i32) -> Box<Node> {
    let n = switch k {
        case 0 { leaf("zero") }
        default { pair(leaf("x"), leaf("y")) }
    }
    return n
}
fn plain() -> Box<Node> {
    return pair(leaf("x"), leaf("y"))
}
fn kept(k: i32) -> i32 {
    let n = if k == 0 { leaf("zero") } else { pair(leaf("x"), leaf("y")) }
    return depth(&n)
}
fn depth(n: &Box<Node>) -> i32 {
    return 1
}
fn pushed(n: i32) -> usize {
    let mut nodes = List<Box<Node>>()
    for i in 0..n {
        nodes.push(if i > 0 { pair(leaf("x"), leaf("y")) } else { leaf("z") })
    }
    return nodes.len()
}
fn main() {
    let n = direct(1)
    let m = by_if(1)
    let o = by_let(1)
    let q = plain()
    println!("{}", kept(1) as usize + pushed(2))
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    let result = |n: &str| format!("result: where `{n}`'s caller keeps it");
    for f in ["direct", "by_if", "by_let", "plain"] {
        for d in decisions(&a, &p, f) {
            assert!(d.ends_with(&result(f)), "{f}: {d}");
        }
    }
    for d in decisions(&a, &p, "kept") {
        assert!(d.ends_with("region: `kept`"), "kept: {d}");
    }
    // Pushed on every pass, the arm's parts go with the value, to the heap, as `pushed`'s
    // `leaf("z")` does; never to a pass's region, which the list outlives.
    for d in decisions(&a, &p, "pushed")[1..].iter() {
        assert!(d.contains("heap: stored in `nodes` on every pass of a loop"), "pushed: {d}");
    }
    for f in ["direct", "by_if", "by_let", "plain", "kept", "pushed"] {
        assert!(body(&a, &p, f).demoted().is_empty(), "the check refused a placement in `{f}`");
    }
}

/// A value passed by value to a constructor of the program's own, which moves it into a field
/// of `self` and uses it nowhere else, is an owned part of the value constructed, and goes
/// where that value goes, as a struct literal's field does (T-0671). A constructor that hands
/// it on, keeps it only on some paths, or reads it again leaves it on the heap.
#[test]
fn what_a_constructor_keeps_goes_where_the_value_constructed_goes() {
    let a = analyse(
        r#"
struct Kept {
    pub lists: List<List<i32>> = List<List<i32>>()
}

static KEPT: Mutex<Kept> = Mutex<Kept>(Kept{})

pub struct Named {
    m_parts: List<i32>
    pub text: String

    pub Named(parts: List<i32>, text: String) {
        m_parts = parts
        self.text = text
    }

    pub fn size(&self) -> usize {
        return m_parts.len() + self.text.len()
    }
}

pub struct Plain {
    pub parts: List<i32>
    pub text: String
}

pub struct Sent {
    pub n: usize

    pub Sent(parts: List<i32>) {
        n = parts.len()
        let mut held = KEPT.lock()
        held.get_mut().lists.push(parts)
    }
}

pub struct Maybe {
    m_parts: List<i32>

    pub Maybe(parts: List<i32>, keep: bool) {
        if keep {
            m_parts = parts
        }
    }
}

pub struct Twice {
    m_parts: List<i32>
    pub n:   usize

    pub Twice(parts: List<i32>) {
        n = parts.len()
        m_parts = parts
    }
}

fn by_ctor(t: &str) -> Named {
    let mut parts = List<i32>()
    parts.push(1)
    return Named(parts, String(t))
}

fn by_literal(t: &str) -> Plain {
    let mut parts = List<i32>()
    parts.push(1)
    return Plain{ parts: parts, text: String(t) }
}

fn local_ctor(t: &str) -> usize {
    let n = Named(List<i32>(), String(t))
    return n.size()
}

fn not_kept() -> usize {
    let s = Sent(List<i32>())
    let m = Maybe(List<i32>(), true)
    let w = Twice(List<i32>())
    return s.n + w.n
}

fn main() {
    let n = by_ctor("a")
    let p = by_literal("b")
    println!("{} {}", local_ctor("c"), not_kept())
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    for d in decisions(&a, &p, "by_ctor") {
        assert!(d.ends_with("result: where `by_ctor`'s caller keeps it"), "by_ctor: {d}");
    }
    for d in decisions(&a, &p, "by_literal") {
        assert!(d.ends_with("result: where `by_literal`'s caller keeps it"), "by_literal: {d}");
    }
    for d in decisions(&a, &p, "local_ctor") {
        assert!(d.ends_with("region: `local_ctor`"), "local_ctor: {d}");
    }
    // The arguments, not the values constructed, which hold lists of their own.
    let not_kept: Vec<String> =
        decisions(&a, &p, "not_kept").into_iter().filter(|d| d.starts_with("List<i32>")).collect();
    assert_eq!(not_kept.len(), 3, "{not_kept:?}");
    for (d, ctor) in not_kept.iter().zip(["Sent", "Maybe", "Twice"]) {
        assert!(d.contains("heap") && d.contains(ctor), "not_kept: {d}");
    }
    for f in ["by_ctor", "by_literal", "local_ctor", "not_kept"] {
        assert!(body(&a, &p, f).demoted().is_empty(), "the check refused a placement in `{f}`");
    }
}

/// A plain part of a local read as an `if`'s or a `switch`'s value owns nothing, so it takes
/// nothing from the local, which stays in its region (T-0669); a part that owns memory read
/// the same way is moved out of it, and the local goes where the `let` keeping the value
/// does (T-0670).
#[test]
fn a_plain_part_read_as_a_block_value_leaves_its_local_in_place() {
    let a = analyse(
        r#"
struct Game {
    pub bricks: List<i32>
    pub score:  i32 = 0
}
fn play(seed: i32) -> Game {
    let mut g = Game{ bricks: List<i32>() }
    for i in 0..seed {
        g.bricks.push(i)
    }
    g.score = seed * 10
    return g
}
fn by_if(a: i32, b: i32) -> i32 {
    let x = play(a)
    let y = play(b)
    let high = if x.score > y.score { x.score } else { y.score }
    return high + x.bricks.len() as i32
}
fn by_switch(k: i32) -> i32 {
    let x = play(k)
    let pick = switch k {
        case 0 { 0 }
        default { x.score }
    }
    return pick + x.bricks.len() as i32
}
fn owning_part(a: i32) -> usize {
    let x = play(a)
    let kept = if a > 0 { x.bricks } else { List<i32>() }
    return kept.len()
}
fn main() {
    println!("{} {} {}", by_if(3, 4), by_switch(2), owning_part(2))
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    assert_eq!(decisions(&a, &p, "by_if"), ["play: region: `by_if`", "play: region: `by_if`"]);
    assert_eq!(decisions(&a, &p, "by_switch"), ["play: region: `by_switch`"]);
    assert_eq!(
        decisions(&a, &p, "owning_part"),
        ["play: region: `owning_part`", "List<i32>: region: `owning_part`"]
    );
    for f in ["by_if", "by_switch", "owning_part"] {
        assert!(body(&a, &p, f).demoted().is_empty(), "the check refused a placement in `{f}`");
    }
}

/// `format!`'s text is the macro's value, so it is placed by where that value goes, although
/// C++ builds it inside a lambda; and the check alone refuses each wrong placement of it.
#[test]
fn a_formatted_string_goes_where_the_macro_value_goes() {
    let a = analyse(
        r#"
struct Store {
    pub name: String
}
fn kept(n: i32) -> usize {
    let s = format!("n = {}", n)
    return s.byte_len()
}
fn per_pass(n: i32) -> usize {
    let mut total: usize = 0
    for i in 0..n {
        let s = format!("{}", i)
        total += s.byte_len()
    }
    return total
}
fn made(n: i32) -> String {
    return format!("made {}", n)
}
fn pushed(names: &mut List<String>, n: i32) kills names@items {
    let s = format!("{}", n)
    names.push(s)
}
fn named(store: &mut Store, n: i32) kills store.name {
    store.name = format!("{}", n)
}
fn reassigned(n: i32) -> usize {
    let mut s = String()
    for i in 0..n {
        s = format!("{}", i)
    }
    return s.byte_len()
}
fn lent(n: i32) -> usize {
    return format!("{}", n).byte_len()
}
fn main() {
    let mut names = List<String>()
    pushed(&mut names, 1)
    let mut store = Store{ name: String() }
    named(&mut store, 2)
    println!("{} {} {} {} {}", kept(1), per_pass(3), made(4), reassigned(5), lent(6))
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    assert_eq!(decisions(&a, &p, "kept"), ["String: region: `kept`"]);
    assert_eq!(
        decisions(&a, &p, "per_pass"),
        ["String: region: each pass of a loop in `per_pass`"]
    );
    assert_eq!(decisions(&a, &p, "made"), ["String: result: where `made`'s caller keeps it"]);
    assert_eq!(decisions(&a, &p, "pushed"), ["String: home: where `names` lives"]);
    assert_eq!(
        decisions(&a, &p, "named"),
        ["String: heap: assigned to `store.name`, which is not a local of this body nor a field of one"]
    );
    assert_eq!(
        decisions(&a, &p, "reassigned")[1],
        "String: heap: assigned to `s` on every pass of a loop"
    );
    // Read and dropped by its statement: a temporary, in the region of its scope (T-0334).
    assert_eq!(decisions(&a, &p, "lent"), ["String: region: `lent`"]);
    for f in ["kept", "per_pass", "made", "lent"] {
        assert!(body(&a, &p, f).demoted().is_empty(), "the check refused a placement in `{f}`");
    }

    let p = place(&a, Proposer::Everything);
    let refused = |f: &str, index: usize, why: &str| {
        let site = sites(&a, &p, f)[index];
        let Decision::Heap { why: found, .. } = &site.decision else {
            panic!("`{f}`: site {index} was placed")
        };
        assert_eq!(found, why, "in `{f}`");
        assert!(body(&a, &p, f).demoted().contains(&site.call), "`{f}`: refused by the check");
    };
    refused("pushed", 0, "passed to `names.push`");
    refused("named", 0, "stored in `store.name`");
    refused("reassigned", 1, "stored in `s`");
    refused("made", 0, "returned");
}

/// A value passed by value to a parameter that stays in the call — the callee only reads,
/// borrows, copies or drops it, or hands it to another such parameter — keeps its caller's
/// region. A parameter returned, stored or handed to one that is kept does not stay, and
/// the check alone withdraws each such claim.
#[test]
fn a_parameter_that_stays_in_the_call_takes_the_callers_region() {
    let a = analyse(
        r#"
struct Holder {
    pub kept: List<i32>

    pub Holder() {
        kept = List<i32>()
    }

    pub fn total(&self, xs: List<i32>) -> usize {
        return xs.len() + self.kept.len()
    }

    pub fn take(&mut self, xs: List<i32>) kills self.kept sends xs to self {
        self.kept = xs
    }
}
fn measure(xs: List<i32>) -> usize {
    let n = xs.len()
    let ys = xs
    return n + ys.len()
}
fn countdown(xs: List<i32>, n: i32) -> usize {
    if n == 0 {
        return xs.len()
    }
    return countdown(xs, n - 1)
}
fn forward(xs: List<i32>) -> usize {
    return measure(xs)
}
fn hand_back(xs: List<i32>) -> List<i32> in xs@home {
    return xs
}
fn hoard(xs: List<i32>, into: &mut List<List<i32>>) kills into@items sends xs to into {
    into.push(xs)
}
fn relay(xs: List<i32>, into: &mut List<List<i32>>) kills into@items sends xs to into {
    hoard(xs, into)
}
fn caller(h: &mut Holder) -> usize kills h.kept {
    let a = List<i32>()
    let b = List<i32>()
    let c = List<i32>()
    let d = List<i32>()
    let mut lists = List<List<i32>>()
    relay(d, &mut lists)
    let e = List<i32>()
    h.take(e)
    return measure(a) + countdown(b, 3) + forward(c) + h.total(List<i32>())
}
fn main() {
    let mut h = Holder()
    println!("{} {}", caller(&mut h), hand_back(List<i32>()).len())
}
"#,
    );
    let res = a.resolution.as_ref().unwrap();
    let hir = a.hir.as_ref().unwrap();
    let owner = |name: &str| {
        hir.bodies()
            .map(|(_, b)| b.owner.clone())
            .find(|o| match o {
                BodyOwner::Fn(s) => {
                    res.symbol(*s).name == name && res.symbol(*s).module != res.prelude
                }
                BodyOwner::Method { name: n, .. } => n == name,
                _ => false,
            })
            .unwrap_or_else(|| panic!("no `{name}`"))
    };
    for proposer in [Proposer::Rules, Proposer::Everything] {
        let p = place(&a, proposer);
        let stays = |f: &str| p.staying().param_stays(&owner(f), 0);
        for f in ["measure", "countdown", "forward", "total"] {
            assert!(stays(f), "{proposer:?}: `{f}`'s parameter stays in the call");
        }
        for f in ["hand_back", "hoard", "relay", "take"] {
            assert!(!stays(f), "{proposer:?}: `{f}`'s parameter leaves the call");
        }
    }
    let p = place(&a, Proposer::Rules);
    assert_eq!(
        decisions(&a, &p, "caller"),
        [
            "List<i32>: region: `caller`",
            "List<i32>: region: `caller`",
            "List<i32>: region: `caller`",
            // Sent by `relay` into `lists`, as its `sends` says (T-0579).
            "List<i32>: region: `caller`",
            "List<List<i32>>: region: `caller`",
            "List<i32>: home: where `h` lives",
            // Lent to `total`, which keeps nothing: a temporary of `caller`'s (T-0334).
            "List<i32>: region: `caller`",
        ]
    );
    assert!(body(&a, &p, "caller").demoted().is_empty(), "the check refused a placement");
}

/// A module of the program's own that the root depends on: `measure` and `forward` keep
/// nothing they are given, `hoard` and `through_value` do, and `Bag::add` keeps what it is
/// given on every call.
const PARTS: &str = r#"
pub fn measure(xs: List<i32>) -> usize {
    return xs.len()
}

pub fn forward(xs: List<i32>) -> usize {
    return measure(xs)
}

pub fn hoard(xs: List<i32>, into: &mut List<List<i32>>) kills into@items sends xs to into {
    into.push(xs)
}

// A function value: nothing says what it does with what it is given.
pub fn through_value(xs: List<i32>) -> usize {
    let f = measure
    return f(xs)
}

pub struct Bag {
    m_items: List<List<i32>>
    tie @items = m_items@items

    pub Bag() {
        m_items = List<List<i32>>()
    }

    pub fn add(&mut self, xs: List<i32>) kills self@items sends xs to self {
        m_items.push(xs)
    }

    pub fn count(&self) -> usize {
        return m_items.len()
    }

    pub fn total(&self, xs: List<i32>) -> usize {
        return xs.len() + m_items.len()
    }
}
"#;

/// The whole pipeline over a workspace whose root is `main` and which depends on a second
/// module of its own, `parts`, holding `parts`. Both must check clean.
fn analyse_two(main: &str, parts: &str) -> Analysis {
    let dir = scratch();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("parts/src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"placement\"\nsources = [\"src/**/*.dz\"]\n\n\
         [dependencies]\nstd = { open = true }\nparts = { path = \"parts\" }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("parts/dazzle.toml"),
        "[module]\nname = \"parts\"\nsources = [\"src/**/*.dz\"]\n\n\
         [dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), main).unwrap();
    std::fs::write(dir.join("parts/src/parts.dz"), parts).unwrap();
    let a = dz_driver::analyse(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!a.diags.has_errors(), "{}", dz_diag::render_to_string(&a.map, &a.diags));
    a
}

/// A by-value parameter's placement is inferred across the program's own modules (T-0142):
/// what is passed to a function of another module that only reads or drops it stays in
/// the caller's region, as within a module, and through a function of the caller's own that
/// hands it on to one; what is passed to one that keeps it goes to the heap. What a method
/// of another module keeps on every call goes into a region its loop does not end.
#[test]
fn a_parameter_that_stays_in_a_call_into_another_module_takes_the_callers_region() {
    let a = analyse_two(
        r#"
import parts::{ forward, hoard, measure, through_value, Bag }

fn relay(xs: List<i32>) -> usize {
    return forward(xs)
}

fn caller() -> usize {
    let a = List<i32>()
    let b = List<i32>()
    let c = List<i32>()
    let d = List<i32>()
    let mut lists = List<List<i32>>()
    hoard(d, &mut lists)
    let e = List<i32>()
    let bag = Bag()
    return measure(a) + forward(b) + relay(c) + through_value(e) + bag.total(List<i32>())
}

fn filled(n: i32) -> usize {
    let mut bag = Bag()
    for _ in 0..n {
        bag.add(List<i32>())
    }
    return bag.count()
}

fn main() {
    println!("{} {}", caller(), filled(3))
}
"#,
        PARTS,
    );
    let res = a.resolution.as_ref().unwrap();
    let hir = a.hir.as_ref().unwrap();
    let owner = |name: &str| {
        hir.bodies()
            .map(|(_, b)| b.owner.clone())
            .find(|o| match o {
                BodyOwner::Fn(s) => {
                    res.symbol(*s).name == name && res.symbol(*s).module != res.prelude
                }
                BodyOwner::Method { name: n, .. } => n == name,
                _ => false,
            })
            .unwrap_or_else(|| panic!("no `{name}`"))
    };
    for proposer in [Proposer::Rules, Proposer::Everything] {
        let p = place(&a, proposer);
        let stays = |f: &str| p.staying().param_stays(&owner(f), 0);
        for f in ["measure", "forward", "relay", "total"] {
            assert!(stays(f), "{proposer:?}: `{f}`'s parameter stays in the call");
        }
        for f in ["hoard", "through_value", "add"] {
            assert!(!stays(f), "{proposer:?}: `{f}`'s parameter leaves the call");
        }
        assert!(p.staying().param_kept(&owner("add"), 0), "{proposer:?}: `add` keeps it");
    }
    let p = place(&a, Proposer::Rules);
    assert_eq!(
        decisions(&a, &p, "caller"),
        [
            "List<i32>: region: `caller`",
            "List<i32>: region: `caller`",
            "List<i32>: region: `caller`",
            // Sent by `hoard` into `lists`, a module's function as this one's (T-0579).
            "List<i32>: region: `caller`",
            "List<List<i32>>: region: `caller`",
            "List<i32>: heap: passed to `through_value`",
            "Bag: region: `caller`",
            "List<i32>: region: `caller`",
        ]
    );
    assert!(body(&a, &p, "caller").demoted().is_empty(), "the check refused a placement");
    // Built on every pass, and kept by `add` on every call into a bag that keeps all it is
    // given, so the region grows no faster than the bag.
    assert_eq!(
        decisions(&a, &p, "filled"),
        ["Bag: region: `filled`", "List<i32>: region: `filled`"]
    );
    assert!(body(&a, &p, "filled").demoted().is_empty(), "the check refused a placement");
}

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
fn main() {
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
fn main() {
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
fn main() {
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
fn main() {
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
fn main() {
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

/// What a call returned holds its parts where it is, so a part taken out of it into something
/// that outlives it keeps it out of the block's region; one only read, or taken out and
/// dropped, does not. A container made empty here is the array alone, so one that hands on
/// what it was given from the heap stays in its region (spec §14.6, T-0784).
#[test]
fn a_part_taken_out_of_what_a_call_returned_goes_where_it_is_kept() {
    let a = analyse(
        r#"
fn make(i: i32) -> List<String> {
    let mut xs = List<String>()
    xs.push(format!("a name long enough for the heap {}", i))
    return xs
}

fn kept() -> usize {
    let mut names = List<String>()
    for i in 0..3 {
        let mut tmp = make(i)
        names.push(tmp.pop() or String())
    }
    return names.len()
}

fn read() -> usize {
    let mut n: usize = 0
    for i in 0..3 {
        let tmp = make(i)
        n += tmp[0].byte_len()
    }
    return n
}

fn dropped() -> usize {
    let mut n: usize = 0
    for i in 0..3 {
        let mut tmp = make(i)
        let last = tmp.pop() or String()
        n += last.byte_len()
    }
    return n
}

fn main() {
    println!("{} {} {}", kept(), read(), dropped())
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    let of = |name: &str| {
        let ds = decisions(&a, &p, name);
        ds.into_iter().find(|d| d.starts_with("make:")).expect("the call of `make`")
    };
    assert!(of("kept").starts_with("make: heap"), "{}", of("kept"));
    for name in ["read", "dropped"] {
        assert_eq!(of(name), format!("make: region: each pass of a loop in `{name}`"));
    }
}

/// `return x.clone()` copies `x`, where `return x` moves it: the copy is built where the caller
/// keeps the result, and `x` in the body's own region, whose release frees it (T-0895).
#[test]
fn a_returned_clone_is_built_where_the_caller_keeps_it() {
    let a = analyse(
        r#"
fn text(i: i32) -> String {
    return format!("a name long enough for the heap {}", i)
}

fn cloned(i: i32) -> String {
    let v = text(i)
    return v.clone()
}

fn main() {
    println!("{}", cloned(1))
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    assert_eq!(
        decisions(&a, &p, "cloned"),
        ["text: region: `cloned`", "a copy of `v`: result: where `cloned`'s caller keeps it",]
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
const CHECK_REFUSES: &[&str] = &[
    "taken_from_regions",
    "drop_ledger",
    "kept_out_of_sight",
    "field_for_kept",
    "array_for_moves_on",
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
        "fn main() {}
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

/// A value stored into a private `List` that its struct empties only all at once is built
/// in the arena the struct keeps for it, reset when the list is cleared (spec §14.6,
/// T-0120): on every pass of a loop, and on only some, since the reset frees what was not
/// stored as well. Anything that could take an element out, or clear the list while a value
/// meant for it is still outside, keeps the heap.
#[test]
fn a_value_stored_into_a_list_emptied_all_at_once_goes_to_its_owners_arena() {
    let a = analyse(
        r#"
struct Command {
    pub label: String
    pub depth: i32 = 0
}

// Emptied only all at once: an arena.
struct Renderer {
    m_commands: List<Command>
    pub drawn: i64 = 0

    tie @commands = m_commands@items, m_commands[*]

    pub Renderer() {}

    pub fn begin(&mut self) kills self@commands {
        m_commands.clear()
    }

    pub fn submit(&mut self, c: Command) kills self@commands sends c to self {
        m_commands.push(c)
    }

    pub fn flush(&mut self) {
        for &c in m_commands {
            drawn += c.label.byte_len() as i64
        }
    }
}

// An element can be taken out.
struct Popper {
    m_items: List<String>

    tie @items = m_items@items, m_items[*]

    pub Popper() {}

    pub fn add(&mut self, s: String) kills self@items sends s to self {
        m_items.push(s)
    }

    pub fn drop_last(&mut self) kills self@items {
        let _ = m_items.pop()
    }
}

// Cleared by the method given the value, which may be in the arena.
struct Eager {
    m_items: List<String>

    tie @items = m_items@items, m_items[*]

    pub Eager() {}

    pub fn replace(&mut self, s: String) kills self@items sends s to self {
        m_items.clear()
        m_items.push(s)
    }
}

// Public: anything may reach it.
struct Open {
    pub items: List<String>
}

fn every_pass(n: i32) -> i64 {
    let mut r = Renderer()
    for _ in 0..n {
        r.begin()
        for i in 0..10 {
            let label = format!("unit {}", i)
            r.submit(Command{ label: label, depth: i })
        }
        r.flush()
    }
    return r.drawn
}

fn some_passes(n: i32) -> i64 {
    let mut r = Renderer()
    for i in 0..n {
        r.begin()
        let label = String::from("maybe")
        if i % 2 == 0 {
            r.submit(Command{ label: label })
        }
    }
    r.flush()
    return r.drawn
}

fn used_between(n: i32) -> i64 {
    let mut r = Renderer()
    for _ in 0..n {
        let label = String::from("early")
        r.begin()
        r.submit(Command{ label: label })
    }
    return r.drawn
}

fn begin_on(r: &mut Renderer) kills r@commands {
    r.begin()
}

fn lent(n: i32) -> i64 {
    let mut r = Renderer()
    for _ in 0..n {
        begin_on(&mut r)
        r.submit(Command{ label: String::from("lent") })
    }
    return r.drawn
}

fn popped(n: i32) {
    let mut p = Popper()
    for _ in 0..n {
        p.add(String::from("popped"))
        p.drop_last()
    }
}

fn eager(n: i32) {
    let mut e = Eager()
    for _ in 0..n {
        e.replace(String::from("eager"))
    }
}

fn open(n: i32) -> usize {
    let mut o = Open{ items: List<String>() }
    for _ in 0..n {
        o.items.clear()
        o.items.push(String::from("open"))
    }
    return o.items.len()
}

fn main() {
    popped(1)
    eager(1)
    println!("{} {} {} {} {}", every_pass(1), some_passes(1), used_between(1), lent(1), open(1))
}
"#,
    );
    let p = a.placements.as_ref().unwrap();
    let res = a.resolution.as_ref().unwrap();
    // Each struct is the type of a local somewhere.
    let ty = |name: &str| {
        a.hir
            .as_ref()
            .unwrap()
            .bodies()
            .flat_map(|(_, b)| b.locals.iter())
            .find_map(|l| match &l.ty {
                dz_hir::ty::Ty::Named { sym, .. } if res.symbol(*sym).name == name => Some(*sym),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no `{name}`"))
    };
    let kept: Vec<&str> = p.arenas().of(ty("Renderer")).iter().map(|f| f.name.as_str()).collect();
    assert_eq!(kept, ["m_commands"], "cleared only all at once");
    for (name, why) in [
        ("Popper", "an element is popped"),
        ("Eager", "cleared by the method given the value"),
        ("Open", "public"),
    ] {
        assert!(p.arenas().of(ty(name)).is_empty(), "`{name}` keeps no arena: {why}");
    }

    let arena = "arena: `r`'s for `m_commands`, reset when it is cleared";
    let last = |f: &str| decisions(&a, p, f).pop().unwrap();
    assert_eq!(last("every_pass"), format!("String: {arena}"), "`format!`'s text, every pass");
    assert_eq!(last("some_passes"), format!("String::from: {arena}"), "stored on some passes");
    // `begin` between building the value and storing it would reset the arena under it.
    assert_eq!(
        last("used_between"),
        "String::from: heap: stored in `r`, used before it is: clearing it there would reset \
         the arena it keeps"
    );
    assert_eq!(
        last("lent"),
        "String::from: heap: stored in `r`, lent as `&mut`: whoever borrows it may clear it \
         and reset the arena it keeps"
    );
    for f in ["popped", "eager", "open"] {
        assert!(last(f).contains("heap: "), "{f}: no arena to go to: {}", last(f));
    }
}

/// An arm's value kept by a `let` and pushed on every pass into a list that keeps
/// everything is built where the list lives: the region check climbs out of the arm to the
/// `switch` and its `let`, as the proposer does, and accepts it (T-0563). It stopped at the
/// arm's value and refused every one, so the roguelike's gear names kept the heap.
#[test]
fn an_arm_value_kept_by_a_let_and_pushed_is_built_where_the_list_lives() {
    let a = analyse(
        r#"
fn named(n: i32) -> List<String> {
    let mut out = List<String>()
    for i in 0..n {
        let name = switch i % 2 {
            case 0 { String("even") }
            default { String("odd") }
        }
        out.push(name)
    }
    return out
}
fn main() {
    println!("{}", named(3).len())
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    assert_eq!(
        decisions(&a, &p, "named"),
        [
            "List<String>: result: where `named`'s caller keeps it",
            "String: result: where `named`'s caller keeps it",
            "String: result: where `named`'s caller keeps it"
        ]
    );
    assert!(body(&a, &p, "named").demoted().is_empty());
}

/// A value stored into a container is built where the container lives, and the region
/// check follows it back out: popped and kept elsewhere, or lent out with the container as
/// `&mut`, it keeps the heap. On every pass of a loop it goes there only when the container
/// keeps everything stored into it (T-0145).
#[test]
fn a_value_stored_into_a_container_is_built_where_it_lives() {
    let a = analyse(
        r#"
struct Store {
    pub names: List<String>
}

fn filled(n: i32) -> usize {
    let mut names = List<String>()
    for _ in 0..n {
        names.push(String::from("x"))
        names.push(format!("{}", n))
    }
    return names.len()
}

fn popped(store: &mut Store) -> usize kills store.names@items {
    let mut names = List<String>()
    names.push(String::from("kept elsewhere"))
    let last = names.pop() or return 0
    store.names.push(last)
    return names.len()
}

fn drained(n: i32) -> usize {
    let mut names = List<String>()
    let mut count: usize = 0
    for _ in 0..n {
        names.push(String::from("pass"))
        let s = names.pop() or return 0
        count += s.byte_len()
    }
    return count
}

fn give(from: &mut List<String>, store: &mut Store) kills from@items, from[*], store.names@items sends from[*] to store {
    let s = from.pop() or return
    store.names.push(s)
}

fn lent(store: &mut Store) -> usize kills store.names@items {
    let mut names = List<String>()
    names.push(String::from("lent"))
    give(&mut names, store)
    return names.len()
}

fn mapped(n: i32) -> usize {
    let mut m = HashMap<i32, String>()
    m.insert(1, String::from("once"))
    for i in 0..n {
        m.insert(i, String::from("may replace"))
    }
    return m.len()
}

fn made() -> List<String> {
    let mut out = List<String>()
    out.push(String::from("made"))
    return out
}

fn tagged(names: &mut List<String>) kills names@items {
    names.push(String::from("the caller's list"))
}

fn main() {
    let mut store = Store{ names: List<String>() }
    tagged(&mut store.names)
    let m = made()
    println!("{} {} {} {} {} {}", filled(3), popped(&mut store), drained(2), lent(&mut store), mapped(2), m.len())
}
"#,
    );
    let p = a.placements.as_ref().unwrap();
    let region = |f: &str| format!("region: `{f}`");
    assert_eq!(
        decisions(&a, p, "filled"),
        [
            format!("List<String>: {}", region("filled")),
            // Built on every pass and stored at once, into a list that keeps it.
            format!("String::from: {}", region("filled")),
            // Built inside the macro, and stored at once as its value (T-0149).
            format!("String: {}", region("filled")),
        ]
    );
    assert_eq!(
        decisions(&a, p, "popped")[1],
        "String::from: heap: given to `store.names`, once taken out of `names`",
        "taken back out and stored where the region cannot follow"
    );
    assert_eq!(
        decisions(&a, p, "drained")[1],
        "String::from: heap: stored in `names` on every pass of a loop",
        "popped in the same loop: the list does not keep it, and the region would grow"
    );
    assert_eq!(decisions(&a, p, "lent")[1], "String::from: heap: handed on by `give` from `names`");
    assert_eq!(
        decisions(&a, p, "mapped"),
        [
            format!("HashMap<i32, String>: {}", region("mapped")),
            format!("String::from: {}", region("mapped")),
            // `insert` may drop the value it replaces, so a loop keeps the heap.
            "String::from: heap: stored in `m` on every pass of a loop".to_owned(),
        ]
    );
    assert_eq!(
        decisions(&a, p, "made"),
        [
            "List<String>: result: where `made`'s caller keeps it",
            "String::from: result: where `made`'s caller keeps it",
        ]
    );
    // The list is the caller's, wherever it is: built where it lives (D-0097).
    assert_eq!(decisions(&a, p, "tagged"), ["String::from: home: where `names` lives"]);
}

const COPIES: &str = r#"
struct Store {
    pub names: List<String>
}

struct Named {
    pub name: String
    pub tags: List<String>
}

impl Clone for Named {
    fn clone(&mut self, other: &Self) {
        name = other.name.clone()
        tags = other.tags.clone()
    }
}

// Placed: a copy pushed into a local list, and one in a struct literal.
fn kept(word: &String, store: &Store) -> usize {
    let mut names = List<String>()
    names.push(word.clone())
    let s = Store{ names: store.names.clone() }
    return names.len() + s.names.len()
}

// The caller's: a copy returned.
fn returned(store: &Store) -> List<String> {
    return store.names.clone()
}

// Heap: pushed into a list the caller lent.
fn stored(word: &String, store: &mut Store) kills store.names@items {
    store.names.push(word.clone())
}

// Heap: a copy made on every pass, kept by a list outside the loop that does not keep it.
fn churned(word: &String, n: i32) -> usize {
    let mut names = List<String>()
    for _ in 0..n {
        names.push(word.clone())
        names.clear()
    }
    return names.len()
}

fn main() {
    let mut store = Store{ names: List<String>() }
    let w = String::from("w")
    stored(&w, &mut store)
    let n = Named{ name: String::from("n"), tags: List<String>() }
    let m = n.clone()
    println!("{} {} {} {}", kept(&w, &store), returned(&store).len(), churned(&w, 2), m.tags.len())
}
"#;

/// A copy is built where it is placed (T-0140): it is a site wherever it is taken by value,
/// decided like any other, and a type's `copy` builds its fields where the copy is placed.
/// With everything proposed, the check alone refuses the wrong ones.
#[test]
fn a_copy_is_built_where_it_is_placed() {
    let a = analyse(COPIES);
    let p = a.placements.as_ref().unwrap();
    assert_eq!(
        decisions(&a, p, "kept"),
        [
            "List<String>: region: `kept`",
            "a copy of `word`: region: `kept`",
            "a copy of `store.names`: region: `kept`",
        ]
    );
    assert_eq!(
        decisions(&a, p, "returned"),
        ["a copy of `store.names`: result: where `returned`'s caller keeps it"]
    );
    // A copy is a value of its own: built where the lent list it goes into lives.
    assert_eq!(decisions(&a, p, "stored"), ["a copy of `word`: home: where `store.names` lives"]);
    assert_eq!(
        decisions(&a, p, "churned")[1],
        "a copy of `word`: heap: stored in `names` on every pass of a loop"
    );
    // `main`'s copy of `n` is a site, and `Named`'s `copy` builds both fields where it is.
    assert!(decisions(&a, p, "main").contains(&"a copy of `n`: region: `main`".to_owned()));
    let res = a.resolution.as_ref().unwrap();
    let copy = p
        .iter()
        .find(|(o, _)| matches!(o, BodyOwner::Copy(s) if res.symbol(*s).name == "Named"))
        .map(|(_, b)| b)
        .expect("`Named`'s copy has sites");
    let labels: Vec<String> =
        copy.sites.iter().map(|s| format!("{}: {}", s.callee, s.decision.label())).collect();
    assert_eq!(
        labels,
        [
            "a copy of `other.name`: result: where `Named`'s copy's caller keeps it",
            "a copy of `other.tags`: result: where `Named`'s copy's caller keeps it",
        ]
    );
    assert!(p.takes_result(&BodyOwner::Copy(res.lookup(res.prelude, "List").unwrap())));

    // Everything proposed: the check alone sends the wrong ones to the heap.
    let all = place(&a, Proposer::Everything);
    assert_eq!(
        decisions(&a, &all, "stored"),
        ["a copy of `word`: heap: passed to `store.names.push`"]
    );
    assert_eq!(decisions(&a, &all, "kept"), decisions(&a, p, "kept"));
}

/// Which types copy into a placement, and how (T-0140).
#[test]
fn which_copies_can_be_placed() {
    let a = analyse(COPIES);
    let (table, res) = (a.table.as_ref().unwrap(), a.resolution.as_ref().unwrap());
    let named = |m: dz_project::ModuleId, name: &str, args: Vec<dz_hir::ty::Ty>| {
        dz_hir::ty::Ty::Named { sym: res.lookup(m, name).unwrap(), args }
    };
    let main = a
        .hir
        .as_ref()
        .unwrap()
        .bodies()
        .find_map(|(_, b)| match b.owner {
            BodyOwner::Fn(s) if res.symbol(s).name == "kept" => Some(res.symbol(s).module),
            _ => None,
        })
        .unwrap();
    let int = dz_hir::ty::Ty::Int(dz_hir::ty::IntTy::I32);
    let string = named(res.prelude, "String", vec![]);
    for (ty, placed) in [
        (named(res.prelude, "List", vec![int.clone()]), true),
        (named(res.prelude, "List", vec![string.clone()]), true),
        (string.clone(), true),
        (named(res.prelude, "HashMap", vec![string.clone(), int.clone()]), true),
        (named(main, "Store", vec![]), true),
        (named(main, "Named", vec![]), true),
        // Move-only, or nothing to place.
        (named(res.prelude, "Box", vec![int.clone()]), false),
        (named(res.prelude, "Vec2", vec![]), false),
    ] {
        assert_eq!(
            placement::placed_copy(table, res, &ty),
            placed,
            "{}",
            dz_check::type_name(res, &ty)
        );
    }
}

/// What T-0149 adds to the loop rule's exception. A map filled under a lookup that found
/// nothing replaces nothing, so it keeps every key it is given. `format!`'s text is stored
/// as the macro's value. A program's own container keeps what its methods store when its
/// ties say they move its elements and drop none. Each case beside one that must still
/// keep the heap.
#[test]
fn a_map_filled_under_a_failed_lookup_keeps_what_it_is_given() {
    let a = analyse(
        r#"
struct Names {
    m_names: List<String>

    tie @names = m_names@items
    tie [*] = m_names[*]

    pub Names() {
        m_names = List<String>()
    }

    pub fn add(&mut self, s: String) kills self@names sends s to self {
        m_names.push(s)
    }

    pub fn clear(&mut self) kills self@names, self[*] {
        m_names.clear()
    }

    pub fn len(&self) -> usize {
        return m_names.len()
    }
}

impl Index<usize> for Names {
    type Output = String

    fn index(&self, i: usize, loc: SourceLocation = #location) -> &String in self@names {
        return m_names[i]
    }
}

struct Pile {
    m_names: List<String>

    // The whole list: a method that kills it may replace it, elements and all.
    tie @all = m_names

    pub Pile() {
        m_names = List<String>()
    }

    // Keeps `s`, and drops everything it kept before.
    pub fn add(&mut self, s: String) kills self@all sends s to self {
        m_names = List<String>()
        m_names.push(s)
    }

    pub fn len(&self) -> usize {
        return m_names.len()
    }
}

fn counted(words: &List<String>) -> usize {
    let mut counts = HashMap<String, i32>()
    for &w in words {
        let word = w.as_str()
        if let &mut n = counts.get_mut_str(word) {
            n += 1
        } else {
            counts.insert(String(word), 1)
        }
    }
    return counts.len()
}

fn seen(words: &List<String>) -> usize {
    let mut set = HashSet<String>()
    for &w in words {
        let word = w.as_str()
        if !set.contains_str(word) {
            set.insert(String::from(word))
        }
    }
    return set.len()
}

fn other_key(words: &List<String>) -> usize {
    let mut counts = HashMap<String, i32>()
    for &w in words {
        let word = w.as_str()
        if let &mut n = counts.get_mut_str("x") {
            n += 1
        } else {
            counts.insert(String(word), 1)
        }
    }
    return counts.len()
}

fn touched_first(words: &List<String>) -> usize {
    let mut counts = HashMap<String, i32>()
    for &w in words {
        let word = w.as_str()
        if let &mut n = counts.get_mut_str(word) {
            n += 1
        } else {
            counts.insert(String::from("first"), 0)
            counts.insert(String(word), 1)
        }
    }
    return counts.len()
}

fn formatted(n: i32) -> usize {
    let mut names = List<String>()
    for i in 0..n {
        names.push(format!("{}", i))
    }
    return names.len()
}

fn owned_names(n: i32) -> usize {
    let mut names = Names()
    for _ in 0..n {
        names.add(String::from("kept"))
    }
    return names.len()
}

fn own_cleared(n: i32) -> usize {
    let mut names = Names()
    for _ in 0..n {
        names.add(String::from("cleared"))
        names.clear()
    }
    return names.len()
}

fn piled(n: i32) -> usize {
    let mut pile = Pile()
    for _ in 0..n {
        pile.add(String::from("piled"))
    }
    return pile.len()
}

fn main() {
    let mut words = List<String>()
    words.push(String::from("a"))
    println!("{} {} {} {}", counted(&words), seen(&words), other_key(&words), touched_first(&words))
    println!("{} {} {} {}", formatted(2), owned_names(2), own_cleared(2), piled(2))
}
"#,
    );
    let p = a.placements.as_ref().unwrap();
    let last = |f: &str| decisions(&a, p, f).last().cloned().unwrap();
    assert_eq!(last("counted"), "String: region: `counted`", "an insert under a failed lookup");
    assert_eq!(last("seen"), "String::from: region: `seen`", "an insert under `!contains`");
    assert_eq!(
        last("other_key"),
        "String: heap: stored in `counts` on every pass of a loop",
        "the lookup asks for another key"
    );
    assert_eq!(
        decisions(&a, p, "touched_first")[1..],
        [
            "String::from: heap: stored in `counts` on every pass of a loop",
            "String: heap: stored in `counts` on every pass of a loop",
        ],
        "the map is changed before the insert"
    );
    assert_eq!(last("formatted"), "String: region: `formatted`", "`format!`'s text, stored");
    assert_eq!(
        last("owned_names"),
        "String::from: region: `owned_names`",
        "`kills self@names` drops none"
    );
    assert_eq!(
        last("own_cleared"),
        "String::from: heap: stored in `names` on every pass of a loop",
        "`clear` kills `self[*]`"
    );
    assert_eq!(
        last("piled"),
        "String::from: heap: stored in `pile` on every pass of a loop",
        "`@all` reaches the elements"
    );
}

/// r90's examples of a drop that only frees, worked out per type instance from the drop
/// bodies themselves (T-0118).
#[test]
fn a_drop_only_frees_when_its_body_does_nothing_but_free() {
    let a = analyse("fn main() {}\n");
    let (hir, table, res) =
        (a.hir.as_ref().unwrap(), a.table.as_ref().unwrap(), a.resolution.as_ref().unwrap());
    let d = dz_flow::release::Drops::new(hir, table, res);
    let named = |name: &str, args: Vec<dz_hir::ty::Ty>| dz_hir::ty::Ty::Named {
        sym: res.lookup(res.prelude, name).unwrap_or_else(|| panic!("no `{name}` in std")),
        args,
    };
    let int = dz_hir::ty::Ty::Int(dz_hir::ty::IntTy::I32);
    let string = named("String", vec![]);
    for (ty, frees) in [
        (named("List", vec![int.clone()]), true),
        (named("List", vec![string.clone()]), true),
        (string.clone(), true),
        (named("HashMap", vec![int.clone(), int.clone()]), true),
        (named("HashMap", vec![string.clone(), int.clone()]), true),
        (named("Box", vec![string.clone()]), true),
        // It closes a handle; it changes a count other owners see.
        (named("File", vec![]), false),
        (named("Rc", vec![int.clone()]), false),
        (named("List", vec![named("File", vec![])]), false),
        // It writes what it holds out before it goes.
        (named("Formatter", vec![]), false),
    ] {
        assert_eq!(d.only_frees(&ty), frees, "{}", dz_check::type_name(res, &ty));
    }
}

/// A drop is skipped only when the region's release frees everything the value owns: the
/// value was built whole in the region, owns nothing that came from elsewhere, and nothing
/// replaced it or a part of it since (T-0118).
#[test]
fn a_drop_is_skipped_only_when_its_region_frees_everything() {
    let a = analyse(
        r#"
struct Bag {
    pub items: List<i32>
    pub label: String

    pub Bag(n: i32) {
        items = List<i32>()
        for i in 0..n {
            items.push(i)
        }
        label = String::from("bag")
    }
}

struct Taken {
    pub items: List<i32>

    // Holds what it is given, which was built wherever its caller built it.
    pub Taken(items: List<i32>) {
        self.items = items
    }
}

struct Noisy {
    pub items: List<i32>

    pub Noisy() {
        items = List<i32>()
    }
}

impl Drop for Noisy {
    fn drop(&mut self) {
        println!("dropped {}", items.len())
    }
}

struct Half {
    pub built: List<i32>
    pub given: List<i32> = List<i32>()
}

fn reset(s: &mut String) kills s {
    s = String::from("on the heap")
}

fn pass_on(x: String) -> String in x@home {
    return x
}

fn fresh() -> String {
    let mut s = String::from("fresh")
    s.push_str("!")
    return s
}

fn skipped() -> usize {
    let mut xs = List<i32>()
    xs.push(1)
    let s = String::from("abc")
    let mut m = HashMap<i32, i32>()
    m.insert(1, 2)
    let b = Bag(3)
    let f = fresh()
    let mut n: usize = 0
    for _ in 0..3 {
        let t = String::from("each pass")
        n += t.byte_len()
    }
    // Everything put into it was built in its region (T-0145).
    let mut names = List<String>()
    for _ in 0..3 {
        names.push(String::from("each pass, kept"))
    }
    let one = String::from("one")
    names.push(one)
    return xs.len() + s.byte_len() + m.len() + b.items.len() + f.byte_len() + n + names.len()
}

fn kept() -> usize {
    let mut names = List<String>()
    names.push(pass_on(String::from("built on the heap")))
    let mut grown = List<String>()
    grown.push(String::from("in the region"))
    grown.resize(4)
    let key = List<i32>()
    let mut keyed = HashMap<List<i32>, i32>()
    keyed.insert(key.clone(), 1)
    let mut a = String::from("a")
    a = String::from("b")
    let mut r = String::from("r")
    reset(&mut r)
    let c = pass_on(String::from("c"))
    let t = Taken(List<i32>())
    let noisy = Noisy()
    let h = Half{ built: List<i32>() }
    return names.len() + grown.len() + keyed.len() + a.byte_len() + r.byte_len() + c.byte_len() + t.items.len() +
        noisy.items.len() + h.built.len()
}

fn main() {
    println!("{} {}", skipped(), kept())
}
"#,
    );
    let p = a.placements.as_ref().unwrap();
    let skipped = |name: &str| -> Vec<String> {
        sites(&a, p, name).iter().filter(|s| s.drop_skipped).map(|s| s.callee.clone()).collect()
    };
    assert_eq!(
        skipped("skipped"),
        [
            "List<i32>",
            "String::from",
            "HashMap<i32, i32>",
            "Bag",
            "fresh",
            "String::from",
            "List<String>",
            // `one`, moved into the list: nothing is left for its drop.
            "String::from"
        ],
        "{:?}",
        decisions(&a, p, "skipped")
    );
    // Holds a string built on the heap; grown with elements `resize` builds itself; given a
    // copy of `key` as its key, which is in the region (T-0140) but not built by a function
    // that builds everything there, so its drop is kept;
    // replaced; handed on as `&mut`; built from a value the callee was given; a constructor
    // that keeps its argument; a drop that prints; a field left to its default.
    // Only `key`, which is copied from and keeps its own memory, skips its drop.
    assert_eq!(skipped("kept"), ["List<i32>"], "{:?}", decisions(&a, p, "kept"));
    // Each of them is in the region all the same, the copy of `key` too: it is the drop that
    // is kept, not the heap. `Half{…}` is a site of its own, since its omitted field's
    // default is built where the literal is placed (T-0398), and so is each string given to
    // `pass_on`, whose result is in its argument's home (T-0579), and the list given to
    // `Taken`, whose constructor makes it a field (T-0671).
    let regions = sites(&a, p, "kept")
        .iter()
        .filter(|s| matches!(s.decision, Decision::Region { .. }))
        .count();
    assert_eq!(regions, 18, "{:?}", decisions(&a, p, "kept"));
    let labels: Vec<String> = sites(&a, p, "skipped").iter().map(|s| s.label()).collect();
    assert_eq!(labels[0], "region: `skipped`; drop skipped");
}

/// A drop is skipped through what T-0118 left unfollowed (T-0147): a value lent as `&mut`
/// to a function that keeps it, followed through the calls it hands it on to; a value a
/// trait's method builds, when the implementation a call runs builds whole; and a value in
/// a generic body, decided per instance. Each keeps its drop when the callee replaces what
/// it was lent, through another call too, when an implementation does not build whole or
/// inherits the trait's default, and when a generic function hands back a container its
/// body cannot see holds values that own memory.
#[test]
fn a_drop_is_skipped_through_calls_traits_and_generic_bodies() {
    let a = analyse(
        r#"
fn fill(xs: &mut List<i32>, n: i32) kills xs@items {
    for i in 0..n {
        xs.push(i)
    }
}

// Handed on, as the parameter itself and as `&mut` of it, to a function that keeps it, and
// to itself.
fn fill_more(xs: &mut List<i32>, n: i32) kills xs@items {
    fill(xs, n)
    fill(&mut xs, n)
    if n > 0 {
        fill_more(xs, n - 1)
    }
}

fn reset(xs: &mut List<i32>) kills xs {
    xs = List<i32>()
}

fn reset_through(xs: &mut List<i32>) kills xs {
    reset(xs)
}

struct Bag {
    pub items: List<i32>
    pub label: String
}

fn relabel(b: &mut Bag) kills b {
    b.label = String::from("on the heap")
}

fn grow(b: &mut Bag) kills b {
    b.items.push(1)
    b.label.push_str(" and more")
}

// Whole: what it lends is kept.
fn filled(n: i32) -> List<i32> {
    let mut xs = List<i32>()
    fill_more(&mut xs, n)
    return xs
}

trait Source {
    fn items(&self, n: i32) -> List<i32>
}

struct Counting {
    pub step: i32
}

impl Source for Counting {
    fn items(&self, n: i32) -> List<i32> {
        let mut out = List<i32>()
        for i in 0..n {
            out.push(i * step)
        }
        return out
    }
}

struct Doubling {
    pub step: i32
}

impl Source for Doubling {
    fn items(&self, n: i32) -> List<i32> {
        return filled(n * 2)
    }
}

trait Cached {
    fn values(&self) -> List<i32> {
        return List<i32>()
    }
}

struct Plain {
    pub n: i32
}

impl Cached for Plain {}

struct Through {
    pub n: i32
}

fn heap_list(n: i32) -> List<i32> {
    return List<i32>(n as usize)
}

fn retold(s: &mut String) kills s {
    s = String::from("on the heap")
}

// What it returns was replaced by a function it lent it to, on the heap.
fn rebuilt(n: i32) -> String {
    let mut s = String::from("built")
    retold(&mut s)
    return s
}

struct Labelled<T> {
    pub label: String
    pub v: T
}

// A `Self` in the default's body, which there owns nothing and in `Tag`'s copy is a
// `String` cloned on the heap.
trait Twin : Clone {
    fn twin(&self) -> Labelled<Self> {
        return Labelled<Self>{ label: String::from("twin"), v: self.clone() }
    }
}

struct Tag {
    pub text: String
}

impl Clone for Tag {
    fn clone(&mut self, other: &Tag) {
        text = other.text.clone()
    }
}

impl Twin for Tag {}

impl Cached for Through {
    fn values(&self) -> List<i32> {
        let make: fn(i32) -> List<i32> = heap_list
        return make(n)
    }
}

fn by_count<T: Source>(source: &T) -> usize {
    let xs = source.items(3)
    return xs.len()
}

fn gathered<T>(first: T) -> usize {
    let mut tmp = List<T>()
    tmp.push(first)
    return tmp.len()
}

fn reset_any<T>(xs: &mut List<T>) kills xs {
    xs = List<T>()
}

fn kept_in_generic<T>(first: T) -> usize {
    let mut tmp = List<T>()
    tmp.push(first)
    reset_any(&mut tmp)
    return tmp.len()
}

fn one<T>(x: T) -> List<T> in x@home {
    let mut l = List<T>()
    l.push(x)
    return l
}

fn skipped() -> usize {
    let mut xs = List<i32>()
    fill_more(&mut xs, 3)
    let mut b = Bag{ items: List<i32>(), label: String::from("bag") }
    grow(&mut b)
    let made = filled(4)
    let c = Counting{ step: 2 }
    let counted = c.items(5)
    let d = Doubling{ step: 1 }
    let doubled = d.items(2)
    let numbers = one(1)
    let p = Plain{ n: 1 }
    let plain = p.values()
    let t = Through{ n: 2 }
    let through = t.values()
    return xs.len() + b.items.len() + made.len() + counted.len() + doubled.len() +
        numbers.len() + by_count(&c) + gathered(1) + plain.len() + through.len()
}

fn kept(s: String, tag: &Tag) -> usize {
    let mut ys = List<i32>()
    reset_through(&mut ys)
    let mut b = Bag{ items: List<i32>(), label: String::from("bag") }
    relabel(&mut b)
    let pass: fn(i32) -> String = rebuilt
    let passed = pass(1)
    let twins = tag.twin()
    let texts = one(s)
    return ys.len() + b.items.len() + passed.byte_len() + twins.v.text.byte_len() +
        texts.len() + kept_in_generic(1)
}

fn main() {
    let tag = Tag{ text: String::from("tag") }
    println!("{} {}", skipped(), kept(String::from("x"), &tag))
}
"#,
    );
    let p = a.placements.as_ref().unwrap();
    let skipped = |name: &str| -> Vec<String> {
        sites(&a, p, name).iter().filter(|s| s.drop_skipped).map(|s| s.callee.clone()).collect()
    };
    // `filled` builds what it returns in a value it lends, so it is whole; `d.items` returns
    // what `filled` builds; `one(1)` is a `List<i32>`, which holds nothing that owns memory;
    // `p.values` runs the trait's default, whose copy is placed as the trait's body is, and
    // `t.values` returns what a function value built, which only `heap_list` can be (T-0340).
    assert_eq!(
        skipped("skipped"),
        [
            "List<i32>",
            "List<i32>",
            "String::from",
            "filled",
            "c.items",
            "d.items",
            "one",
            "p.values",
            "t.values"
        ],
        "{:?}",
        decisions(&a, p, "skipped")
    );
    // Replaced by a function it was handed on to; an owning field assigned; built by a
    // function value that may be `rebuilt`, whose result was replaced on the heap; by a trait's
    // default holding a `Self`, which its body cannot see owns a `String`; a
    // `List<String>` from a generic function, holding the `String` it was given. Each is in
    // the region all the same: it is the drop that is kept.
    assert_eq!(skipped("kept"), Vec::<String>::new(), "{:?}", decisions(&a, p, "kept"));
    let regions = sites(&a, p, "kept")
        .iter()
        .filter(|s| matches!(s.decision, Decision::Region { .. }))
        .count();
    assert_eq!(regions, 6, "{:?}", decisions(&a, p, "kept"));
    // Decided per instance: `List<i32>` skips its drop, `List<String>` keeps it, which the
    // instance's code says (`tests/run/region_skipped_drops`).
    let labels: Vec<String> = sites(&a, p, "gathered").iter().map(|s| s.label()).collect();
    assert_eq!(
        labels,
        ["region: `gathered`; drop skipped in an instance whose drop only frees"],
        "{:?}",
        decisions(&a, p, "gathered")
    );
    let generic = body(&a, p, "gathered");
    assert!(generic.sites.iter().all(|s| s.per_instance));
    // A generic body's value replaced through a `&mut` keeps its drop in every instance.
    assert_eq!(skipped("kept_in_generic"), Vec::<String>::new());
}

/// A tree of `Box`es built whole in a region skips its drop (T-0218): a union whose payloads
/// are boxes of itself, built by functions that build their results from each other's (a
/// greatest fixpoint), from a local grown from itself, through `or`, and taken apart by a
/// tuple `let`. It keeps its drop when a box holds a value from elsewhere, when its local is
/// `mut`, so a `&mut` could reach inside, and when what a box holds may be a derived type.
#[test]
fn a_tree_of_boxes_skips_its_drop_when_built_whole() {
    let a = analyse(
        r#"
union Node {
    Leaf { value: i32 }
    Pair { l: Box<Node>, r: Box<Node> }
}

fn size(n: &Node) -> i32 {
    switch n {
        case Leaf(&leaf) {
            return leaf.value * 0 + 1
        }
        case Pair(&p) {
            return size(p.l or unreachable) + size(p.r or unreachable)
        }
    }
}

fn leaf(v: i32) -> Node {
    return Node::Leaf{ value: v }
}

// Recursive, and through each other.
fn even(depth: i32) -> Node {
    if depth == 0 {
        return leaf(0)
    }
    let l = odd(depth - 1)
    let r = odd(depth - 1)
    return Node::Pair{ l: Box<Node>(l), r: Box<Node>(r) }
}

fn odd(depth: i32) -> Node {
    if depth == 0 {
        return leaf(1)
    }
    return even(depth - 1)
}

// Grown from itself, as a parser's left-associative loop is.
fn chain(n: i32) -> Node {
    let mut acc = leaf(0)
    for i in 0..n {
        acc = Node::Pair{ l: Box<Node>(acc), r: Box<Node>(leaf(i)) }
    }
    return acc
}

fn grown(n: i32) !-> Node {
    if n < 0 {
        return error(1, "negative")
    }
    return even(n)
}

fn named(n: i32) !-> (i32, Node) {
    let t = grown(n) or return
    return (n, t)
}

fn skipped() -> i32 {
    let t = even(3)
    let c = chain(4)
    let b = Box<Node>(odd(2))
    let (k, n) = named(2) or {
        return 0
    }
    // A box of plain data is its allocation alone.
    let plain = Box<Plain>(Plain{ n: 1 })
    return size(&t) + size(&c) + size(b or unreachable) + k + size(&n) + (plain or unreachable).n
}

struct Shape {
    pub n: i32 = 0

    pub virtual fn area(&self) -> i32 {
        return 0
    }
}

struct Plain {
    pub n: i32 = 0
}

struct Circle : Shape {
    pub r: List<i32>
}

fn wrap(given: Node) -> i32 {
    // What the box holds was built by the caller, wherever that was.
    let b = Box<Node>(given)
    return size(b or unreachable)
}

fn kept() -> i32 {
    // `mut`: a `&mut` could put a box from elsewhere inside it.
    let mut t = even(2)
    // A `Box<Shape>` may hold a `Circle`, whose list is not a `Shape`'s: `Shape` has a
    // vtable, so a `Box<Circle>` converts to one (D-0104).
    let s = Box<Shape>(Shape{})
    return size(&t) + wrap(leaf(1)) + (s or unreachable).n
}

fn main() {
    println!("{} {}", skipped(), kept())
}
"#,
    );
    let p = a.placements.as_ref().unwrap();
    let skipped = |name: &str| -> Vec<String> {
        sites(&a, p, name).iter().filter(|s| s.drop_skipped).map(|s| s.callee.clone()).collect()
    };
    assert_eq!(
        skipped("skipped"),
        ["even", "chain", "Box<Node>", "odd", "named", "Box<Plain>"],
        "{:?}",
        decisions(&a, p, "skipped")
    );
    assert_eq!(skipped("kept"), [] as [&str; 0], "{:?}", decisions(&a, p, "kept"));
    assert_eq!(skipped("wrap"), [] as [&str; 0], "{:?}", decisions(&a, p, "wrap"));
}

/// `format!`'s value is the text it builds, so it is a site built whole wherever that text
/// was placed (T-0147): held in a `let`, stored into a container, or returned by a function
/// a caller then holds. Replacing the text afterwards keeps its drop, as for any value.
#[test]
fn format_text_is_built_whole_where_it_is_placed() {
    let a = analyse(
        r#"
fn made(n: i32) -> String {
    return format!("made {}", n)
}

fn held(n: i32) -> usize {
    let line = format!("line {}", n)
    let m = made(n)
    return line.byte_len() + m.byte_len()
}

// The user's example in T-0147: everything in `strings` is `format!`'s text but one
// `String(…)`, all built in its region.
fn create_strings() -> String {
    let mut strings: List<String> = List<String>()
    for i in 0..1000 {
        strings.push(format!("String number {}", i))
    }
    let selected: &mut String = &mut strings[500]
    selected.push_str(" - modified!")
    strings[100].push_str(" - changed too")
    println!("{}", selected)
    strings.push(String("One more string"))
    return strings[500].clone()
}

fn replaced(n: i32) -> usize {
    let mut line = format!("line {}", n)
    line = String::from("on the heap")
    return line.byte_len()
}

fn main() {
    println!("{} {} {}", held(1), create_strings(), replaced(2))
}
"#,
    );
    let p = a.placements.as_ref().unwrap();
    let skipped = |name: &str| -> Vec<String> {
        sites(&a, p, name).iter().filter(|s| s.drop_skipped).map(|s| s.callee.clone()).collect()
    };
    assert_eq!(skipped("held"), ["String", "made"], "{:?}", decisions(&a, p, "held"));
    assert_eq!(
        skipped("create_strings"),
        ["List<String>"],
        "{:?}",
        decisions(&a, p, "create_strings")
    );
    assert_eq!(skipped("replaced"), [] as [&str; 0], "{:?}", decisions(&a, p, "replaced"));
}

/// `xs[i]` on a `let mut` container is `index_mut` even for a read (§11.2), so what is done
/// with the `&mut` element it hands back decides whether the container's drop is skipped
/// (T-0208): reading it, formatting it, a non-owning part assigned and the element's own
/// methods leave everything in the region, and so does a `let` or a `for &mut` binding that
/// holds the `&mut` and only does those (T-0209); assigning it or an owning part, directly
/// or through such a local, and `&mut` of it handed on keep the drop.
#[test]
fn an_indexed_container_skips_its_drop_unless_an_element_is_replaced() {
    let a = analyse(
        r#"
struct Unit {
    pub hp: i32
    pub name: String
}

fn reset(s: &mut String) kills s {
    s = String::from("on the heap")
}

fn read() -> usize {
    let mut xs = List<String>()
    for _ in 0..3 {
        xs.push(String::from("x"))
    }
    return xs[1].byte_len()
}

fn grown() -> usize {
    let mut xs = List<String>()
    xs.push(String::from("x"))
    xs[0].push_str("y")
    return xs.len()
}

fn printed() {
    let mut xs = List<String>()
    xs.push(String::from("x"))
    println!("{}", xs[0])
}

fn compared(o: &String) -> bool {
    let mut xs = List<String>()
    xs.push(String::from("x"))
    return xs[0].eq(o)
}

fn parts() -> i32 {
    let mut us = List<Unit>()
    us.push(Unit{ hp: 1, name: String::from("u") })
    us[0].hp = 3
    us[0].hp += 1
    us[0].name.push_str("!")
    return us[0].hp
}

fn assigned(s: String) -> usize {
    let mut xs = List<String>()
    xs.push(String::from("x"))
    xs[0] = s
    return xs.len()
}

fn through_a_ref(s: String) -> usize {
    let mut xs = List<String>()
    xs.push(String::from("x"))
    let r = &mut xs[0]
    r = s
    return xs.len()
}

fn handed_on() -> usize {
    let mut xs = List<String>()
    xs.push(String::from("x"))
    reset(&mut xs[0])
    return xs.len()
}

fn part_assigned(s: String) -> usize {
    let mut us = List<Unit>()
    us.push(Unit{ hp: 1, name: String::from("u") })
    us[0].name = s
    return us.len()
}

fn part_handed_on() -> usize {
    let mut us = List<Unit>()
    us.push(Unit{ hp: 1, name: String::from("u") })
    reset(&mut us[0].name)
    return us.len()
}

// A local holding the element's `&mut` is the element, followed through its uses (T-0209).
fn held_in_a_let() -> usize {
    let mut xs = List<String>()
    xs.push(String::from("x"))
    let r = &mut xs[0]
    r.push_str("y")
    let m = &mut xs[0]
    println!("{}", m)
    return xs.len() + r.byte_len()
}

fn walked() -> usize {
    let mut xs = List<String>()
    xs.push(String::from("x"))
    for &mut s in xs {
        s.push_str("!")
    }
    return xs.len()
}

fn replaced_through_a_let(s: String) -> usize {
    let mut xs = List<String>()
    xs.push(String::from("x"))
    let r = &mut xs[0]
    r = s
    return xs.len()
}

fn replaced_while_walked() -> usize {
    let mut xs = List<String>()
    xs.push(String::from("x"))
    for &mut s in xs {
        reset(s)
    }
    return xs.len()
}

// An element of an element, read as a number.
fn nested() -> usize {
    let mut nest = List<List<i32>>()
    nest.push(List<i32>())
    nest[0].push(1)
    return nest[0][0] as usize
}

// `Sort::sort`, found in `List`'s implementation of it, moves only elements it had.
fn sorted() -> usize {
    let mut xs = List<String>()
    xs.push(String::from("b"))
    xs.push(String::from("a"))
    xs.sort()
    return xs.len()
}

// `append` moves in another list's elements, which were built elsewhere.
fn appended(other: &mut List<String>) -> usize kills other@items, other[*] {
    let mut xs = List<String>()
    xs.push(String::from("x"))
    xs.append(other)
    return xs.len()
}

fn main() {
    let o = String::from("x")
    println!("{} {} {} {}", read(), grown(), compared(&o), parts())
    printed()
    println!("{} {} {}", assigned(String::from("a")), through_a_ref(String::from("b")), handed_on())
    println!("{} {} {}", part_assigned(String::from("c")), part_handed_on(), held_in_a_let())
    println!("{} {} {}", walked(), replaced_through_a_let(String::from("d")), replaced_while_walked())
    let mut other = List<String>()
    println!("{} {} {}", nested(), sorted(), appended(&mut other))
}
"#,
    );
    let p = a.placements.as_ref().unwrap();
    let skipped = |name: &str| -> Vec<String> {
        sites(&a, p, name).iter().filter(|s| s.drop_skipped).map(|s| s.callee.clone()).collect()
    };
    for name in ["read", "grown", "printed", "compared", "sorted", "held_in_a_let", "walked"] {
        assert_eq!(skipped(name), ["List<String>"], "{name}: {:?}", decisions(&a, p, name));
    }
    assert_eq!(skipped("parts"), ["List<Unit>"], "{:?}", decisions(&a, p, "parts"));
    assert_eq!(skipped("nested"), ["List<List<i32>>"], "{:?}", decisions(&a, p, "nested"));
    for name in [
        "assigned",
        "through_a_ref",
        "handed_on",
        "part_assigned",
        "part_handed_on",
        "replaced_through_a_let",
        "replaced_while_walked",
        "appended",
    ] {
        assert!(skipped(name).is_empty(), "{name}: {:?}", decisions(&a, p, name));
    }
}

/// A local that grows from its own old value on every pass of a loop keeps everything each
/// pass makes, so what it is built from goes where the local lives (T-0146): a parser's
/// loop. A local the loop also resets, a pass that may end before its value is moved in,
/// and a local each pass of an outer loop drops while the region outlives that loop, keep
/// the heap. A tuple `let` is followed as a `let` of each part.
#[test]
fn a_value_that_holds_the_one_it_replaces_keeps_its_region() {
    let a = analyse(
        r#"
union Tree {
    Leaf { value: i32 }
    Node { lhs: Box<Tree>, rhs: Box<Tree> }
}

fn leaf(v: i32) -> Tree {
    return Tree::Leaf{ value: v }
}

fn size(t: &Tree) -> i32 {
    return 1
}

fn grown(n: i32) -> Tree {
    let mut t = leaf(0)
    for i in 0..n {
        let next = leaf(i)
        t = Tree::Node{ lhs: Box<Tree>(t), rhs: Box<Tree>(next) }
    }
    return t
}

fn counted(n: i32) -> i32 {
    let mut t = leaf(0)
    for i in 0..n {
        let next = leaf(i)
        t = Tree::Node{ lhs: Box<Tree>(t), rhs: Box<Tree>(next) }
    }
    return size(&t)
}

fn reset(n: i32) -> i32 {
    let mut t = leaf(0)
    for i in 0..n {
        t = Tree::Node{ lhs: Box<Tree>(t), rhs: Box<Tree>(leaf(i)) }
        if i % 10 == 0 {
            t = leaf(0)
        }
    }
    return size(&t)
}

fn skipped(n: i32) -> i32 {
    let mut t = leaf(0)
    for i in 0..n {
        let next = leaf(i)
        if i == 3 {
            continue
        }
        t = Tree::Node{ lhs: Box<Tree>(t), rhs: Box<Tree>(next) }
    }
    return size(&t)
}

fn per_round(n: i32) -> i32 {
    let mut total = 0
    for _ in 0..n {
        let mut t = leaf(0)
        for i in 0..n {
            t = Tree::Node{ lhs: Box<Tree>(t), rhs: Box<Tree>(leaf(i)) }
        }
        total += size(&t)
    }
    return total
}

fn first_big(n: i32) -> Tree {
    for _ in 0..n {
        let mut t = leaf(0)
        for i in 0..n {
            t = Tree::Node{ lhs: Box<Tree>(t), rhs: Box<Tree>(leaf(i)) }
        }
        if size(&t) > 2 {
            return t
        }
    }
    return leaf(0)
}

fn pair(n: i32) -> (i32, Tree) {
    return (n, leaf(n))
}

fn tuples(n: i32) -> i32 {
    let mut total = 0
    for i in 0..n {
        let (k, t) = pair(i)
        total += k + size(&t)
    }
    return total
}

fn main() {
    let t = grown(3)
    let big = first_big(3)
    println!("{} {} {} {} {} {} {}", size(&t), size(&big), counted(3), reset(3), skipped(3),
        per_round(3), tuples(3))
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    let result = |f: &str, callee: &str| format!("{callee}: result: where `{f}`'s caller keeps it");
    // Returned: every node goes where the caller keeps the tree.
    assert_eq!(
        decisions(&a, &p, "grown"),
        [
            result("grown", "leaf"),
            result("grown", "leaf"),
            result("grown", "Box<Tree>"),
            result("grown", "Box<Tree>")
        ]
    );
    // Kept: in the function's own region, through `next` as well.
    assert_eq!(
        decisions(&a, &p, "counted"),
        [
            "leaf: region: `counted`",
            "leaf: region: `counted`",
            "Box<Tree>: region: `counted`",
            "Box<Tree>: region: `counted`"
        ]
    );
    // Reset on some passes: what it held would die while the region grows.
    let every_pass = "heap: assigned to `t` on every pass of a loop";
    assert_eq!(
        decisions(&a, &p, "reset"),
        [
            "leaf: region: `reset`".to_owned(),
            format!("Box<Tree>: {every_pass}"),
            format!("Box<Tree>: {every_pass}"),
            format!("leaf: {every_pass}"),
            format!("leaf: {every_pass}"),
        ]
    );
    // A pass may end before `next` is moved in, dropping it; the nodes built are all kept.
    assert_eq!(
        decisions(&a, &p, "skipped"),
        [
            "leaf: region: `skipped`",
            "leaf: heap: moved to `t` on every pass of a loop",
            "Box<Tree>: region: `skipped`",
            "Box<Tree>: region: `skipped`"
        ]
    );
    // Declared in the outer loop: the region of its pass, which drops it.
    let round = "region: each pass of a loop in `per_round`";
    assert_eq!(
        decisions(&a, &p, "per_round"),
        [
            format!("leaf: {round}"),
            format!("Box<Tree>: {round}"),
            format!("Box<Tree>: {round}"),
            format!("leaf: {round}"),
        ]
    );
    // Returned from inside the outer loop, whose passes drop the tree when it is not: the
    // proposer keeps it from the caller's placement, as the check would (T-0397).
    let refused = "heap: made on every pass of a loop";
    assert_eq!(
        decisions(&a, &p, "first_big"),
        [
            format!("leaf: {refused}"),
            format!("Box<Tree>: {refused}"),
            format!("Box<Tree>: {refused}"),
            format!("leaf: {refused}"),
            result("first_big", "leaf"),
        ]
    );
    assert_eq!(decisions(&a, &p, "tuples"), ["pair: region: each pass of a loop in `tuples`"]);
    for f in ["grown", "counted", "skipped", "per_round", "first_big", "tuples"] {
        assert!(body(&a, &p, f).demoted().is_empty(), "the check refused a placement in `{f}`");
    }
}

/// D-0097, T-0200 stage 4: what a container is lent to says, by its clauses, all that leaves
/// it. A list lent to a function that only reads it keeps what was pushed into it; one lent
/// to a function that may build in it, whose elements another function sends into a list of
/// an outer block, lives in that block's region rather than on the heap.
#[test]
fn a_lent_container_is_placed_by_its_callees_clauses() {
    let a = analyse(
        r#"
fn longest(names: &mut List<String>) -> usize {
    return names.len()
}

fn tag(names: &mut List<String>) kills names@items {
    names.push(String::from("tagged"))
}

fn take_last(from: &mut List<String>, into: &mut List<String>) kills from@items, from[*], into@items sends from[*] to into {
    let s = from.pop() or return
    into.push(s)
}

fn read_only() -> usize {
    let mut names = List<String>()
    names.push(String::from("kept"))
    return longest(&mut names)
}

fn outer() -> usize {
    let mut kept = List<String>()
    {
        let mut lent = List<String>()
        tag(&mut lent)
        take_last(&mut lent, &mut kept)
    }
    return kept.len()
}

fn main() {
    println!("{} {}", read_only(), outer())
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    // Lent to `longest`, whose clauses send nothing out of it: the string stays.
    assert_eq!(
        decisions(&a, &p, "read_only"),
        ["List<String>: region: `read_only`", "String::from: region: `read_only`"]
    );
    // `tag` builds in `lent`'s home and `take_last` sends its elements into `kept`: `lent` is
    // in `kept`'s block's region, which they die with.
    assert_eq!(
        decisions(&a, &p, "outer"),
        ["List<String>: region: `outer`", "List<String>: region: `outer`"]
    );
    assert_eq!(decisions(&a, &p, "tag"), ["String::from: home: where `names` lives"]);
    for f in ["read_only", "outer"] {
        assert!(body(&a, &p, f).demoted().is_empty(), "the check refused a placement in `{f}`");
    }
}

#[test]
fn a_value_built_by_a_let_and_then_stored_goes_where_the_container_lives() {
    let a = analyse(
        r#"
fn built(n: i32) -> usize {
    let mut paths = List<List<i32>>()
    for i in 0..n {
        let mut path = List<i32>()
        for step in 0..4 {
            path.push(i + step)
        }
        paths.push(path)
    }
    return paths.len()
}

fn skipped(n: i32) -> usize {
    let mut paths = List<List<i32>>()
    for i in 0..n {
        let mut path = List<i32>()
        path.push(i)
        if i == 3 {
            continue
        }
        paths.push(path)
    }
    return paths.len()
}

fn sometimes(n: i32) -> usize {
    let mut paths = List<List<i32>>()
    for i in 0..n {
        let mut path = List<i32>()
        path.push(i)
        if i % 2 == 0 {
            paths.push(path)
        }
    }
    return paths.len()
}

fn replaced(n: i32) -> usize {
    let mut paths = List<List<i32>>()
    for i in 0..n {
        let mut path = List<i32>()
        path.push(i)
        path = List<i32>()
        paths.push(path)
    }
    return paths.len()
}

fn main() {
    println!("{} {} {} {}", built(3), skipped(3), sometimes(3), replaced(3))
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    // Moved in by the statement after its loop, on every pass: as `paths.push(List())` is.
    assert_eq!(
        decisions(&a, &p, "built"),
        ["List<List<i32>>: region: `built`", "List<i32>: region: `built`"]
    );
    let every_pass = "heap: stored in `paths` on every pass of a loop";
    // A pass may end, or the push not run, while `path` holds the list: it would die in a
    // region that outlives the pass.
    assert_eq!(
        decisions(&a, &p, "skipped"),
        ["List<List<i32>>: region: `skipped`".to_owned(), format!("List<i32>: {every_pass}")]
    );
    assert_eq!(
        decisions(&a, &p, "sometimes"),
        ["List<List<i32>>: region: `sometimes`".to_owned(), format!("List<i32>: {every_pass}")]
    );
    // Replaced before the push: the first list dies on every pass.
    let first = &decisions(&a, &p, "replaced")[1];
    assert!(first.starts_with("List<i32>: heap: "), "{first}");
    for f in ["built", "skipped", "sometimes", "replaced"] {
        assert!(body(&a, &p, f).demoted().is_empty(), "the check refused a placement in `{f}`");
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

/// A `return` or `break` inside a call's argument abandons the call, and what the call held
/// (its receiver, the arguments before) dies with the jump: `n.push(x or return 0)` keeps `n`
/// in its region. The check counted the held receiver as outliving the region, and refused
/// what the proposer placed (T-0138's roguelike, `replay.dz`). A value stored into a binding
/// from outside the block, as in `kept`, is not in the block's region at all.
#[test]
fn a_jump_out_of_a_call_abandons_what_the_call_held() {
    let a = analyse(
        "fn parsed(word: &str) -> i64 {
    let mut n = List<i64>()
    n.push(word.parse_i64() or return 0)
    return n[0]
}

fn each(words: &List<String>) -> usize {
    let mut total: usize = 0
    for &w in words {
        let mut n = List<i64>()
        n.push(w.as_str().parse_i64() or break)
        total += n.len()
    }
    return total
}

fn kept(words: &List<String>, out: &mut List<String>) kills out@items {
    for &w in words {
        let s = String::from(w.as_str())
        out.push(s)
        if w.is_empty() {
            return
        }
    }
}

fn main() {
    let mut ws = List<String>()
    ws.push(String(\"4\"))
    let mut out = List<String>()
    kept(&ws, &mut out)
    println!(\"{} {} {}\", parsed(\"4\"), each(&ws), out.len())
}
",
    );
    let p = place(&a, Proposer::Rules);
    assert_eq!(decisions(&a, &p, "parsed"), ["List<i64>: region: `parsed`"]);
    assert!(body(&a, &p, "parsed").demoted().is_empty());
    assert_eq!(decisions(&a, &p, "each"), ["List<i64>: region: each pass of a loop in `each`"]);
    assert!(body(&a, &p, "each").demoted().is_empty());
    // Not the loop's region, which the `return` leaves: where the list it goes into lives.
    assert_eq!(decisions(&a, &p, "kept"), ["String::from: home: where `out` lives"]);
    assert!(body(&a, &p, "kept").demoted().is_empty());
}

/// A field's default that builds something is built where its struct is placed, as a
/// constructor's body is (T-0398): a literal that leaves such a field out is a site of its
/// own, in a region, a container's home or the caller's placement, and a constructor passes
/// its placement on to the defaults it starts from. A default that builds nothing, `ptr:
/// ^mut u8 = null`, makes no site, and the region check agrees with all of it.
#[test]
fn a_fields_default_is_built_where_its_struct_is_placed() {
    let a = analyse(
        r#"
struct Bin {
    pub items: List<i32> = List<i32>()
    pub names: List<String> = List<String>()
    pub count: i32 = 0
}

struct Made {
    pub items: List<i32> = List<i32>()
    pub n: i32

    pub Made(n: i32) {
        self.n = n
        items.push(n)
    }
}

struct Lazy {
    pub ptr: ^mut u8 = null
}

fn local() -> usize {
    let mut b = Bin{}
    b.items.push(1)
    let m = Made(2)
    let l = Lazy{ ptr: null }
    let given = Bin{ items: List<i32>(), names: List<String>() }
    return b.items.len() + m.items.len() + given.items.len()
}

fn stored(n: i32) -> List<Bin> {
    let mut out = List<Bin>()
    for i in 0..n {
        out.push(Bin{ count: i })
    }
    return out
}

fn made() -> Bin {
    return Bin{ count: 2 }
}

fn main() {
    println!("{} {} {}", local(), stored(3).len(), made().count)
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    assert_eq!(
        decisions(&a, &p, "local"),
        [
            "Bin{…}: region: `local`",
            "Made: region: `local`",
            "List<i32>: region: `local`",
            "List<String>: region: `local`",
        ]
    );
    let stored = decisions(&a, &p, "stored");
    assert_eq!(stored.len(), 2, "{stored:?}");
    assert!(stored.iter().all(|s| s.contains("result: ")), "{stored:?}");
    assert_eq!(decisions(&a, &p, "made"), ["Bin{…}: result: where `made`'s caller keeps it"]);
    for f in ["local", "stored", "made"] {
        assert!(body(&a, &p, f).demoted().is_empty(), "the check refused a placement in `{f}`");
    }
    // Each list default takes the struct's placement; `Lazy`'s and `count`'s build nothing.
    let res = a.resolution.as_ref().unwrap();
    let mut defaults: Vec<String> = p
        .iter()
        .filter_map(|(owner, b)| match owner {
            BodyOwner::FieldDefault { owner, index }
                if res.symbol(*owner).module != res.prelude =>
            {
                Some(
                    b.sites
                        .iter()
                        .map(|s| {
                            format!("{}.{index}: {}", res.symbol(*owner).name, s.decision.label())
                        })
                        .collect::<Vec<_>>(),
                )
            }
            _ => None,
        })
        .flatten()
        .collect();
    defaults.sort();
    assert_eq!(
        defaults,
        [
            "Bin.0: result: where `Bin`'s caller keeps it",
            "Bin.1: result: where `Bin`'s caller keeps it",
            "Made.0: result: where `Made`'s caller keeps it",
        ]
    );
}

/// A value at its default is built as the checker writes it (spec §6.2, D-0115): `let xs:
/// List<i32>` by List's constructor that takes no arguments, a field left without `= …`
/// by the same, and a struct with no constructors as `T{}`. Each is a site, placed as the
/// call or the literal would be, and the region check agrees (T-0398). One of numbers
/// only stays its fields' defaults, and is no site.
#[test]
fn a_value_at_its_default_is_placed_as_its_constructor_would_be() {
    let a = analyse(
        r#"
struct Bare {
    pub items: List<i32>
    pub n: i32
}

struct Made {
    pub items: List<i32>

    pub Made() {}
}

struct Flat {
    pub x: f32
    pub y: f32
}

fn local() -> usize {
    let mut xs: List<i32>
    xs.push(1)
    let mut b: Bare
    b.items.push(2)
    let mut m: Made
    m.items.push(3)
    let f: Flat
    return xs.len() + b.items.len() + m.items.len() + (f.x as usize)
}

fn returned() -> List<i32> {
    let mut out: List<i32>
    out.push(1)
    return out
}

fn main() {
    println!("{} {}", local(), returned().len())
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    assert_eq!(
        decisions(&a, &p, "local"),
        ["List<i32>: region: `local`", "Bare{…}: region: `local`", "Made: region: `local`"]
    );
    assert_eq!(
        decisions(&a, &p, "returned"),
        ["List<i32>: result: where `returned`'s caller keeps it"]
    );
    for f in ["local", "returned"] {
        assert!(body(&a, &p, f).demoted().is_empty(), "the check refused a placement in `{f}`");
    }
}

/// What a block ends with and nothing takes is dropped as its statement ends, so it goes in the
/// block's region, the last statement of a function that returns nothing as much as one with
/// another after it (T-0919). One that is a block's value is still handed out of it.
#[test]
fn an_ignored_last_call_stays_in_its_block() {
    let a = analyse(
        r#"
struct Name {
    pub text: String
}

fn mk() -> Name {
    return Name{ text: String("one") }
}

fn last() {
    mk()
}

fn nested(c: bool) {
    if c {
        mk()
    } else {
        for _ in 0..2 {
            mk()
        }
    }
}

fn handed(c: bool) -> usize {
    let n = if c {
        mk()
    } else {
        Name{ text: String("two") }
    }
    return n.text.byte_len()
}

fn main() {
    last()
    nested(true)
    println!("{}", handed(true))
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    assert_eq!(decisions(&a, &p, "last"), ["mk: region: `last`"]);
    assert_eq!(
        decisions(&a, &p, "nested"),
        ["mk: region: an `if` in `nested`", "mk: region: each pass of a loop in `nested`"]
    );
    assert_eq!(decisions(&a, &p, "handed"), ["mk: region: `handed`", "String: region: `handed`"]);
    for f in ["last", "nested", "handed"] {
        assert!(body(&a, &p, f).demoted().is_empty(), "the check refused a placement in `{f}`");
    }
}

/// A list filled on every pass of a loop and returned inside the value the body returns,
/// `return Json::Object{ members: members }`, keeps every element as `return members` does:
/// its elements go where the caller keeps the result, and the region check agrees (T-0398).
/// Moved anywhere else, it may let elements go, and the loop's values keep the heap. A value
/// held by a `let` and pushed inside a literal, `push(Entry{ key: key, value: v })`, is
/// stored as surely as one pushed alone, an `or return` between them included, which leaves
/// the loop with one value at most; a `continue` between them does not leave it.
#[test]
fn a_list_returned_inside_a_literal_keeps_what_each_pass_stores() {
    let a = analyse(
        r#"
pub enum Failure : u32 {
    Syntax = 1
}

struct Wrap {
    pub xs: List<String>
}

union Tree {
    Leaf { text: String }
    Branch { kids: List<Tree> }
}

struct Entry {
    pub key: String
    pub value: Tree
}

fn check(i: i32) !-> void {
    if i < 0 {
        return error(Failure::Syntax, "negative")
    }
}

fn keyed(n: i32) !-> List<Entry> {
    let mut entries = List<Entry>()
    for i in 0..n {
        let key = format!("key number {} of many", i)
        check(i) or return
        let v = leaf(i) or return
        entries.push(Entry{ key: key, value: v })
    }
    return entries
}

fn skipping(n: i32) -> List<Entry> {
    let mut entries = List<Entry>()
    for i in 0..n {
        let key = format!("key number {} of many", i)
        if i % 2 == 0 {
            continue
        }
        entries.push(Entry{ key: key, value: Tree::Branch{ kids: List<Tree>() } })
    }
    return entries
}

fn plain(n: i32) -> List<String> {
    let mut xs = List<String>()
    for i in 0..n {
        xs.push(format!("item number {} of many", i))
    }
    return xs
}

fn wrapped(n: i32) -> Wrap {
    let mut xs = List<String>()
    for i in 0..n {
        xs.push(format!("item number {} of many", i))
    }
    return Wrap{ xs: xs }
}

fn leaf(n: i32) !-> Tree {
    if n < 0 {
        return error(Failure::Syntax, "negative")
    }
    return Tree::Leaf{ text: format!("leaf number {} of many", n) }
}

fn branch(n: i32) !-> Tree {
    let mut kids = List<Tree>()
    for i in 0..n {
        kids.push(leaf(i) or return)
    }
    return Tree::Branch{ kids: kids }
}

fn handed(n: i32, out: &mut List<Wrap>) kills out@items {
    let mut xs = List<String>()
    for i in 0..n {
        xs.push(format!("item number {} of many", i))
    }
    out.push(Wrap{ xs: xs })
}

fn main() {
    let a = plain(3)
    let b = wrapped(3)
    let c = branch(3) or panic!("no")
    let d = keyed(3) or panic!("no")
    let e = skipping(3)
    let mut out = List<Wrap>()
    handed(3, &mut out)
    println!("{} {} {}", a.len(), b.xs.len(), out.len())
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    for f in ["plain", "wrapped", "branch", "keyed"] {
        let d = decisions(&a, &p, f);
        assert!(d.iter().all(|s| s.contains("result: ")), "`{f}`: {d:?}");
        assert!(body(&a, &p, f).demoted().is_empty(), "the check refused a placement in `{f}`");
    }
    // Moved into a list that outlives the body, not returned: the loop's strings may outlive
    // what the region would hold them for.
    let handed = decisions(&a, &p, "handed");
    assert!(handed[1].contains("heap: "), "{handed:?}");
    // A pass may make the key and go on to the next without storing it.
    let skipping = decisions(&a, &p, "skipping");
    assert!(skipping[1].contains("heap: "), "{skipping:?}");
}
