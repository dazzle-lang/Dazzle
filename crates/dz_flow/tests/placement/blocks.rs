//! Temporaries, a block's value, a formatted string and a field's default.

use super::*;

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
on start() {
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
on start() {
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

on start() {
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
on start() {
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
on start() {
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

on start() {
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

on start() {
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

on start() {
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

/// `let x: T` of a type parameter is built where a `let x: Bag` would be: in its scope's region,
/// each pass's in a loop, or where the list it is given to keeps its own (T-1170). The check never saw
/// the site, so it took every one for the heap's, a plain `i32` included. One that is returned still is.
#[test]
fn a_type_parameters_default_is_placed_as_its_types_would_be() {
    let a = analyse(
        r#"
struct Bag {
    pub items: List<i32>
}

static KEPT: List<Bag> = List<Bag>()

fn churn<T>() {
    let x: T
    let _ = &x
}

fn again<T>(n: i32) {
    for _ in 0..n {
        let x: T
        let _ = &x
    }
}

fn returned<T>() -> T {
    let x: T
    return x
}

fn given<T>(xs: &mut List<T>) kills xs@items {
    let x: T
    xs.push(x)
}

fn outlives<T>(c: bool) -> T? {
    let mut out: T? = none
    if c {
        let x: T
        out = x
    }
    return out
}

on start() {
    churn<Bag>()
    again<Bag>(3)
    let mut xs = List<Bag>()
    xs.push(returned<Bag>())
    given(&mut xs)
    given(&mut KEPT)
    let kept = outlives<Bag>(true)
    let _ = &kept
    println!("{}", xs.len())
}
"#,
    );
    let p = place(&a, Proposer::Rules);
    assert_eq!(decisions(&a, &p, "churn"), ["T{…}: region: `churn`"]);
    assert_eq!(decisions(&a, &p, "again"), ["T{…}: region: each pass of a loop in `again`"]);
    assert_eq!(decisions(&a, &p, "returned"), ["T{…}: heap: returned"]);
    assert_eq!(decisions(&a, &p, "given"), ["T{…}: home: where `xs` lives"]);
    assert_eq!(decisions(&a, &p, "outlives"), ["T{…}: heap: returned"]);
    for f in ["churn", "again", "given"] {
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

on start() {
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
