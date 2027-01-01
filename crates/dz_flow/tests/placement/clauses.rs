//! Where a call's result and arguments go, by the clauses of what is called.

use super::*;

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

on start() {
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
        decisions(&a, p, "on start")[..4],
        [
            "List<String>: region: `on start`",
            "String: region: `on start`",
            "String: region: `on start`",
            "String: region: `on start`",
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

on start() {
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
    for f in ["last", "on start"] {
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
    let main = decisions(&a, &p, "on start");
    assert!(main.contains(&"maybe: region: `on start`".into()), "through `or`: {main:?}");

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
    let main = decisions(&a, &p, "on start");
    assert_eq!(main[0], "evens: region: `on start`");
    assert!(main.contains(&"again: region: `on start`".into()), "{main:?}");
    assert!(main.contains(&"k.fresh: region: `on start`".into()), "{main:?}");
    // Through a trait method and a function value, as by name.
    assert!(main.contains(&"k.make: region: `on start`".into()), "{main:?}");
    assert!(main.contains(&"a function value: region: `on start`".into()), "{main:?}");
    // The arguments: one past each callee's last written parameter.
    let evens_call = sites(&a, &p, "on start")[0];
    assert_eq!(evens_call.arg, 0);
    let fresh_call = sites(&a, &p, "on start").into_iter().find(|s| s.callee == "k.fresh").unwrap();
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

on start() {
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

on start() {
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

on start() {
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
on start() {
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
                // Not a method of `std`'s that has the name too.
                BodyOwner::Method { owner, name: n, .. } => {
                    n == name && res.symbol(*owner).module != res.prelude
                }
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

/// The whole pipeline over a workspace whose root is `on start` and which depends on a second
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

on start() {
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
                // Not a method of `std`'s that has the name too.
                BodyOwner::Method { owner, name: n, .. } => {
                    n == name && res.symbol(*owner).module != res.prelude
                }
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

on start() {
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

on start() {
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

on start() {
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

on start() {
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
