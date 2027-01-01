//! An incremental build equals a clean one (spec §16.6, T-0193).
//!
//! The safety net for building only what an edit can affect: for each scenario below, a
//! project is built, one scripted edit is applied, and it is built again in place; then its
//! `build/` is removed and it is built from clean. The generated C in `build/c` must be the
//! same byte for byte, and the two programs must print the same thing: its build lowers only
//! the modules an edit can affect (T-0349).
//!
//! Today's compiler analyses the whole program on every build, so this passes trivially.
//! It is written first so that each step that starts reusing earlier work (a build stamp, a
//! module's generated files kept when an edit cannot reach it) has to keep it passing. The
//! edits are the ones such reuse is most likely to get wrong: a change in one module that
//! shows up in another's generated code, through a signature, a constant, a default, a
//! generic or `Drop` body, or the reflection table.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::{Condvar, Mutex};

#[path = "../../dz_driver/tests/parallel/mod.rs"]
mod parallel;
#[cfg(feature = "cranelift")]
mod tcc;

fn dz() -> &'static str {
    env!("CARGO_BIN_EXE_dz")
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// One change to a project, by path relative to its root.
enum Edit {
    /// Replace text that occurs exactly once in the file, so an edit that no longer matches
    /// the generator's output fails loudly instead of testing nothing.
    Replace(&'static str, &'static str, &'static str),
    /// Copy a directory in from the 11-module generation (a module added).
    AddModule(&'static str),
    /// Delete a file or a directory (a module removed).
    Remove(&'static str),
}

/// The backend every build of a run uses, and the compiler it is built with.
#[derive(Clone, Copy)]
enum Backend<'a> {
    C(&'a str),
    /// The C of `dz dev`, whose incremental builds are all made by one process (T-1596), or with no
    /// compiler named what it builds with by itself. Its
    /// programs are not run: `tests/dev.rs` runs them.
    Dev(&'a str),
    #[cfg(feature = "cranelift")]
    Cranelift,
}

impl Backend<'_> {
    /// The folder under `build/` its sources are written to.
    fn dir(self) -> &'static str {
        match self {
            Backend::C(_) => "c",
            Backend::Dev(_) => "dev/c",
            #[cfg(feature = "cranelift")]
            Backend::Cranelift => "clif",
        }
    }

    fn language(self) -> &'static str {
        match self {
            Backend::C(_) | Backend::Dev(_) => "C",
            #[cfg(feature = "cranelift")]
            Backend::Cranelift => "machine code",
        }
    }

    /// Whether it writes C, where a build says which of its files an edit changed.
    fn writes_c(self) -> bool {
        matches!(self, Backend::C(_) | Backend::Dev(_))
    }
}

/// Where a scenario's project comes from.
#[derive(Clone, Copy)]
enum Project {
    /// `tools/bench_scale.py generate 10`: modules `m000` (under every other) to `m009`
    /// (under none), and the program `app` running them all.
    Scale,
    /// A project under `tests/run/`.
    Run(&'static str),
}

struct Scenario {
    name: &'static str,
    project: Project,
    /// Applied before the first build: what the edit then changes.
    setup: &'static [Edit],
    /// Applied between the first build and the incremental one.
    edit: &'static [Edit],
    /// Applied after the first build and built incrementally before `edit` is: the build of
    /// `edit` is then the second in a row to lower the same modules, which may put only its
    /// texts into the files (T-0424).
    warm: &'static [Edit],
    /// Whether the build of `edit` puts only its texts into the files, as verify mode says;
    /// `None` where either is right.
    fast: Option<bool>,
}

impl Scenario {
    fn edits(&self) -> impl Iterator<Item = &Edit> {
        self.setup.iter().chain(self.warm).chain(self.edit)
    }
}

impl Edit {
    fn path(&self) -> &'static str {
        match self {
            Edit::Replace(path, ..) | Edit::AddModule(path) | Edit::Remove(path) => path,
        }
    }
}

/// One edit after a whole build, which never puts only texts in: no layout is written by a
/// build that lowered every module.
const ONE_EDIT: Scenario =
    Scenario { name: "", project: Scale, setup: &[], edit: &[], warm: &[], fast: Some(false) };

const M000: &str = "m000/src/m000.dz";
const M001: &str = "m001/src/m001.dz";
const M009: &str = "m009/src/m009.dz";
/// `m001` is the only module that calls into `m000`.
const M001_CALL: &str = "touch0(seed + 1)";
/// The end of `run1`, where a statement can be added to `m001`.
const M001_END: &str = "    return acc\n}";
/// Where `m009` builds a list, and the same with a call of a `List` method nothing else in
/// the program calls: every instance of `List` outside `std` gains it (T-0199).
const M009_SHELF: &str = "let mut shelf0 = Shelf9<Part9_0>{ items: List<Part9_0>() }";
const M009_SHELF_REVERSED: &str =
    "let mut shelf0 = Shelf9<Part9_0>{ items: List<Part9_0>() }\n    shelf0.items.reverse()";

use Edit::*;
use Project::*;

const SCENARIOS: &[Scenario] = &[
    Scenario {
        name: "leaf_body",
        project: Scale,
        setup: &[],
        edit: &[Replace(M009, "return (p.score() + 0) % 1000003", "return (p.score() + 1) % 1000003")],
        ..ONE_EDIT
    },
    // A generated file changed since the build wrote it, by hand or by another tool, is
    // written again, though the edit cannot reach it and its text is the last build's: the
    // build keeps a file it wrote only while the file is as it left it (T-0424).
    Scenario {
        name: "generated_file_changed_by_hand",
        project: Scale,
        setup: &[],
        edit: &[
            Replace(M009, "return (p.score() + 0) % 1000003", "return (p.score() + 1) % 1000003"),
            Replace("build/c/m005.c", "Do not edit.", "Edited by hand."),
        ],
        ..ONE_EDIT
    },
    // The same kind of edit a second time: the first after a whole build puts the files
    // together and writes where each lowered piece is in them; this one puts only its texts
    // in (T-0424).
    Scenario {
        name: "leaf_body_again",
        project: Scale,
        setup: &[],
        warm: &[Replace(M009, "return (p.score() + 0) % 1000003", "return (p.score() + 2) % 1000003")],
        edit: &[Replace(M009, "return (p.score() + 2) % 1000003", "return (p.score() + 1) % 1000003")],
        fast: Some(true),
    },
    Scenario {
        name: "root_body_again",
        project: Scale,
        setup: &[],
        warm: &[Replace(M000, "return (p.score() + 0) % 1000003", "return (p.score() + 2) % 1000003")],
        edit: &[Replace(M000, "return (p.score() + 2) % 1000003", "return (p.score() + 1) % 1000003")],
        fast: Some(true),
    },
    // A body that grows a line, twice: every location and `#line` after it moves, in the
    // module's file and in each file that holds a copy of what is declared below it. Only
    // the root and `m001`, which instantiates `pick0`, are lowered (T-0650). The files are
    // put together whole all the same: the new `%` has a location of its own, and the
    // constructor's temporaries are numbered again.
    Scenario {
        name: "root_body_grows_again",
        project: Scale,
        setup: &[
            Replace(
                M000,
                "pub fn touch0(",
                "pub fn pick0<T: Clone>(x: T) -> T in x@home {\n    let y = x\n    return y\n}\n\npub fn touch0(",
            ),
            Replace(M001, M001_CALL, "touch0(pick0(seed + 1))"),
        ],
        warm: &[Replace(
            M000,
            "weight = (id * 3 + 1) % 1009",
            "weight = (id * 3 + 1) % 1009\n        weight = weight % 1009",
        )],
        edit: &[Replace(
            M000,
            "weight = weight % 1009",
            "weight = weight % 1009\n        weight = weight % 1013",
        )],
        fast: None,
    },
    // A line that moves everything below it and adds nothing: a location is named by its
    // function and its place there, not its line, so only texts change, `pick0`'s instance's
    // among them, and they are put into the files (T-0650).
    Scenario {
        name: "root_body_grows_a_comment",
        project: Scale,
        setup: &[
            Replace(
                M000,
                "pub fn touch0(",
                "pub fn pick0<T: Clone>(x: T) -> T in x@home {\n    let y = x\n    return y\n}\n\npub fn touch0(",
            ),
            Replace(M001, M001_CALL, "touch0(pick0(seed + 1))"),
        ],
        warm: &[Replace(
            M000,
            "weight = (id * 3 + 1) % 1009",
            "weight = (id * 3 + 1) % 1009\n        // grown",
        )],
        edit: &[Replace(M000, "        // grown", "        // grown\n        // again")],
        fast: Some(true),
    },
    // A body edit that makes the first call of a method, after one that did not: a piece is
    // added, so the files are put together whole.
    Scenario {
        name: "first_call_of_a_method_again",
        project: Scale,
        setup: &[],
        warm: &[Replace(M009, "return (p.score() + 0) % 1000003", "return (p.score() + 2) % 1000003")],
        edit: &[Replace(M009, M009_SHELF, M009_SHELF_REVERSED)],
        fast: Some(false),
    },
    // A file changed by hand where an edit could put only its texts in: in one the edit does
    // not change, and in the one it does. The files are put together whole.
    Scenario {
        name: "generated_file_changed_by_hand_again",
        project: Scale,
        setup: &[],
        warm: &[Replace(M009, "return (p.score() + 0) % 1000003", "return (p.score() + 2) % 1000003")],
        edit: &[
            Replace(M009, "return (p.score() + 2) % 1000003", "return (p.score() + 1) % 1000003"),
            Replace("build/c/m005.c", "Do not edit.", "Edited by hand."),
        ],
        fast: Some(false),
    },
    Scenario {
        name: "spliced_file_changed_by_hand",
        project: Scale,
        setup: &[],
        warm: &[Replace(M009, "return (p.score() + 0) % 1000003", "return (p.score() + 2) % 1000003")],
        edit: &[
            Replace(M009, "return (p.score() + 2) % 1000003", "return (p.score() + 1) % 1000003"),
            Replace("build/c/m009.c", "Do not edit.", "Edited by hand."),
        ],
        fast: Some(false),
    },
    // A body edit in a leaf that makes the first call of a generic struct's method: every
    // module's header with an instance of it changes, though no interface did (T-0199).
    Scenario {
        name: "first_call_of_a_method",
        project: Scale,
        setup: &[],
        edit: &[Replace(M009, M009_SHELF, M009_SHELF_REVERSED)],
        ..ONE_EDIT
    },
    // And the last call gone: the method leaves every instance again.
    Scenario {
        name: "last_call_of_a_method",
        project: Scale,
        setup: &[Replace(M009, M009_SHELF, M009_SHELF_REVERSED)],
        edit: &[Replace(M009, M009_SHELF_REVERSED, M009_SHELF)],
        ..ONE_EDIT
    },
    Scenario {
        name: "root_body",
        project: Scale,
        setup: &[],
        edit: &[Replace(M000, "return (p.score() + 0) % 1000003", "return (p.score() + 1) % 1000003")],
        ..ONE_EDIT
    },
    // A body edit to a module every other depends on, which leaves its interface as it was
    // (T-0198): the modules above keep their C.
    Scenario {
        name: "root_constructor_body",
        project: Scale,
        setup: &[],
        edit: &[Replace(M000, "label = format!(\"p0_0_{}\", id)", "label = format!(\"q0_0_{}\", id)")],
        ..ONE_EDIT
    },
    // A body that grows a line moves everything after it, and `pick0<T>`, a generic only
    // `m001` instantiates, is further down: its instance is in `m001`'s C and names its
    // lines in `#line`s, so `m001` must be written again (T-0198).
    Scenario {
        name: "root_body_grows_above_a_generic",
        project: Scale,
        setup: &[
            Replace(
                M000,
                "pub fn touch0(",
                "pub fn pick0<T: Clone>(x: T) -> T in x@home {\n    let y = x\n    return y\n}\n\npub fn touch0(",
            ),
            Replace(M001, M001_CALL, "touch0(pick0(seed + 1))"),
        ],
        edit: &[Replace(
            M000,
            "weight = (id * 3 + 1) % 1009",
            "weight = (id * 3 + 1) % 1009\n        weight = weight % 1009",
        )],
        ..ONE_EDIT
    },
    Scenario {
        name: "root_signature",
        project: Scale,
        setup: &[],
        edit: &[
            Replace(M000, "pub fn touch0(x: i64) -> i64", "pub fn touch0(x: i64, k: i64) -> i64"),
            Replace(M000, "return (p.score() + 0) % 1000003", "return (p.score() + k) % 1000003"),
            Replace(M001, M001_CALL, "touch0(seed + 1, 2)"),
        ],
        ..ONE_EDIT
    },
    Scenario {
        name: "module_added",
        project: Scale,
        setup: &[],
        edit: &[
            AddModule("m010"),
            Replace(
                "dazzle.toml",
                "m009 = { path = \"m009\", open = true }\n",
                "m009 = { path = \"m009\", open = true }\nm010 = { path = \"m010\", open = true }\n",
            ),
            Replace(
                "src/main.dz",
                "    println!(",
                "    total = (total + run10(7)) % 1000003\n    println!(",
            ),
        ],
        ..ONE_EDIT
    },
    Scenario {
        name: "module_removed",
        project: Scale,
        setup: &[],
        edit: &[
            Remove("m009"),
            Replace("dazzle.toml", "m009 = { path = \"m009\", open = true }\n", ""),
            Replace("src/main.dz", "    total = (total + run9(7)) % 1000003\n", ""),
        ],
        ..ONE_EDIT
    },
    Scenario {
        name: "constant",
        project: Scale,
        setup: &[
            Replace(M000, "pub fn touch0(", "pub const BIAS0: i64 = 3\n\npub fn touch0("),
            Replace(M001, M001_CALL, "touch0(seed + BIAS0)"),
        ],
        edit: &[Replace(M000, "BIAS0: i64 = 3", "BIAS0: i64 = 4")],
        ..ONE_EDIT
    },
    Scenario {
        name: "default_argument",
        project: Scale,
        setup: &[
            Replace(M000, "pub fn touch0(x: i64) -> i64", "pub fn touch0(x: i64, k: i64 = 0) -> i64"),
            Replace(M000, "return (p.score() + 0) % 1000003", "return (p.score() + k) % 1000003"),
        ],
        edit: &[Replace(M000, "k: i64 = 0", "k: i64 = 5")],
        ..ONE_EDIT
    },
    Scenario {
        name: "field_default",
        project: Scale,
        setup: &[
            Replace(M000, "pub fn touch0(", "pub struct Knob0 {\n    pub v: i64 = 1\n}\n\npub fn touch0("),
            Replace(M001, M001_CALL, "touch0(seed + Knob0{}.v)"),
        ],
        edit: &[Replace(M000, "pub v: i64 = 1", "pub v: i64 = 2")],
        ..ONE_EDIT
    },
    // A default argument, a field's default and a type's constant that can each panic, so
    // their C names their lines, moved by a line above them. Their functions are written
    // into the caller's file, but where they are no longer counts for every module above
    // (T-0650): they are lowered again with their own module.
    Scenario {
        name: "defaults_move",
        project: Scale,
        setup: &[
            Replace(
                M000,
                "pub fn touch0(x: i64) -> i64",
                "pub fn div0() -> i64 {\n    return 7\n}\n\npub struct Dial0 {\n    pub v: i64 = 1009 / div0()\n    pub const TOP: i64 = 1009 / 7\n}\n\npub fn touch0(x: i64, k: i64 = 1009 / div0()) -> i64",
            ),
            Replace(M000, "return (p.score() + 0) % 1000003", "return (p.score() + k) % 1000003"),
            Replace(M001, M001_CALL, "touch0(seed + Dial0{}.v + Dial0::TOP)"),
        ],
        edit: &[Replace(M000, "pub fn div0() -> i64 {", "// moved\npub fn div0() -> i64 {")],
        ..ONE_EDIT
    },
    // An edit of the program alone, over a module that passes `none` for a C function pointer: the
    // type of that `none`, which nothing else names, is kept with the module (T-1556).
    Scenario {
        name: "callback_left_out",
        project: Run("callback_left_out"),
        setup: &[],
        edit: &[Replace("src/main.dz", "asks::plain(3)", "asks::plain(4)")],
        ..ONE_EDIT
    },
    // A constant of a module, whose value is a function in the C of the module that uses it: a
    // line above it left the old line there (T-1554).
    Scenario {
        name: "constant_moves",
        project: Run("case_of_a_blocks_constant"),
        setup: &[],
        edit: &[Replace("libs/keys/src/keys.dz", "pub const LEFT", "// moved\npub const LEFT")],
        ..ONE_EDIT
    },
    Scenario {
        name: "drop_body",
        project: Scale,
        setup: &[
            Replace(
                M000,
                "pub fn touch0(",
                "pub struct Bell0 {\n    pub n: i64 = 0\n\n    pub fn ring(&self) -> i64 {\n        return n\n    }\n}\n\nimpl Drop for Bell0 {\n    fn drop(&mut self) {\n        println!(\"bell {}\", n)\n    }\n}\n\npub fn touch0(",
            ),
            Replace(M001, M001_END, "    acc = (acc + Bell0{ n: 1 }.ring()) % 1000003\n    return acc\n}"),
        ],
        edit: &[Replace(M000, "println!(\"bell {}\", n)", "println!(\"bell {} rung\", n)")],
        ..ONE_EDIT
    },
    // A body edit in `m000` after which `listed0` no longer builds its result whole, as
    // `reset0` replaces the list with one on the heap: `m001`, which skipped the drop of what
    // `listed0` gave it, must keep it now, though no interface changed. Placement is redone
    // for every module, since what `m000` answers changed (T-0291).
    Scenario {
        name: "root_function_stops_building_whole",
        project: Scale,
        setup: &[
            Replace(
                M000,
                "pub fn touch0(",
                "pub fn reset0(xs: &mut List<i64>) kills xs {\n    xs = List<i64>()\n}\n\npub fn listed0(n: i64) -> List<i64> {\n    let mut xs = List<i64>()\n    xs.push(n)\n    return xs\n}\n\npub fn touch0(",
            ),
            Replace(
                M001,
                M001_END,
                "    let l = listed0(acc)\n    acc = (acc + l.len() as i64) % 1000003\n    return acc\n}",
            ),
        ],
        edit: &[Replace(
            M000,
            "    let mut xs = List<i64>()\n    xs.push(n)",
            "    let mut xs = List<i64>()\n    reset0(&mut xs)\n    xs.push(n)",
        )],
        ..ONE_EDIT
    },
    // And `fill0` no longer keeps the list it is lent where it was built: `m001`'s list,
    // filled by it, keeps its drop.
    Scenario {
        name: "root_function_stops_keeping_what_it_is_lent",
        project: Scale,
        setup: &[
            Replace(
                M000,
                "pub fn touch0(",
                "pub fn fill0(xs: &mut List<i64>, n: i64) kills xs {\n    xs.push(n)\n}\n\npub fn touch0(",
            ),
            Replace(
                M001,
                M001_END,
                "    let mut ys = List<i64>()\n    fill0(&mut ys, acc)\n    acc = (acc + ys.len() as i64) % 1000003\n    return acc\n}",
            ),
        ],
        edit: &[Replace(M000, "    xs.push(n)\n}", "    xs = List<i64>()\n    xs.push(n)\n}")],
        ..ONE_EDIT
    },
    // And `Note0::reword`, which left its text alone, now replaces it with a `String` built
    // on the heap: `m001`'s note, whose drop a region made unnecessary, must run it. What
    // `m000` answers changes twice over: `Note0` is no longer sealed, and `reword` no
    // longer keeps what its `&mut self` is lent.
    Scenario {
        name: "root_method_starts_replacing_a_field",
        project: Scale,
        setup: &[
            Replace(
                M000,
                "pub fn touch0(",
                "pub struct Note0 {\n    pub text: String\n\n    pub fn reword(&mut self) kills self.text {\n    }\n}\n\npub fn touch0(",
            ),
            Replace(
                M001,
                M001_END,
                "    let note = Note0{ text: format!(\"a note long enough to allocate {}\", acc) }\n    acc = (acc + note.text.byte_len() as i64) % 1000003\n    return acc\n}",
            ),
        ],
        edit: &[Replace(
            M000,
            "    pub fn reword(&mut self) kills self.text {\n    }",
            "    pub fn reword(&mut self) kills self.text {\n        text = String::from(\"reworded\")\n    }",
        )],
        ..ONE_EDIT
    },
    // And `keep0`, which only read the text it is given, now keeps it in a list of its own:
    // the argument `m001` built for it no longer stays in the call, and goes to the heap.
    // That is worked out from every body each build (`dz_flow::release::shared_answers`).
    Scenario {
        name: "root_parameter_stops_staying_in_the_call",
        project: Scale,
        setup: &[
            Replace(
                M000,
                "pub fn touch0(",
                "pub fn keep0(s: String) -> i64 {\n    return s.byte_len() as i64\n}\n\npub fn touch0(",
            ),
            Replace(
                M001,
                M001_END,
                "    acc = (acc + keep0(format!(\"a text long enough to allocate {}\", acc))) % 1000003\n    return acc\n}",
            ),
        ],
        edit: &[Replace(
            M000,
            "    return s.byte_len() as i64\n}",
            "    let mut l = List<String>()\n    l.push(s)\n    return l[0].byte_len() as i64\n}",
        )],
        ..ONE_EDIT
    },
    // And `rest0`, which did nothing, now lets go of an `Rc` that `look1` in `m001` was lent and is
    // reading: `m001` must hold one of its own meanwhile, which it left out (T-1365).
    Scenario {
        name: "root_function_starts_replacing_a_handle",
        project: Scale,
        setup: &[
            Replace(
                M000,
                "pub fn touch0(",
                "pub struct Held0 {\n    pub n: i64\n}\n\n#[thread_local]\npub static HELD0: Rc<Held0> = null\n\npub fn rest0() {\n}\n\npub fn touch0(",
            ),
            Replace(
                M001,
                "pub fn touch1(",
                "fn look1(h: &Rc<Held0>) -> i64 {\n    if let &b = h {\n        rest0()\n        return b.n\n    }\n    return 0\n}\n\npub fn touch1(",
            ),
            Replace(
                M001,
                M001_END,
                "    HELD0 = Rc<Held0>(Held0{ n: 7 })\n    acc = (acc + look1(&HELD0)) % 1000003\n    return acc\n}",
            ),
        ],
        edit: &[Replace(M000, "pub fn rest0() {\n}", "pub fn rest0() {\n    HELD0 = null\n}")],
        ..ONE_EDIT
    },
    Scenario {
        name: "reflected_type",
        project: Scale,
        setup: &[
            Replace(M000, "pub fn touch0(", "pub struct Tag0 {\n    pub a: i64 = 1\n}\n\npub fn touch0("),
            Replace(
                M001,
                M001_END,
                "    acc = (acc + typeof<Tag0>().fields().len as i64) % 1000003\n    return acc\n}",
            ),
        ],
        edit: &[Replace(M000, "    pub a: i64 = 1\n", "    pub a: i64 = 1\n    pub b: i64 = 2\n")],
        ..ONE_EDIT
    },
    // The same kinds of edit in hand-written projects, where the edited module is a library
    // the program depends on.
    Scenario {
        name: "generic_body",
        project: Run("generic_methods"),
        setup: &[],
        edit: &[Replace("shapes/src/grid.dz", "while i < n {", "while i < n + 1 {")],
        ..ONE_EDIT
    },
    Scenario {
        name: "dependency_field_default",
        project: Run("dynamic"),
        setup: &[],
        edit: &[Replace("libs/shapes/src/dot.dz", "pub r: f32 = 0.5", "pub r: f32 = 0.25")],
        ..ONE_EDIT
    },
    Scenario {
        name: "reflected_field_added",
        project: Run("reflect"),
        setup: &[],
        edit: &[Replace(
            "src/main.dz",
            "    pub agility:  f32 = 0 `json:\"agi\"`\n",
            "    pub agility:  f32 = 0 `json:\"agi\"`\n    pub luck:     i32 = 2\n",
        )],
        ..ONE_EDIT
    },
    // One type more for the program to reflect on: its table is longer, and so is what the
    // function that reads it allows (T-1062).
    Scenario {
        name: "reflected_type_added",
        project: Run("reflect"),
        setup: &[],
        edit: &[Replace(
            "src/main.dz",
            "    pub agility:  f32 = 0 `json:\"agi\"`\n",
            "    pub agility:  f32 = 0 `json:\"agi\"`\n    pub luck:     u16 = 2\n",
        )],
        ..ONE_EDIT
    },
    // A line added above a closure, whose function is written in the text of the one it is in
    // (T-1062).
    Scenario {
        name: "line_above_a_closure",
        project: Run("case_of_a_blocks_constant"),
        setup: &[],
        edit: &[Replace("src/main.dz", "fn nested(", "// moved\nfn nested(")],
        ..ONE_EDIT
    },
    // An edit of a program whose library keeps instances only it asks for: a field left to
    // its default, a base's, a payload's, and methods a type inherits from its trait (T-1141).
    Scenario {
        name: "kept_library_instances",
        project: Run("kept_instances"),
        setup: &[],
        edit: &[Replace("src/main.dz", "Bus{ n: 3 }", "Bus{ n: 5 }")],
        ..ONE_EDIT
    },
    // A line added above a library's struct whose field has no default written, and above its union whose
    // payload has one: each is made in the program's C, by a function with the field's line (T-1648).
    Scenario {
        name: "line_above_a_library_struct",
        project: Run("kept_instances"),
        setup: &[],
        edit: &[Replace("items/src/items.dz", "pub struct Held", "\npub struct Held")],
        ..ONE_EDIT
    },
    Scenario {
        name: "line_above_a_library_union",
        project: Run("kept_instances"),
        setup: &[
            Replace(
                "items/src/items.dz",
                "pub pair: Pair<i32> }",
                "pub pair: Pair<i32> }\npub fn some_items() -> Deque<u16> { return Deque<u16>() }\npub union Load { Nothing {} Some { items: Deque<u16> = some_items() } }",
            ),
            Replace(
                "src/main.dz",
                "    let held: Held\n",
                "    let held: Held\n    let load: Load = .Some{}\n    switch load {\n        case Some(&s) { println!(\"{}\", s.items.len()) }\n        case Nothing {}\n    }\n",
            ),
        ],
        edit: &[Replace("items/src/items.dz", "pub union Load", "\npub union Load")],
        ..ONE_EDIT
    },
    // The first `parallel` that reaches an `Rc<Texture>` makes its counts atomic, in `std` and
    // in every module with an instance of one (spec §22.4), though no module's own code
    // changed but the one the block is in.
    Scenario {
        name: "first_parallel_block",
        project: Run("handles"),
        setup: &[Replace(
            "src/main.dz",
            "on start() {",
            "fn look(s: &Sprite, n: &mut i32) {\n    n = width_of(s)\n}\n\non start() {",
        )],
        edit: &[Replace(
            "src/main.dz",
            "    println!(\"end\")\n}",
            "    let mut ticks = 0\n    let mut tocks = 0\n    parallel {\n        look(&s, &mut ticks)\n        look(&s, &mut tocks)\n    }\n    println!(\"end {} {}\", ticks, tocks)\n}",
        )],
        ..ONE_EDIT
    },
];

/// The C compiler the C backend's run uses: `DZ_CC`, else the first of `cc`, `clang` and
/// `gcc` that runs. `cl` has no `--version` to ask, and is taken as given.
fn c_compiler() -> Option<String> {
    let runs = |cc: &str| matches!(Command::new(cc).arg("--version").output(), Ok(o) if o.status.success());
    match std::env::var("DZ_CC").ok().filter(|c| !c.is_empty()) {
        Some(cc) if Path::new(&cc).file_stem().is_some_and(|s| s.eq_ignore_ascii_case("cl")) => {
            Some(cc)
        }
        Some(cc) => runs(&cc).then_some(cc),
        None => ["cc", "clang", "gcc"].into_iter().find(|cc| runs(cc)).map(str::to_owned),
    }
}

/// `tools/bench_scale.py generate`, or `None` without a Python to run it.
fn generate(modules: usize, into: &Path) -> Option<PathBuf> {
    let script = repo_root().join("tools/bench_scale.py");
    for python in ["python3", "python"] {
        let Ok(out) = Command::new(python)
            .arg(&script)
            .args(["generate", &modules.to_string()])
            .arg(into)
            .output()
        else {
            continue;
        };
        assert!(
            out.status.success(),
            "bench_scale.py generate failed\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        return Some(into.join("dazzle"));
    }
    None
}

/// Copy a project, leaving out its `build/`.
fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.file_name().is_some_and(|n| n == "build") {
            continue;
        }
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}

fn apply(edits: &[Edit], project: &Path, scale11: &Path) -> Result<(), String> {
    for edit in edits {
        match edit {
            Replace(file, from, to) => {
                let path = project.join(file);
                let text = std::fs::read_to_string(&path).map_err(|e| format!("{file}: {e}"))?;
                // The edits are spelled in LF, but the generator writes CRLF on Windows, as
                // git may check a fixture out. Each file keeps its own line endings: changing
                // them would edit every line, and the next build would compile every module.
                let crlf = text.contains("\r\n");
                let text = text.replace("\r\n", "\n");
                let found = text.matches(from).count();
                if found != 1 {
                    return Err(format!("{file}: {from:?} occurs {found} times, not once"));
                }
                let mut edited = text.replace(from, to);
                if crlf {
                    edited = edited.replace('\n', "\r\n");
                }
                std::fs::write(&path, edited).unwrap();
            }
            AddModule(dir) => copy_dir(&scale11.join(dir), &project.join(dir)),
            Remove(path) => {
                let path = project.join(path);
                if path.is_dir() {
                    std::fs::remove_dir_all(path).unwrap();
                } else {
                    std::fs::remove_file(path).unwrap();
                }
            }
        }
    }
    Ok(())
}

/// One `dz` command on a project, with every variable that changes its output set here
/// rather than inherited: `DZ_INCREMENTAL` says what a build may keep of the last one
/// (`crates/dz/src/reuse.rs`).
/// What came of a build, or of a build and a run.
struct Said {
    good: bool,
    out: String,
    err: String,
}

/// The builds of one project that follow one another.
struct Builds<'a> {
    project: &'a Path,
    backend: Backend<'a>,
    /// `DZ_INCREMENTAL`: `verify`, or for `dz dev`'s where nothing is asked of what it says, the way
    /// a user's are made, which takes half as long. The clean build is compared with either.
    how: &'static str,
    /// The process that makes them, of [`Backend::Dev`].
    kept: Option<(Child, BufReader<ChildStderr>)>,
}

impl Builds<'_> {
    fn make(&mut self, stage: &str) -> Said {
        let Backend::Dev(_) = self.backend else {
            return dz_cmd(stage, self.project, self.backend, self.how);
        };
        let (process, says) = self.kept.get_or_insert_with(|| {
            let mut cmd = command("--builds", self.project, self.backend, self.how);
            // Its times are asked for because it then answers when all it writes is written.
            cmd.arg("--timings").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
            let mut process = cmd.spawn().expect("failed to run dz");
            let says = BufReader::new(process.stderr.take().unwrap());
            (process, says)
        });
        process.stdin.as_mut().unwrap().write_all(b"build\n").expect("it has ended");
        let mut err = String::new();
        loop {
            let mut line = String::new();
            let read = says.read_line(&mut line).expect("it says what is no text");
            assert!(read > 0, "it ended before the build did, having said\n{err}");
            if let Some((before, good)) = line.split_once("\u{1}dz dev built ") {
                err.push_str(before);
                return Said { good: good.trim_end() == "yes", out: String::new(), err };
            }
            err.push_str(&line);
        }
    }
}

impl Drop for Builds<'_> {
    fn drop(&mut self) {
        if let Some((mut process, _)) = self.kept.take() {
            // It ends when it has nothing more to be asked.
            drop(process.stdin.take());
            let _ = process.wait();
        }
    }
}

fn command(stage: &str, project: &Path, backend: Backend, incremental: &str) -> Command {
    let mut cmd = Command::new(dz());
    if let Backend::Dev(_) = backend {
        cmd.arg("dev");
    }
    cmd.arg(stage).arg(project);
    match backend {
        Backend::C(cc) => cmd.args(["--backend", "c", "--cc", cc]),
        Backend::Dev("") => &mut cmd,
        Backend::Dev(cc) => cmd.args(["--cc", cc]),
        #[cfg(feature = "cranelift")]
        Backend::Cranelift => cmd.args(["--backend", "cranelift"]).env_remove("DZ_CLIF_FLAGS"),
    };
    cmd.env("DZ_INCREMENTAL", incremental)
        .env_remove("DZ_CXXFLAGS")
        .env_remove("DZ_CFLAGS")
        .env_remove("DZ_REGIONS");
    cmd
}

fn dz_cmd(stage: &str, project: &Path, backend: Backend, incremental: &str) -> Said {
    let stage = if let Backend::Dev(_) = backend { "--build" } else { stage };
    let made = command(stage, project, backend, incremental).output().expect("failed to run dz");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).replace("\r\n", "\n");
    Said { good: made.status.success(), out: text(&made.stdout), err: text(&made.stderr) }
}

/// The sources in `build/c`, by their paths there, with the project's own path replaced:
/// not what its `obj` and `bin` hold. Of a build that writes no C, the program's object, a
/// character for each byte.
fn generated(project: &Path, backend: Backend) -> BTreeMap<String, String> {
    if !backend.writes_c() {
        let object = project.join("build").join(backend.dir()).join("obj/program.o");
        let Ok(bytes) = std::fs::read(object) else { return BTreeMap::new() };
        return BTreeMap::from([("program.o".into(), bytes.into_iter().map(char::from).collect())]);
    }
    // Every spelling a path can take in the output: as given, through links resolved
    // (macOS's temporary directory), and with forward slashes (Windows). Longest first, so
    // a shorter spelling never replaces part of a longer one.
    let mut spellings = Vec::new();
    let canonical = std::fs::canonicalize(project).unwrap_or_else(|_| project.to_owned());
    for p in [project.to_owned(), canonical] {
        let s = p.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        spellings.push(s.replace('\\', "/"));
        spellings.push(s);
    }
    spellings.sort_by_key(|s| std::cmp::Reverse(s.len()));
    spellings.dedup();

    let mut out = BTreeMap::new();
    let root = project.join("build").join(backend.dir());
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                continue;
            }
            let bytes = std::fs::read(&p).unwrap();
            let mut text = String::from_utf8_lossy(&bytes).into_owned();
            for s in &spellings {
                text = text.replace(s.as_str(), "<project>");
            }
            let name = p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            // Two of what `dz dev` builds are made once, and the next build takes their sources away.
            if ["dz_host.c", "dz_heap.c"].contains(&name.as_str()) {
                continue;
            }
            out.insert(name, text);
        }
    }
    out
}

/// Where two generated trees differ, for a human: the files only one has, and the first
/// differing line of each file both have.
fn differences(inc: &BTreeMap<String, String>, clean: &BTreeMap<String, String>) -> Vec<String> {
    let mut out = Vec::new();
    for name in inc.keys().filter(|k| !clean.contains_key(*k)) {
        out.push(format!("{name}: only in the incremental build"));
    }
    for name in clean.keys().filter(|k| !inc.contains_key(*k)) {
        out.push(format!("{name}: only in the clean build"));
    }
    for (name, a) in inc {
        let Some(b) = clean.get(name) else { continue };
        if a == b {
            continue;
        }
        let line = a.lines().zip(b.lines()).position(|(x, y)| x != y);
        let line = line.unwrap_or_else(|| a.lines().count().min(b.lines().count()));
        out.push(format!(
            "{name}:{}: incremental {:?}, clean {:?}",
            line + 1,
            a.lines().nth(line).unwrap_or("<end>"),
            b.lines().nth(line).unwrap_or("<end>")
        ));
    }
    out
}

fn verify(
    s: &Scenario,
    root: &Path,
    scale: &Path,
    scale11: &Path,
    backend: Backend,
) -> Result<(), String> {
    let lang = backend.language();
    let name = s.name;
    let inc = root.join(name).join("inc");
    match s.project {
        Scale => copy_dir(scale, &inc),
        Run(fixture) => copy_dir(&repo_root().join("tests/run").join(fixture), &inc),
    }
    apply(s.setup, &inc, scale11)?;

    let verifies = !matches!(backend, Backend::Dev(_)) || s.fast == Some(true);
    let how = if verifies { "verify" } else { "1" };
    let mut builds = Builds { project: &inc, backend, how, kept: None };
    let first = builds.make("build");
    if !first.good {
        return Err(format!("the first build failed\n{}", first.err));
    }

    let before = generated(&inc, backend);
    if before.is_empty() {
        return Err(format!("the first build generated no {lang} in build/{}", backend.dir()));
    }

    if !s.warm.is_empty() {
        apply(s.warm, &inc, scale11)?;
        let warm = builds.make("build");
        if !warm.good {
            return Err(format!("the build of the warming edit failed\n{}", warm.err));
        }
    }
    apply(s.edit, &inc, scale11)?;
    let again = builds.make("run");
    // What it still has open, a removal of its folder would leave.
    drop(builds);
    // Verify mode says when it put only the edit's texts in, and that they agreed.
    let spliced = again.err.contains("texts put into");
    if backend.writes_c() && verifies && s.fast.is_some_and(|fast| fast != spliced) {
        return Err(format!(
            "the build of the edit {} only the edit's texts into the files\n{}",
            if spliced { "put" } else { "did not put" },
            again.err
        ));
    }
    // A removed module's files included: the build deletes them (T-0194).
    let after = generated(&inc, backend);
    // The clean build is of the same folder, its `build/` gone: the C output names a string
    // literal by its text, and a panic's location holds the source's full path.
    let _ = std::fs::remove_dir_all(inc.join("build"));
    let fresh = dz_cmd("run", &inc, backend, "0");
    if !fresh.good {
        return Err(format!("the clean build of the edited project failed\n{}", fresh.err));
    }
    if !again.good {
        return Err(format!(
            "the incremental build failed where a clean one succeeded\n{}",
            again.err
        ));
    }
    let fresh_c = generated(&inc, backend);
    let diffs = differences(&after, &fresh_c);
    if !diffs.is_empty() {
        return Err(format!("the generated {lang} differs:\n  {}", diffs.join("\n  ")));
    }
    // An edit that changes no generated code would pass however stale a build was. Some change
    // only what C says around the code: a name, or the order of its files.
    if backend.writes_c() && before == fresh_c {
        return Err(format!(
            "the edit changed no generated {lang}, so this scenario tests nothing"
        ));
    }
    if again.out != fresh.out && !matches!(backend, Backend::Dev(_)) {
        return Err(format!(
            "the programs print different things\nincremental:\n{}\nclean:\n{}",
            again.out, fresh.out
        ));
    }
    Ok(())
}

#[test]
fn an_incremental_c_build_equals_a_clean_one() {
    let Some(cc) = c_compiler() else {
        eprintln!("skipping: no C compiler available");
        return;
    };
    every_scenario(Backend::C(&cc), "c");
}

/// The same of what `dz dev` builds, which one process does again and again (T-1596).
#[test]
fn what_dz_dev_builds_again_equals_a_clean_build() {
    let Some(cc) = c_compiler() else {
        eprintln!("skipping: no C compiler available");
        return;
    };
    every_scenario(Backend::Dev(&cc), "dev");
}

/// The same of `--backend cranelift` (T-1062), whose object must be the clean build's.
#[test]
#[cfg(feature = "cranelift")]
fn an_incremental_cranelift_build_equals_a_clean_one() {
    if tcc::no_linker() {
        return;
    }
    every_scenario(Backend::Cranelift, "clif");
}

/// A game over a binding, in which a line of one short function changes: that function and what goes
/// around it are lowered, and none of the binding's or `std`'s. All of them were, on each reload, for any of three
/// things this binding has: a header of its own name, a function used as a value whose type says what its result
/// is in, and a static of a generic type.
#[test]
fn a_reload_lowers_only_what_changed() {
    #[cfg(feature = "cranelift")]
    if tcc::no_linker() {
        return;
    }
    let Some(cc) = c_compiler() else {
        eprintln!("skipping: no C compiler available");
        return;
    };
    let root = std::env::temp_dir().join(format!("dz_incremental_few_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let files = [
        (
            "dazzle.toml",
            "[module]\nname = \"game\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
             scores = { path = \"scores\" }\nstd = { open = true }\n",
        ),
        (
            "src/main.dz",
            "struct Game {\n    pub score: i32 = 0\n}\n\non start() -> Game {\n    scores::keep(5)\n    \
             return Game{}\n}\n\non tick(game: &mut Game) -> Flow {\n    game.score += 10\n    \
             println!(\"{} of {}\", game.score, scores::best(game.score))\n    return .Stop\n}\n",
        ),
        (
            "scores/dazzle.toml",
            "[module]\nname = \"scores\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
             std = { open = true }\nnative = { cpp = \"scores\" }\n\n[cpp.libs.scores]\n\
             root = \"vendor\"\ninclude_dirs = [\".\"]\nimport = [\"scores.h\"]\nkeeps = []\nthread_safe = true\n",
        ),
        (
            "scores/vendor/scores.h",
            "static inline int scores_higher(int a, int b) { return a > b ? a : b; }\n",
        ),
        (
            "scores/src/scores.dz",
            "static KEPT: Mutex<List<i32>> = Mutex<List<i32>>(List<i32>())\n\n\
             static CHOOSE: fn(xs: &List<i32>) -> &i32 in xs@items = last\n\n\
             fn last(xs: &List<i32>) -> &i32 in xs@items {\n    return &xs[xs.len() - 1]\n}\n\n\
             pub fn keep(score: i32) {\n    KEPT.lock().get_mut().push(score)\n}\n\n\
             pub fn best(score: i32) -> i32 {\n    let kept = KEPT.lock()\n    \
             return unsafe { native::scores_higher(score, CHOOSE(kept.get())) }\n}\n",
        ),
    ];
    for (name, text) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    // `dz dev` builds with Cranelift where nothing else is asked for, and with C where it is.
    for (how, cc) in [("c", &*cc), ("default", "")] {
        let _ = std::fs::remove_dir_all(root.join("build"));
        let main = root.join("src/main.dz");
        let text = std::fs::read_to_string(&main).unwrap();
        let mut builds =
            Builds { project: &root, backend: Backend::Dev(cc), how: "verify", kept: None };
        let mut lowered = || {
            let said = builds.make("build");
            assert!(said.good, "{how}: {}", said.err);
            let line = said.err.lines().find(|l| l.ends_with(" functions were lowered"));
            let n =
                line.and_then(|l| l.split(' ').rev().nth(3)).and_then(|n| n.parse::<usize>().ok());
            n.unwrap_or_else(|| panic!("{how}: {}", said.err))
        };
        lowered();
        for points in ["20", "30"] {
            std::fs::write(&main, text.replace("+= 10", &format!("+= {points}"))).unwrap();
            let few = lowered();
            assert!(few <= 8, "{how}: {few}");
        }
        std::fs::write(&main, text).unwrap();
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// One of as many scenarios as the machine has cores, whichever test it is of. The three tests run at
/// once, and with a scenario on each core for each of them, 55 `dz` and 200 of the C compiler's
/// processes took the 21 GB a machine of 32 had left.
struct Turn;

static TAKEN: Mutex<usize> = Mutex::new(0);
static GIVEN_BACK: Condvar = Condvar::new();

impl Turn {
    fn take() -> Turn {
        let most = std::thread::available_parallelism().map_or(4, |n| n.get());
        let taken = TAKEN.lock().unwrap();
        *GIVEN_BACK.wait_while(taken, |taken| *taken >= most).unwrap() += 1;
        Turn
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *TAKEN.lock().unwrap() -= 1;
        GIVEN_BACK.notify_one();
    }
}

fn every_scenario(backend: Backend, tag: &str) {
    // Per process: another `cargo test` on the same machine must not build in this folder.
    let root = std::env::temp_dir().join(format!("dz_incremental_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    // The 11-module project is where an added module comes from: its `m010` depends on
    // modules the 10-module one already has.
    let scale = generate(10, &root.join("scale10"));
    let scale11 = generate(11, &root.join("scale11"));
    let (scale, scale11) = match (scale, scale11) {
        (Some(a), Some(b)) => (a, b),
        _ => {
            eprintln!("no Python to run tools/bench_scale.py: only the tests/run scenarios run");
            (PathBuf::new(), PathBuf::new())
        }
    };
    let runnable: Vec<&Scenario> = SCENARIOS
        .iter()
        .filter(|s| matches!(s.project, Run(_)) || !scale.as_os_str().is_empty())
        // One that changes a C file the last build wrote is of a build that writes them there.
        .filter(|s| backend.dir() == "c" || !s.edits().any(|e| e.path().starts_with("build/c/")))
        .collect();

    let mut failures = parallel::filter_map(&runnable, |s| {
        let _turn = Turn::take();
        verify(s, &root, &scale, &scale11, backend).err().map(|e| format!("{}: {e}", s.name))
    });
    failures.sort();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    let _ = std::fs::remove_dir_all(&root);
}
