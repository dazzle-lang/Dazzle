//! A view of a `String` deep in a nest of types, then an end of the string or of what holds
//! it (spec §6.7): one generated function per nest and way of ending it, which must be
//! `DZ0413`, beside the same one reading the view first, which must be accepted.
//!
//! A type that loses track of the places in it is a hole in every rule at once, and shows in
//! a nest long before anybody writes a test for it: the parts of a tuple that was not itself
//! a local had no place until T-0942, and 6 of the first 57 nests with one were accepted.

use std::fmt::Write as _;
use std::path::PathBuf;

/// What a nest is made of, outermost first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Struct,
    Generic,
    Tuple,
    Second,
    Array,
    List,
    Optional,
    Box,
    Map,
    Union,
}

const KINDS: [Kind; 10] = [
    Kind::Struct,
    Kind::Generic,
    Kind::Tuple,
    Kind::Second,
    Kind::Array,
    Kind::List,
    Kind::Optional,
    Kind::Box,
    Kind::Map,
    Kind::Union,
];

/// How the string, or what holds it, ends.
#[derive(Clone, Copy, Debug)]
enum End {
    Grown,
    Taken,
    HolderReplaced,
    Replaced,
    KilledByACall,
    Appended,
}

const ENDS: [End; 6] =
    [End::Grown, End::Taken, End::HolderReplaced, End::Replaced, End::KilledByACall, End::Appended];

/// A nest's type, a value of it, and the declarations both need.
struct Nest {
    ty: String,
    value: String,
    decls: String,
}

fn nest(kinds: &[Kind], id: usize) -> Nest {
    let [kind, rest @ ..] = kinds else {
        return Nest { ty: "String".into(), value: "big()".into(), decls: String::new() };
    };
    let Nest { ty, value, mut decls } = nest(rest, id);
    // One name for each depth of each nest.
    let n = format!("{id}x{}", kinds.len());
    let (ty, value) = match kind {
        Kind::Struct => {
            writeln!(decls, "struct S{n} {{ pub a: {ty}  pub b: i32 }}").unwrap();
            (format!("S{n}"), format!("S{n}{{ a: {value}, b: 1 }}"))
        }
        Kind::Generic => (format!("G<{ty}>"), format!("G<{ty}>{{ g: {value}, b: 1 }}")),
        Kind::Tuple => (format!("({ty}, i32)"), format!("({value}, 1)")),
        Kind::Second => (format!("(String, {ty})"), format!("(big(), {value})")),
        Kind::Array => (format!("[1]{ty}"), format!("[{value}]")),
        Kind::List => {
            let body = format!("let mut l = List<{ty}>(); l.push({value}); return l");
            writeln!(decls, "fn list{n}() -> List<{ty}> {{ {body} }}").unwrap();
            (format!("List<{ty}>"), format!("list{n}()"))
        }
        Kind::Optional => (format!("O<{ty}>"), format!("O<{ty}>{{ o: {value} }}")),
        Kind::Box => (format!("B<{ty}>"), format!("B<{ty}>{{ p: Box<{ty}>({value}) }}")),
        Kind::Map => {
            let of = format!("HashMap<i32, {ty}>");
            let body = format!("let mut m = {of}(); m.insert(1, {value}); return m");
            writeln!(decls, "fn map{n}() -> {of} {{ {body} }}").unwrap();
            (of, format!("map{n}()"))
        }
        Kind::Union => {
            writeln!(decls, "union U{n} {{ A {{ a: {ty} }} N {{}} }}").unwrap();
            (format!("U{n}"), format!("U{n}::A{{ a: {value} }}"))
        }
    };
    Nest { ty, value, decls }
}

/// The statements that reach the string at `path`, view it and end it, with what is opened on
/// the way closed after them. `root` is the whole nest, a new one of which is `fresh`.
fn walk(kinds: &[Kind], path: &str, root: &str, fresh: &str, end: End, late: bool) -> String {
    let inside = |step: &str| walk(&kinds[1..], &format!("{path}{step}"), root, fresh, end, late);
    let v = format!("q{}", kinds.len());
    let opened = |step: &str| walk(&kinds[1..], &format!("{v}{step}"), root, fresh, end, late);
    match kinds.first() {
        Some(Kind::Struct) => inside(".a"),
        Some(Kind::Generic) => inside(".g"),
        Some(Kind::Tuple) => inside(".0"),
        Some(Kind::Second) => inside(".1"),
        Some(Kind::Array | Kind::List) => inside("[0]"),
        Some(Kind::Optional) => format!("if let &mut {v} = {path}.o {{ {} }}", opened("")),
        Some(Kind::Box) => format!("if let &mut {v} = {path}.p {{ {} }}", opened("")),
        Some(Kind::Map) => format!("if let &mut {v} = {path}.get_mut(&1) {{ {} }}", opened("")),
        Some(Kind::Union) => {
            format!("switch {path} {{ case N {{}} case A(&mut {v}) {{ {} }} }}", opened(".a"))
        }
        None => {
            let ended = match end {
                End::Grown => format!("{path}.push_str(MORE)"),
                End::Taken => format!("eat(take(&mut {path}))"),
                End::HolderReplaced => format!("{root} = {fresh}"),
                End::Replaced => format!("{path} = big()"),
                End::KilledByACall => format!("grow(&mut {path})"),
                End::Appended => format!("{path} += MORE"),
            };
            let read = r#"println!("{}", v)"#;
            let (first, last) = if late { (&ended[..], read) } else { (read, &ended[..]) };
            format!("let v = {path}.as_str(); {first}; {last}")
        }
    }
}

const PRELUDE: &str = r#"
const MORE: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"
struct G<T> { pub g: T  pub b: i32 }
struct O<T> { pub o: T? }
struct B<T> { pub p: Box<T> }
fn big() -> String { return format!("a text longer than any kept in place {}", MORE) }
fn eat(s: String) { println!("{}", s) }
fn grow(s: &mut String) kills s { s.push_str(MORE) }
on start() {}
"#;

/// A function per nest and end, held by a local, a `&mut` parameter or `self` in turn.
/// `late` reads the view after the end, and so must be refused.
fn function(id: usize, kinds: &[Kind], end: End, late: bool) -> String {
    let Nest { ty, value, decls } = nest(kinds, id);
    let body = |root: &str| walk(kinds, root, root, &value, end, late);
    let main = match id % 3 {
        0 => format!("fn f{id}() {{ let mut x: {ty} = {value}; {} }}", body("x")),
        1 => format!("fn f{id}(x: &mut {ty}) kills x {{ {} }}", body("x")),
        _ => format!(
            "struct M{id} {{ pub x: {ty} }}\nimpl M{id} {{ pub fn f(&mut self) kills self {{ {} }} }}",
            body("x")
        ),
    };
    format!("{decls}{main}\n")
}

/// Every nest one and two deep ended every way, and a third of those three deep, one way each.
fn cases() -> Vec<(Vec<Kind>, End)> {
    let mut out = Vec::new();
    for a in KINDS {
        out.extend(ENDS.map(|e| (vec![a], e)));
        for b in KINDS {
            out.extend(ENDS.map(|e| (vec![a, b], e)));
        }
    }
    let mut n = 0;
    for a in KINDS {
        for b in KINDS {
            for c in KINDS {
                n += 1;
                if n % 3 == 0 {
                    out.push((vec![a, b, c], ENDS[n / 3 % ENDS.len()]));
                }
            }
        }
    }
    out
}

/// The errors `dz check` finds in a module of one function per case, by case.
fn errors(name: &str, late: bool, cases: &[(Vec<Kind>, End)]) -> Vec<Vec<&'static str>> {
    let mut source = PRELUDE.to_owned();
    let mut starts = Vec::new();
    for (id, (kinds, end)) in cases.iter().enumerate() {
        starts.push(source.len());
        source.push_str(&function(id, kinds, *end, late));
    }
    let dir: PathBuf = std::env::temp_dir().join(format!("dz_nested_views_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("dazzle.toml"), "[module]\nname = \"nests\"\nsources = [\"src/main.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\noutput = \"executable\"\n").unwrap();
    std::fs::write(dir.join("src/main.dz"), &source).unwrap();
    let analysis = dz_driver::analyse(&dir);
    let mut out = vec![Vec::new(); cases.len()];
    for d in analysis.diags.iter().filter(|d| d.severity == dz_diag::Severity::Error) {
        let at = d.labels.first().map_or(0, |l| l.span.start as usize);
        let case = starts.partition_point(|s| *s <= at);
        assert!(case > 0, "an error outside the cases: {}", d.message);
        out[case - 1].push(d.code.unwrap_or("?"));
    }
    let _ = std::fs::remove_dir_all(&dir);
    out
}

#[test]
fn a_view_into_any_nest_ends_with_what_it_is_in() {
    let cases = cases();
    let found = errors("late", true, &cases);
    let missed: Vec<String> = cases
        .iter()
        .enumerate()
        .zip(&found)
        .filter(|(_, codes)| !codes.contains(&"DZ0413"))
        .map(|((id, (kinds, end)), codes)| {
            format!("{kinds:?} {end:?} {codes:?}\n{}", function(id, kinds, *end, true))
        })
        .collect();
    assert!(missed.is_empty(), "{} of {}:\n{}", missed.len(), cases.len(), missed.join("\n"));
}

#[test]
fn a_view_into_any_nest_is_read_before_that() {
    let cases = cases();
    let found = errors("early", false, &cases);
    let refused: Vec<String> = cases
        .iter()
        .enumerate()
        .zip(&found)
        .filter(|(_, codes)| !codes.is_empty())
        .map(|((id, (kinds, end)), codes)| {
            format!("{kinds:?} {end:?} {codes:?}\n{}", function(id, kinds, *end, false))
        })
        .collect();
    assert!(refused.is_empty(), "{} of {}:\n{}", refused.len(), cases.len(), refused.join("\n"));
}
