//! Which drops a region makes needless.

use super::*;

/// r90's examples of a drop that only frees, worked out per type instance from the drop
/// bodies themselves (T-0118).
#[test]
fn a_drop_only_frees_when_its_body_does_nothing_but_free() {
    let a = analyse("on start() {}\n");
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

on start() {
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

on start() {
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

on start() {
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

on start() {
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

on start() {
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
    // Reset on some passes: what it held would die while the region grows. Nor can it have two
    // regions used in turn (T-0398): on every pass the new tree holds the old one.
    let every_pass = "heap: held by more than `t` as it is replaced";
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
            "leaf: heap: held by more than `t` as it is replaced",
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
    // Not `skipped`, whose `next` the check alone sees is a part of the old tree by then.
    for f in ["grown", "counted", "per_round", "first_big", "tuples"] {
        assert!(body(&a, &p, f).demoted().is_empty(), "the check refused a placement in `{f}`");
    }
}
