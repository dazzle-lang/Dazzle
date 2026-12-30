//! A value stored into a container, and copies.

use super::*;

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

on start() {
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
on start() {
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

on start() {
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

on start() {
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
    // `on start`'s copy of `n` is a site, and `Named`'s `copy` builds both fields where it is.
    assert!(decisions(&a, p, "on start").contains(&"a copy of `n`: region: `on start`".to_owned()));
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
        (named(res.prelude, "Box", vec![int.clone()]), true),
        // Move-only, or nothing to place.
        (named(res.prelude, "Box", vec![named(res.prelude, "File", vec![])]), false),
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

on start() {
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

on start() {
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

on start() {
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

/// A value pushed into a list of the caller's is built where that list lives, however the list is
/// reached: through a view struct made over it (T-1435), a reference or a plain index (T-1547).
/// Not where the list may be this function's own, nor where making the value may change which
/// list it is: the programs are run by `dz`'s tests, under every compiler.
#[test]
fn a_value_for_a_list_reached_through_a_reference_is_built_in_its_home() {
    let kinds = |program: &str, function: &str| -> Vec<String> {
        let path = format!("{}/../../tests/run/{program}/src/main.dz", env!("CARGO_MANIFEST_DIR"));
        let a = analyse(&std::fs::read_to_string(path).unwrap());
        let res = a.resolution.as_ref().unwrap();
        let named = |owner: &BodyOwner| match owner {
            BodyOwner::Fn(s) => {
                res.symbol(*s).module != res.prelude && res.symbol(*s).name == function
            }
            BodyOwner::Method { owner, name } => {
                res.symbol(*owner).module != res.prelude && name == function
            }
            _ => false,
        };
        let (_, body) = a.placements.as_ref().unwrap().iter().find(|(o, _)| named(o)).unwrap();
        body.sites
            .iter()
            .filter(|s| ["long", "next", "String"].contains(&s.callee.as_str()))
            .map(|s| s.decision.label().split(": ").next().unwrap().to_owned())
            .collect()
    };
    let by_reference = "lent_homes_by_reference";
    let mut work = vec!["home"; 7];
    work.insert(4, "heap"); // `units[i].pack.push(next(&mut i))`
    assert_eq!(kinds(by_reference, "work"), work);
    assert_eq!(kinds(by_reference, "either"), ["heap"], "one of the two lists is its own");
    let views = "view_struct_homes";
    assert_eq!(kinds(views, "lent"), ["home"]);
    assert_eq!(kinds(views, "between"), ["home", "home"]);
    assert_eq!(kinds(views, "later"), ["heap", "home"], "the first is made before `m` changes");
}

/// What a generic call gives, taken out of its `or`, may own memory: it is where it goes, never in the
/// region of the function that gives it back (T-1594).
#[test]
fn a_generic_value_out_of_an_or_is_not_in_the_functions_region() {
    let path =
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/run/generic_out_of_or/src/main.dz");
    let a = analyse(&std::fs::read_to_string(path).unwrap());
    let p = a.placements.as_ref().unwrap();
    let calls = |function: &str| -> Vec<String> {
        decisions(&a, p, function).into_iter().filter(|s| s.starts_with("read")).collect()
    };
    for f in ["returned", "kept", "with_the_error", "in_a_tuple", "the_last"] {
        let found = calls(f);
        assert!(found.len() == 1 && found[0].contains("heap: "), "`{f}`: {found:?}");
    }
    let pushed = calls("pushed");
    assert!(pushed.len() == 1 && pushed[0].contains("result: "), "{pushed:?}");
}
