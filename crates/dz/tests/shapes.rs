//! The run-level matrix (T-0609): a construct crossed with every shape it meets, built with
//! each C compiler, run, and compared with what the spec says it does.
//!
//! The feature matrix (`dz_driver/tests/feature_matrix/`) crosses statement-level constructs
//! with the contexts they are written in, each leaving an `i32`. What it cannot reach is a
//! construct whose meaning depends on a type around it: a function's way out depends on its
//! result type, a drop on the type's shape and its bases, a move on where the value lives.
//! Those are where the worst findings of 2026-12-12 were, T-0568 (`or return` in a function
//! returning an optional) and T-0569 (a derived struct with nothing of its own to drop), each a
//! combination no test had. Here each axis is one generated program, each cell a few functions
//! in it, and the lines a cell must print are worked out beside it, in Rust, from the rule the
//! spec states. A wrong line names its cell.
//!
//! Each program runs:
//! - built for debugging with every C compiler present, and must compile with no warning
//!   (invariant 7);
//! - optimised;
//! - with `--track-memory`, which must report no leak (a drop skipped, or a value freed twice);
//! - with regions off, `DZ_REGIONS=0`, every value on the heap, which must change nothing.

#[path = "../../dz_driver/tests/parallel/mod.rs"]
mod parallel;

use std::path::{Path, PathBuf};
use std::process::Command;

/// One generated program and the lines it must print, in order.
struct Program {
    name: &'static str,
    source: String,
    expected: Vec<String>,
}

/// A cell's source: a template whose `@N` is the cell's number and whose other `@NAME`s are
/// filled in by [`fill`].
fn fill(template: &str, pairs: &[(&str, &str)]) -> String {
    let mut out = template.to_owned();
    // Longer names first, so `@OK` never replaces the start of `@OK_REPR`.
    let mut pairs: Vec<&(&str, &str)> = pairs.iter().collect();
    pairs.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
    for (k, v) in pairs {
        out = out.replace(k, v);
    }
    out
}

/// Indent every line but the first of `s` by `by` spaces, to sit inside a block.
fn indent(s: &str, by: usize) -> String {
    let pad = " ".repeat(by);
    s.lines()
        .enumerate()
        .map(|(i, l)| if i == 0 || l.is_empty() { l.to_owned() } else { format!("{pad}{l}") })
        .collect::<Vec<_>>()
        .join("\n")
}

// --- every way out of a function × every result type -------------------------------------

/// A function's result type, and the values a cell returns as it.
#[derive(Clone, Copy, PartialEq)]
enum Result {
    Void,
    Int,
    OptInt,
    OptRef,
    Fallible,
    Big,
    Text,
    OptBig,
    FallibleText,
}

const RESULTS: &[(&str, Result)] = &[
    ("void", Result::Void),
    ("int", Result::Int),
    ("opt_int", Result::OptInt),
    ("opt_ref", Result::OptRef),
    ("fallible", Result::Fallible),
    ("big", Result::Big),
    ("text", Result::Text),
    ("opt_big", Result::OptBig),
    ("fallible_text", Result::FallibleText),
];

impl Result {
    /// The type after `->`, with the arrow.
    fn arrow(self) -> &'static str {
        match self {
            Result::Void => "",
            Result::Int => " -> i32",
            Result::OptInt => " -> i32?",
            Result::OptRef => " -> (&i32)? in xs@items",
            Result::Fallible => " !-> i32",
            Result::Big => " -> Big",
            Result::Text => " -> String",
            Result::OptBig => " -> Big?",
            Result::FallibleText => " !-> String",
        }
    }

    fn fallible(self) -> bool {
        matches!(self, Result::Fallible | Result::FallibleText)
    }

    fn optional(self) -> bool {
        matches!(self, Result::OptInt | Result::OptRef | Result::OptBig)
    }

    /// What the success path returns, and how the caller prints it.
    fn ok(self) -> (&'static str, &'static str) {
        match self {
            Result::Void => ("", "done"),
            Result::Int => ("1", "1"),
            Result::OptInt => ("3", "3"),
            Result::OptRef => ("xs.get(0)", "5"),
            Result::Fallible => ("6", "6"),
            Result::Big => ("Big{ a: 7, s: String::from(\"seven\") }", "7 seven"),
            Result::Text => ("String::from(\"nine\")", "nine"),
            Result::OptBig => ("Big{ a: 7, s: String::from(\"seven\") }", "7 seven"),
            Result::FallibleText => ("String::from(\"eleven\")", "eleven"),
        }
    }

    /// What a failure path returns when it says what, and how the caller prints it.
    fn fail(self) -> (&'static str, &'static str) {
        match self {
            Result::Void => ("", "done"),
            Result::Int => ("2", "2"),
            Result::OptInt | Result::OptRef | Result::OptBig => ("none", "none"),
            Result::Fallible => ("error(\"two\")", "error two"),
            Result::Big => ("Big{ a: 8, s: String::from(\"eight\") }", "8 eight"),
            Result::Text => ("String::from(\"ten\")", "ten"),
            Result::FallibleText => ("error(\"twelve\")", "error twelve"),
        }
    }

    /// `or return`'s failure, where the signature can carry it (spec §9.5): `none` for an
    /// optional, the operand's error for a `!->`, and a plain return from a `void`.
    fn propagated(self) -> Option<&'static str> {
        match self {
            Result::Void => Some("done"),
            r if r.optional() => Some("none"),
            r if r.fallible() => Some("error src"),
            _ => None,
        }
    }

    /// The statement that leaves with `value`.
    fn ret(self, value: &str) -> String {
        if self == Result::Void {
            "return".to_owned()
        } else {
            format!("return {value}")
        }
    }

    /// The operand a cell's `or` takes apart: a `!->` call where the result can carry its
    /// error, an optional otherwise.
    fn source(self) -> &'static str {
        if self.fallible() {
            "fsrc(fail)"
        } else {
            "osrc(fail)"
        }
    }

    /// The caller's code: call `call` and print what it returned after `label`.
    fn show(self, call: &str, label: &str) -> String {
        let t = match self {
            Result::Void => "@CALL\nprintln!(\"@LABEL done\")".to_owned(),
            Result::Int | Result::Text => "println!(\"@LABEL {}\", @CALL)".to_owned(),
            Result::OptInt | Result::OptRef => "if let v = @CALL {\n    println!(\"@LABEL {}\", v)\n} else {\n    println!(\"@LABEL none\")\n}".to_owned(),
            Result::Big => "let got = @CALL\nprintln!(\"@LABEL {} {}\", got.a, got.s)".to_owned(),
            Result::OptBig => "if let v = @CALL {\n    println!(\"@LABEL {} {}\", v.a, v.s)\n} else {\n    println!(\"@LABEL none\")\n}".to_owned(),
            Result::Fallible | Result::FallibleText => "let got = @CALL or { e ->\n    println!(\"@LABEL error {}\", e.message)\n    return\n}\nprintln!(\"@LABEL {}\", got)".to_owned(),
        };
        fill(&t, &[("@CALL", call), ("@LABEL", label)])
    }
}

/// A way out of a function.
#[derive(Clone, Copy, PartialEq)]
enum Exit {
    /// `return value`, under an `if`.
    Return,
    /// Bare `or return`: propagate the failure (spec §9.5).
    OrReturn,
    /// `or return value`.
    OrReturnValue,
    /// Falling off the end of a `void` function.
    FallOff,
    /// `or unreachable`, whose failure path is a panic, so only the success path runs.
    OrUnreachable,
    /// `return` from inside a loop.
    ReturnInLoop,
    /// `return` from a `switch` arm.
    ReturnInSwitch,
    /// `or { return value }`.
    OrBlockReturn,
}

const EXITS: &[(&str, Exit)] = &[
    ("return", Exit::Return),
    ("or_return", Exit::OrReturn),
    ("or_return_value", Exit::OrReturnValue),
    ("fall_off", Exit::FallOff),
    ("or_unreachable", Exit::OrUnreachable),
    ("return_in_loop", Exit::ReturnInLoop),
    ("return_in_switch", Exit::ReturnInSwitch),
    ("or_block_return", Exit::OrBlockReturn),
];

impl Exit {
    /// Whether the exit can be written in a function of this result type, and what its
    /// failure path returns, as the caller prints it. `None` where it cannot: those are
    /// errors, which the checking corpora hold.
    fn fails_as(self, r: Result) -> Option<Option<&'static str>> {
        match self {
            Exit::Return | Exit::ReturnInLoop | Exit::ReturnInSwitch | Exit::OrBlockReturn => {
                Some(Some(r.fail().1))
            }
            Exit::OrReturn => r.propagated().map(Some),
            Exit::OrReturnValue => (r != Result::Void).then_some(Some(r.fail().1)),
            Exit::FallOff => (r == Result::Void).then_some(Some("done")),
            // The failure panics (spec §9.4): `unreachable_names_line` runs that.
            Exit::OrUnreachable => Some(None),
        }
    }

    /// The body that leaves early when `fail` is true and goes on otherwise.
    fn body(self, r: Result) -> String {
        let fail = r.fail().0;
        let src = r.source();
        match self {
            Exit::Return => format!("if fail {{\n    {}\n}}", r.ret(fail)),
            Exit::OrReturn => format!("let _v = {src} or return"),
            Exit::OrReturnValue => format!("let _v = {src} or return {fail}"),
            // Nothing leaves early: the failure is given a fallback and the body goes on.
            Exit::FallOff => format!("let _v = {src} or {{ 0 }}"),
            Exit::OrUnreachable => format!("let _v = {src} or unreachable"),
            Exit::ReturnInLoop => format!(
                "for i in 0..3 {{\n    if fail && i == 1 {{\n        {}\n    }}\n}}",
                r.ret(fail)
            ),
            Exit::ReturnInSwitch => format!(
                "let way = if fail {{ Way::Out }} else {{ Way::On }}\nswitch way {{\n    case Out {{\n        {}\n    }}\n    case On {{}}\n}}",
                r.ret(fail)
            ),
            Exit::OrBlockReturn if r.fallible() => {
                format!("let _v = {src} or {{ _e ->\n    {}\n}}", r.ret(fail))
            }
            Exit::OrBlockReturn => format!("let _v = {src} or {{\n    {}\n}}", r.ret(fail)),
        }
    }
}

const EXIT_DECLS: &str = "\
struct Witness {
    pub id: i32
}

impl Drop for Witness {
    fn drop(&mut self) {
        println!(\"drop {}\", id)
    }
}

struct Big {
    pub a: i32
    pub s: String
}

enum Way {
    Out
    On
}

fn osrc(fail: bool) -> i32? {
    if fail {
        return none
    }
    return 1
}

fn fsrc(fail: bool) !-> i32 {
    if fail {
        return error(\"src\")
    }
    return 1
}
";

/// Every exit in every result type it can be written in. Each cell's function holds a
/// witness with a `drop` and a `defer`, so every way out must run both, the `defer` first
/// (spec §6.5: reverse order of declaration), and the success path says it went on.
fn exits() -> Program {
    let mut source = EXIT_DECLS.to_owned();
    let mut main = String::from("fn main() {\n");
    let mut expected = Vec::new();
    let mut n = 0;
    for (exit_name, exit) in EXITS {
        for (result_name, r) in RESULTS {
            let Some(fails_as) = exit.fails_as(*r) else { continue };
            n += 1;
            let cell = format!("{exit_name}_{result_name}");
            let xs = if *r == Result::OptRef { ", xs: &List<i32>" } else { "" };
            let finish = if *r == Result::Void { String::new() } else { r.ret(r.ok().0) };
            source.push_str(&fill(
                "\nfn @CELL(fail: bool@XS)@ARROW {\n    let _w = Witness{ id: @N }\n    defer println!(\"defer @N\")\n    @BODY\n    println!(\"on @N\")\n    @FINISH\n}\n",
                &[
                    ("@CELL", &cell),
                    ("@XS", xs),
                    ("@ARROW", r.arrow()),
                    ("@N", &n.to_string()),
                    ("@BODY", &indent(&exit.body(*r), 4)),
                    ("@FINISH", &finish),
                ],
            ));
            let paths: &[bool] = if fails_as.is_some() { &[false, true] } else { &[false] };
            for &fail in paths {
                let path = if fail { "fail" } else { "ok" };
                let label = format!("{cell} {path}");
                let args =
                    if *r == Result::OptRef { format!("{fail}, &xs") } else { fail.to_string() };
                let check = format!("check_{cell}_{path}");
                let list = if *r == Result::OptRef {
                    "let mut xs: List<i32>\n    xs.push(5)\n    "
                } else {
                    ""
                };
                source.push_str(&format!(
                    "\nfn {check}() {{\n    {list}{}\n}}\n",
                    indent(&r.show(&format!("{cell}({args})"), &label), 4)
                ));
                main.push_str(&format!("    {check}()\n"));
                if !fail || *exit == Exit::FallOff {
                    expected.push(format!("on {n}"));
                }
                expected.push(format!("defer {n}"));
                expected.push(format!("drop {n}"));
                let shown = if fail { fails_as.unwrap() } else { r.ok().1 };
                expected.push(format!("{label} {shown}"));
            }
        }
    }
    main.push_str("}\n");
    source.push('\n');
    source.push_str(&main);
    Program { name: "exits", source, expected }
}

// --- every drop shape × every inheritance shape --------------------------------------------

/// What a struct has of its own to drop.
#[derive(Clone, Copy)]
struct Own {
    drop: bool,
    fields: bool,
}

const OWNS: &[(&str, Own)] = &[
    ("nothing", Own { drop: false, fields: false }),
    ("drop", Own { drop: true, fields: false }),
    ("fields", Own { drop: false, fields: true }),
    ("both", Own { drop: true, fields: true }),
];

/// What the struct inherits.
#[derive(Clone, Copy, PartialEq)]
enum Bases {
    None,
    /// A base with a `drop`.
    WithDrop,
    /// A base with a field that has one, and none of its own.
    WithField,
    /// A base with nothing to drop, whose own base has a `drop`.
    Chain,
    /// Both levels with a `drop`, the top one with a field that has one too.
    ChainBoth,
}

const BASES: &[(&str, Bases)] = &[
    ("no_base", Bases::None),
    ("base_drop", Bases::WithDrop),
    ("base_field", Bases::WithField),
    ("chain", Bases::Chain),
    ("chain_both", Bases::ChainBoth),
];

const DROP_DECLS: &str = "\
struct Loud {
    pub id: i32
}

impl Drop for Loud {
    fn drop(&mut self) {
        println!(\"loud {}\", id)
    }
}
";

/// The types of cell `n`, and the function that makes a value of it. Each type's `drop`
/// prints one field of its own, which `make` sets to 1 and a reset leaves at its default, 0,
/// so a value dropped live and one dropped after a move can be told apart.
fn drop_types(n: usize, own: Own, bases: Bases) -> String {
    let mut out = String::new();
    let dropping = |name: &str, says: &str, field: &str| {
        format!(
            "\nimpl Drop for {name} {{\n    fn drop(&mut self) {{\n        println!(\"{says} {n} {{}}\", {field})\n    }}\n}}\n"
        )
    };
    let mut given = vec!["x: 1".to_owned()];
    let base = match bases {
        Bases::None => String::new(),
        Bases::WithDrop | Bases::WithField => {
            let field = if bases == Bases::WithField { "\n    pub bl: Loud" } else { "" };
            out.push_str(&format!("\nstruct B{n} {{\n    pub b: i32 = 0{field}\n}}\n"));
            if bases == Bases::WithDrop {
                out.push_str(&dropping(&format!("B{n}"), "base", "b"));
                given.push("b: 1".to_owned());
            } else {
                given.push(format!("bl: Loud{{ id: {} }}", n * 10 + 5));
            }
            format!(" : B{n}")
        }
        Bases::Chain | Bases::ChainBoth => {
            let both = bases == Bases::ChainBoth;
            let field = if both { "\n    pub gl: Loud" } else { "" };
            out.push_str(&format!("\nstruct G{n} {{\n    pub gg: i32 = 0{field}\n}}\n"));
            out.push_str(&dropping(&format!("G{n}"), "grand", "gg"));
            out.push_str(&format!("\nstruct M{n} : G{n} {{\n    pub m: i32 = 0\n}}\n"));
            given.push("gg: 1".to_owned());
            if both {
                out.push_str(&dropping(&format!("M{n}"), "mid", "m"));
                given.push("m: 1".to_owned());
                given.push(format!("gl: Loud{{ id: {} }}", n * 10 + 6));
            }
            format!(" : M{n}")
        }
    };
    let fields = if own.fields { "\n    pub f: Loud\n    pub h: Loud" } else { "" };
    out.push_str(&format!("\nstruct S{n}{base} {{\n    pub x: i32 = 0{fields}\n}}\n"));
    if own.drop {
        out.push_str(&dropping(&format!("S{n}"), "own", "x"));
    }
    if own.fields {
        given.push(format!("f: Loud{{ id: {} }}", n * 10 + 1));
        given.push(format!("h: Loud{{ id: {} }}", n * 10 + 2));
    }
    out.push_str(&format!(
        "\nfn make{n}() -> S{n} {{\n    return S{n}{{ {} }}\n}}\n",
        given.join(", ")
    ));
    out
}

/// What a value of cell `n` prints as it dies (spec §6.5, §7.3): its own `drop`, then its
/// fields in reverse order of declaration, then its base, which is laid out first, the same
/// way. `fresh` is a value as `make` builds it; otherwise one reset to its defaults by a move
/// (spec §6.4), whose `drop` still runs (D-0143).
fn drop_events(n: usize, own: Own, bases: Bases, fresh: bool) -> Vec<String> {
    let id = |k: usize| if fresh { (n * 10 + k).to_string() } else { "0".to_owned() };
    let one = if fresh { 1 } else { 0 };
    let mut out = Vec::new();
    if own.drop {
        out.push(format!("own {n} {one}"));
    }
    if own.fields {
        out.push(format!("loud {}", id(2)));
        out.push(format!("loud {}", id(1)));
    }
    match bases {
        Bases::None => {}
        Bases::WithDrop => out.push(format!("base {n} {one}")),
        Bases::WithField => out.push(format!("loud {}", id(5))),
        Bases::Chain => out.push(format!("grand {n} {one}")),
        Bases::ChainBoth => {
            out.push(format!("mid {n} {one}"));
            out.push(format!("grand {n} {one}"));
            out.push(format!("loud {}", id(6)));
        }
    }
    out
}

/// Every drop shape on every inheritance shape, each value dying every way it can.
fn drops() -> Program {
    let mut source = DROP_DECLS.to_owned();
    let mut main = String::from("fn main() {\n");
    let mut expected = Vec::new();
    let mut n = 0;
    for (own_name, own) in OWNS {
        for (bases_name, bases) in BASES {
            n += 1;
            let cell = format!("{own_name}_{bases_name}");
            // A returned parameter says it lives where the argument did (D-0097), which only
            // a value with something to drop has (DZ0582).
            let plain = !own.drop && !own.fields && *bases == Bases::None;
            let home = if plain { "" } else { " in v@home" };
            source.push_str(&format!("\n// {cell}\n"));
            source.push_str(&drop_types(n, *own, *bases));
            source.push_str(&fill(
                "
struct H@N {
    pub s: S@N
}

fn consume@N(v: S@N) {
    println!(\"consumed @N {}\", v.x)
}

fn pass@N(v: S@N) -> S@N@HOME {
    return v
}

fn scope@N() {
    {
        let _v = make@N()
        println!(\"scope @N\")
    }
    println!(\"after scope @N\")
}

fn call@N() {
    let v = make@N()
    consume@N(v)
    println!(\"after call @N\")
}

fn assign@N() {
    let mut v = make@N()
    println!(\"assign @N\")
    v = make@N()
    println!(\"assigned @N {}\", v.x)
}

fn list@N() {
    let mut xs = List<S@N>()
    xs.push(make@N())
    println!(\"list @N {}\", xs.len())
}

fn held@N() {
    let _h = H@N{ s: make@N() }
    println!(\"held @N\")
}

fn returned@N() {
    let v = pass@N(make@N())
    println!(\"returned @N {}\", v.x)
}

fn took@N() {
    let mut v = make@N()
    let t = take(&mut v)
    println!(\"took @N {} {}\", t.x, v.x)
}
",
                &[("@N", &n.to_string()), ("@HOME", home)],
            ));
            for way in ["scope", "call", "assign", "list", "held", "returned", "took"] {
                main.push_str(&format!("    {way}{n}()\n"));
            }
            let dies = drop_events(n, *own, *bases, true);
            let reset = drop_events(n, *own, *bases, false);
            // Each way's lines: what it prints, and the values that die, in order. A local or
            // parameter a value was moved out of is dropped too, at its defaults, at the end
            // of its scope (spec §6.4, §6.5, D-0143); a temporary moved on is not.
            let line = |s: String| vec![s];
            let ways: [Vec<Vec<String>>; 7] = [
                vec![line(format!("scope {n}")), dies.clone(), line(format!("after scope {n}"))],
                // Moved into the call, it dies there; the local it left dies reset.
                vec![
                    line(format!("consumed {n} 1")),
                    dies.clone(),
                    line(format!("after call {n}")),
                    reset.clone(),
                ],
                // The old value dies before the assignment, the new one at the end of the scope.
                vec![
                    line(format!("assign {n}")),
                    dies.clone(),
                    line(format!("assigned {n} 1")),
                    dies.clone(),
                ],
                // `push`'s parameter, moved into the list, dies reset as `push` returns.
                vec![reset.clone(), line(format!("list {n} 1")), dies.clone()],
                vec![line(format!("held {n}")), dies.clone()],
                // `pass`'s parameter, returned, dies reset.
                vec![reset.clone(), line(format!("returned {n} 1")), dies.clone()],
                // In `std`'s body, `replace` moves `v` into place and returns `old`, and `take`
                // moves `fresh` into `replace`: three reset locals. Then `t`, declared after
                // `v`, dies first, and `v` holds the defaults `take` left (§6.4).
                vec![
                    reset.clone(),
                    reset.clone(),
                    reset.clone(),
                    line(format!("took {n} 1 0")),
                    dies.clone(),
                    reset.clone(),
                ],
            ];
            expected.extend(ways.into_iter().flatten().flatten());
        }
    }
    main.push_str("}\n");
    source.push('\n');
    source.push_str(&main);
    Program { name: "drops", source, expected }
}

// --- every place a value lives × every way it leaves ---------------------------------------

/// Where the value starts.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Local,
    Field,
    Element,
    Boxed,
    /// A local of an inner block, so in that block's scope region (T-0152), leaving for a
    /// place declared outside it.
    Inner,
}

const PLACES: &[(&str, Place)] = &[
    ("local", Place::Local),
    ("field", Place::Field),
    ("element", Place::Element),
    ("boxed", Place::Boxed),
    ("inner", Place::Inner),
];

/// How it leaves.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// Used by value: `got = place`.
    Move,
    Take,
    Replace,
    /// Returned by the function that holds the place.
    Return,
    /// Pushed into a list declared outside: `push` says it `sends` the value there.
    Sends,
}

const WAYS: &[(&str, Way)] = &[
    ("move", Way::Move),
    ("take", Way::Take),
    ("replace", Way::Replace),
    ("return", Way::Return),
    ("sends", Way::Sends),
];

const PLACE_DECLS: &str = "\
// What leaves: it owns memory, so it has a home (D-0097), and its text is longer than a
// short string keeps inline. Its `drop` says which value died, and nothing for a reset one,
// whose text is empty: how many reset values a body drops is its own business (D-0143).
struct Item {
    pub name: String
}

impl Drop for Item {
    fn drop(&mut self) {
        if name.len() > 0 {
            println!(\"drop {}\", name)
        }
    }
}

struct Holder {
    pub it: Item
}

fn item(name: &str) -> Item {
    return Item{ name: String::from(name) }
}
";

impl Place {
    /// The statements that put `item(name)` in the place.
    fn make(self, name: &str) -> String {
        match self {
            Place::Local | Place::Inner => format!("let mut p = item(\"{name}\")"),
            Place::Field => format!("let mut h = Holder{{ it: item(\"{name}\") }}"),
            Place::Element => format!("let mut xs = List<Item>()\nxs.push(item(\"{name}\"))"),
            Place::Boxed => format!("let mut b = Box<Item>(item(\"{name}\"))"),
        }
    }

    /// The place, as an expression; a `Box`'s is bound by `if let &mut v = b`.
    fn at(self) -> &'static str {
        match self {
            Place::Local | Place::Inner => "p",
            Place::Field => "h.it",
            Place::Element => "xs[0]",
            Place::Boxed => "v",
        }
    }

    /// Wrap `body`, which uses [`Place::at`], so the place can be named in it.
    fn reach(self, body: &str) -> String {
        if self == Place::Boxed {
            format!("if let &mut v = b {{\n    {}\n}}", indent(body, 4))
        } else {
            body.to_owned()
        }
    }
}

impl Way {
    /// Whether a value can leave the place this way. A move needs a place the function owns:
    /// out of a list element or through the `&mut` a `Box` lends it is `DZ0402` (spec §6.4),
    /// held by the checking corpora; `take` and `replace` are how those places are left.
    fn leaves(self, place: Place) -> bool {
        !(matches!(self, Way::Move | Way::Return | Way::Sends)
            && matches!(place, Place::Element | Place::Boxed))
    }

    /// The expression that takes the value out of `at`.
    fn out_of(self, at: &str, cell: usize) -> String {
        match self {
            Way::Move | Way::Return | Way::Sends => at.to_owned(),
            Way::Take => format!("take(&mut {at})"),
            Way::Replace => {
                format!("replace(&mut {at}, item(\"second {cell}, long enough for the heap\"))")
            }
        }
    }
}

/// Every place × every way a value can leave it. Each cell's value arrives intact where it
/// went, what it left behind is reset (or the replacement), and each value made dies once,
/// where its new owner dies.
fn places() -> Program {
    let mut source = PLACE_DECLS.to_owned();
    let mut main = String::from("fn main() {\n");
    let mut expected = Vec::new();
    let mut n = 0;
    for (place_name, place) in PLACES {
        for (way_name, way) in WAYS {
            if !way.leaves(*place) {
                continue;
            }
            n += 1;
            let first = format!("first {n}, long enough for the heap");
            let second = format!("second {n}, long enough for the heap");
            let left = if *way == Way::Replace { second.as_str() } else { "" };
            let out = way.out_of(place.at(), n);
            let make = place.make(&first);
            // A place moved out of cannot be read again (`DZ0401`); `take` and `replace`
            // leave it usable, holding its defaults or the replacement (spec §6.4, D-0141).
            let usable = matches!(way, Way::Take | Way::Replace);
            let show_left = |at: &str| {
                if usable {
                    format!("\n        println!(\"left {{}}\", {at}.name)")
                } else {
                    String::new()
                }
            };
            source.push_str(&format!("\n// {place_name} × {way_name}\n"));
            // The value's new owner, declared before the place, so it dies after it.
            let (owner, arrive, shown) = match way {
                Way::Sends => (
                    "let mut dest = List<Item>()\n",
                    format!("dest.push({out})"),
                    "dest[0].name".to_owned(),
                ),
                _ => ("let mut got: Item\n", format!("got = {out}"), "got.name".to_owned()),
            };
            if *way == Way::Return {
                // The place is in a function of its own, which hands the value back.
                // An inner block's value is returned from inside the block.
                let body = place.reach(&format!("return {out}"));
                let (make, body) = if *place == Place::Inner {
                    (format!("{{\n    {make}"), format!("    {body}\n}}"))
                } else {
                    (make, body)
                };
                let tail = if *place == Place::Boxed { "\nreturn item(\"\")" } else { "" };
                source.push_str(&format!(
                    "\nfn out{n}() -> Item {{\n    {}\n    {}{}\n}}\n",
                    indent(&make, 4),
                    indent(&body, 4),
                    indent(tail, 4)
                ));
                source.push_str(&format!(
                    "\nfn cell{n}() {{\n    let got = out{n}()\n    println!(\"got {{}}\", got.name)\n}}\n"
                ));
                expected.push(format!("got {first}"));
                expected.push(format!("drop {first}"));
            } else if *place == Place::Inner {
                // The value leaves the inner block for an owner outside it; what it leaves
                // behind dies with the block.
                source.push_str(&format!(
                    "\nfn cell{n}() {{\n    {owner}    {{\n        {}\n        {arrive}{}\n    }}\n    println!(\"arrived {{}}\", {shown})\n}}\n",
                    indent(&make, 8),
                    show_left("p")
                ));
                if usable {
                    expected.push(format!("left {left}"));
                }
                if !left.is_empty() {
                    expected.push(format!("drop {left}"));
                }
                expected.push(format!("arrived {first}"));
                expected.push(format!("drop {first}"));
            } else {
                let body = place.reach(&format!(
                    "{arrive}{}",
                    show_left(place.at()).replace("\n        ", "\n")
                ));
                source.push_str(&format!(
                    "\nfn cell{n}() {{\n    {owner}    {}\n    {}\n    println!(\"arrived {{}}\", {shown})\n}}\n",
                    indent(&make, 4),
                    indent(&body, 4)
                ));
                if usable {
                    expected.push(format!("left {left}"));
                }
                expected.push(format!("arrived {first}"));
                // The place is declared after the owner, so it dies first, and what it holds
                // with it.
                if !left.is_empty() {
                    expected.push(format!("drop {left}"));
                }
                expected.push(format!("drop {first}"));
            }
            main.push_str(&format!("    cell{n}()\n"));
        }
    }
    main.push_str("}\n");
    source.push('\n');
    source.push_str(&main);
    Program { name: "places", source, expected }
}

// --- the harness ---------------------------------------------------------------------------

fn dz() -> &'static str {
    env!("CARGO_BIN_EXE_dz")
}

/// The C compilers to build with: `DZ_CC` if set, and clang and gcc where they run.
fn compilers() -> Vec<String> {
    let runs = |cc: &str| matches!(Command::new(cc).arg("--version").output(), Ok(o) if o.status.success());
    let mut out: Vec<String> = Vec::new();
    if let Some(cc) = std::env::var("DZ_CC").ok().filter(|c| !c.is_empty()) {
        out.push(cc);
    }
    for cc in ["clang", "gcc"] {
        if runs(cc) && !out.iter().any(|c| c == cc) {
            out.push(cc.to_owned());
        }
    }
    out
}

/// One way to build and run a program.
struct Build {
    what: String,
    args: Vec<String>,
    regions_off: bool,
    tracked: bool,
}

fn builds() -> Vec<Build> {
    let ccs = compilers();
    let mut out: Vec<Build> = ccs
        .iter()
        .map(|cc| Build {
            what: format!("debug, {cc}"),
            args: vec!["--cc".into(), cc.clone()],
            regions_off: false,
            tracked: false,
        })
        .collect();
    if let Some(cc) = ccs.first() {
        let with = |what: &str, extra: &[&str], regions_off, tracked| Build {
            what: format!("{what}, {cc}"),
            args: ["--cc", cc.as_str()].iter().chain(extra).map(|s| s.to_string()).collect(),
            regions_off,
            tracked,
        };
        out.push(with("optimised", &["--release"], false, false));
        out.push(with("tracked", &["--track-memory"], false, true));
        out.push(with("regions off", &[], true, false));
    }
    out
}

fn write_project(dir: &Path, source: &str) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"shapes\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\noutput = \"executable\"\n",
    )
    .unwrap();
    // A cell whose template line was left empty leaves its indent behind.
    let source: String = source.lines().map(|l| l.trim_end().to_owned() + "\n").collect();
    std::fs::write(dir.join("src/main.dz"), source).unwrap();
}

/// Build and run `p` every way [`builds`] lists, each in a folder of its own; on a failure the
/// folder is kept, so the program can be read.
fn run_everywhere(p: &Program) {
    let all = builds();
    if all.is_empty() {
        eprintln!("skipping {}: no C compiler available", p.name);
        return;
    }
    parallel::for_each(&all, |b| {
        let tag: String =
            b.what.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let dir: PathBuf = std::env::temp_dir().join(format!("dz_shapes_{}_{tag}", p.name));
        write_project(&dir, &p.source);
        let mut cmd = Command::new(dz());
        cmd.arg("run").arg(&dir).args(&b.args).env_remove("DZ_REGIONS");
        if b.regions_off {
            cmd.env("DZ_REGIONS", "0");
        }
        let out = cmd.output().expect("failed to run dz");
        let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        let at = format!("{} ({}), kept in {}", p.name, b.what, dir.display());
        assert!(out.status.success(), "{at}: dz run failed\n{stderr}");
        // GCC and clang write `: warning:`, `cl.exe` `: warning C4100:`.
        let warned = stderr.contains(": warning:") || stderr.contains(": warning C");
        assert!(!warned, "{at}: the C compiler warned\n{stderr}");
        if b.tracked {
            assert!(!stderr.contains("leak"), "{at}: memory leaked\n{stderr}");
        }
        let got: Vec<&str> = stdout.lines().collect();
        let first_wrong = p.expected.iter().zip(&got).position(|(want, got)| want != got);
        if let Some(i) = first_wrong
            .or((got.len() != p.expected.len()).then_some(got.len().min(p.expected.len())))
        {
            let from = i.saturating_sub(3);
            let want: Vec<&str> =
                p.expected.iter().skip(from).take(8).map(String::as_str).collect();
            let have: Vec<&str> = got.iter().skip(from).take(8).copied().collect();
            // Both whole, beside the program, to compare.
            std::fs::write(dir.join("expected.txt"), p.expected.join("\n") + "\n").unwrap();
            std::fs::write(dir.join("printed.txt"), &stdout).unwrap();
            panic!(
                "{at}: line {} differs ({} lines expected, {} printed; both are in the folder)\nexpected:\n  {}\nprinted:\n  {}",
                i + 1,
                p.expected.len(),
                got.len(),
                want.join("\n  "),
                have.join("\n  ")
            );
        }
        // `DZ_SHAPES_KEEP=1` keeps every program, to read what a cell is.
        if std::env::var_os("DZ_SHAPES_KEEP").is_none() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    });
}

/// Every way out of a function, in every result type it can be written in (spec §6.5, §9.4,
/// §9.5, §10).
#[test]
fn every_way_out_of_a_function_in_every_result_type() {
    run_everywhere(&exits());
}

/// Every drop shape a struct can have, on every inheritance shape, dying every way a value can
/// (spec §6.4, §6.5, §7.3).
#[test]
fn every_drop_shape_on_every_inheritance_shape() {
    run_everywhere(&drops());
}

/// Every place a value lives, left every way it can leave it (spec §6.4, §6.5, §14.6, D-0097,
/// D-0141).
#[test]
fn every_place_a_value_lives_left_every_way() {
    run_everywhere(&places());
}
