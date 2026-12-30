//! The aliasing matrix: every way two arguments can be, or not be, one place, passed to
//! every kind of code that reads one while writing the other (spec §6.7, §22.3, §22.4).
//!
//! Each hole found in M19 was found by asking "what if I pass the same list twice?": a
//! function's two parameters reaching one list (T-0268), a parameter inside an `Rc`'s value
//! beside another `Rc`. Each rule had a test, but no test tried every pair against every rule,
//! so this one does. A **pair** is two arguments at a call, `&mut xs` and `&xs`, and whether
//! they may be one place. A **use** is what receives them: a function that kills through the
//! first, one that only writes it, a `parallel` block or a `parallel for` writing through the
//! first while reading the second, inside a function or written in place. Each use says what
//! a pair that may alias must produce, and every pair that cannot must be accepted.
//!
//! The first argument is always a `List<i32>` place. The second is any of the shapes in
//! [`KINDS`] that can reach one: a list, a slice of one, an `Rc`, a `Weak`, a `Box`, an array,
//! a struct, a tuple, or a view struct (T-0276).
//!
//! A combination the compiler gets wrong today is listed in `KNOWN`, with its task: the test
//! holds it to today's behaviour, so the day it is fixed the test says to take it off.

mod parallel;

/// The program every case is written into: the helpers each kind needs, and places of every
/// shape. Each kind's `len` and `count` functions are written from [`KINDS`].
const SETUP: &str = "\
struct Pair {
    pub left: List<i32>
    pub right: List<i32>
}

view struct Look {
    m_of: &List<i32>
    tie @of = m_of

    pub Look(of: &List<i32> into @of) {
        m_of = of
    }

    pub fn of(&self) -> &List<i32> in self@of {
        return m_of
    }
}

fn bump(a: &mut List<i32>) {
    if a.len() > 0 {
        a[0] += 1
    }
}

fn grow(a: &mut List<i32>) kills a@items {
    a.push(1)
}
";

/// What a use's second argument is, and how code reads the list it reaches.
struct Kind {
    /// Its type as a parameter.
    ty: &'static str,
    /// A function's name, of `fn NAME(b: TY) -> i32`, given `BODY` as its body.
    len: &'static str,
    len_body: &'static str,
    /// Opens a block in which `l` is the list, or the slice, `b` reaches.
    open: &'static str,
    /// Whether `l` has an element, and a view of its first.
    nonempty: &'static str,
}

const LIST: Kind = Kind {
    ty: "&List<i32>",
    len: "blen",
    len_body: "return b.len() as i32",
    open: "if true {\n        let l = b",
    nonempty: "l.len() > 0",
};
const RC: Kind = Kind {
    ty: "&Rc<List<i32>>",
    len: "rlen",
    len_body: "if let &l = b {\n        return l.len() as i32\n    }\n    return 0",
    open: "if let &l = b {",
    nonempty: "l.len() > 0",
};
const WEAK: Kind = Kind {
    ty: "&Weak<List<i32>>",
    len: "wlen",
    len_body: "if let &l = b {\n        return l.len() as i32\n    }\n    return 0",
    open: "if let &l = b {",
    nonempty: "l.len() > 0",
};
const BOX: Kind = Kind {
    ty: "&Box<List<i32>>",
    len: "xlen",
    len_body: "if let &l = b {\n        return l.len() as i32\n    }\n    return 0",
    open: "if let &l = b {",
    nonempty: "l.len() > 0",
};
const SLICE: Kind = Kind {
    ty: "&[]i32",
    len: "slen",
    len_body: "return b.len as i32",
    open: "if true {\n        let l = b",
    nonempty: "l.len > 0",
};
const ARRAY: Kind = Kind {
    ty: "&[2]List<i32>",
    len: "alen",
    len_body: "return b[0].len() as i32",
    open: "if true {\n        let l = &b[0]",
    nonempty: "l.len() > 0",
};
const PAIR: Kind = Kind {
    ty: "&Pair",
    len: "plen",
    len_body: "return b.left.len() as i32",
    open: "if true {\n        let l = &b.left",
    nonempty: "l.len() > 0",
};
const TUPLE: Kind = Kind {
    ty: "&(List<i32>, List<i32>)",
    len: "tlen",
    len_body: "return b.0.len() as i32",
    open: "if true {\n        let l = &b.0",
    nonempty: "l.len() > 0",
};
const VIEW: Kind = Kind {
    ty: "&Look",
    len: "vlen",
    len_body: "return b.of().len() as i32",
    open: "if true {\n        let l = b.of()",
    nonempty: "l.len() > 0",
};

const KINDS: &[&Kind] = &[&LIST, &RC, &WEAK, &BOX, &SLICE, &ARRAY, &PAIR, &TUPLE, &VIEW];

impl Kind {
    /// `count_NAME(b, out)`, which writes the length through `out`, so a `parallel` block's
    /// call can read `b`.
    fn count(&self) -> String {
        format!("count_{}", self.len)
    }
}

/// `(name, first argument, second argument, its kind, whether they may be one place, the
/// statement the call is written inside, `BODY` standing for the call, if any)`.
type Pair = (&'static str, &'static str, &'static str, &'static Kind, bool, Option<&'static str>);

const PAIRS: &[Pair] = &[
    ("same_local", "xs", "xs", &LIST, true, None),
    ("two_locals", "xs", "ys", &LIST, false, None),
    ("same_field", "p.left", "p.left", &LIST, true, None),
    ("two_fields", "p.left", "p.right", &LIST, false, None),
    ("same_element", "ls[0]", "ls[0]", &LIST, true, None),
    ("two_elements", "ls[0]", "ls[1]", &LIST, false, None),
    ("elements_by_index", "ls[i]", "ls[j]", &LIST, true, None),
    // `v` is the value inside `rc`; `rc2` is another `Rc` to it, which nothing at compile time
    // can tell from one to another value (spec §14.5).
    ("rc_value_and_its_rc", "v", "rc", &RC, true, Some("if let &mut v = rc {\nBODY\n}")),
    ("rc_value_and_another_rc", "v", "rc2", &RC, true, Some("if let &mut v = rc {\nBODY\n}")),
    ("local_and_an_rc", "xs", "rc2", &RC, false, None),
    // A `Weak` may reach the value of any `Rc` of its type, as another `Rc` may (§14.5).
    ("rc_value_and_a_weak", "v", "w", &WEAK, true, Some("if let &mut v = rc {\nBODY\n}")),
    ("local_and_a_weak", "xs", "w", &WEAK, false, None),
    // A `Box`'s value is in the `Box` (D-0094 point 3).
    ("box_value_and_its_box", "v", "bx", &BOX, true, Some("if let &mut v = bx {\nBODY\n}")),
    ("local_and_a_box", "xs", "bx", &BOX, false, None),
    // A slice points into the list's items, which a kill of `@items` frees.
    ("slice_of_the_list", "xs", "xs[0..1]", &SLICE, true, None),
    ("open_slice_of_the_list", "xs", "xs[..]", &SLICE, true, None),
    ("slice_of_another_list", "xs", "ys[0..1]", &SLICE, false, None),
    ("slice_of_the_element", "ls[0]", "ls[0][0..1]", &SLICE, true, None),
    ("slice_of_another_element", "ls[0]", "ls[1][0..1]", &SLICE, false, None),
    // A struct, a tuple or an array beside a part of itself, and beside another.
    ("struct_and_its_field", "p.left", "p", &PAIR, true, None),
    ("local_and_a_struct", "xs", "p", &PAIR, false, None),
    ("same_tuple_part", "t.0", "t.0", &LIST, true, None),
    ("two_tuple_parts", "t.0", "t.1", &LIST, false, None),
    ("tuple_and_its_part", "t.0", "t", &TUPLE, true, None),
    ("same_array_element", "arr[0]", "arr[0]", &LIST, true, None),
    ("two_array_elements", "arr[0]", "arr[1]", &LIST, false, None),
    ("array_elements_by_index", "arr[i]", "arr[j]", &LIST, true, None),
    ("array_and_its_element", "arr[0]", "arr", &ARRAY, true, None),
    ("local_and_an_array", "xs", "arr", &ARRAY, false, None),
    // A view struct reaches what it views (§6.7).
    ("view_of_the_list", "xs", "look", &VIEW, true, Some("let look = Look(&xs)\nBODY")),
    ("view_of_another_list", "xs", "look", &VIEW, false, Some("let look = Look(&ys)\nBODY")),
];

/// What a pair that may alias must produce in a use.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Expect {
    /// Refused, with any of these codes.
    Refused(&'static [&'static str]),
    /// Accepted: one thread reads after another writes, which D-0094 allows.
    Accepted,
}

/// `(name, the functions it declares, taking `a` and `b`, or `None` when the use is written in
/// place; the statements that use the two arguments; what a pair that may alias produces)`.
/// `@A` and `@B` in the statements are the two arguments, `@F` the function's name, `@G` a second
/// function's; in the functions, `BT` is the second argument's type, `BLEN` its `len`,
/// `COUNT` its `count`, `OPEN` and `NONEMPTY` its kind's.
struct Use {
    name: &'static str,
    function: Option<&'static str>,
    call: &'static str,
    alias: Expect,
}

const USES: &[Use] = &[
    // One thread: a kill through `a` ends what `b` points at (DZ0420).
    Use {
        name: "kills",
        function: Some("fn @F(a: &mut List<i32>, b: BT) kills a@items {\n    a.push(BLEN(b))\n}"),
        call: "@F(&mut @A, &@B)",
        alias: Expect::Refused(&["DZ0420", "DZ0413"]),
    },
    // One thread: a view through `b` kept across the kill would point at freed memory, which
    // only the caller can see; the function itself is right for every `a` apart from `b`.
    Use {
        name: "kills_keeping_a_view",
        function: Some("fn @F(a: &mut List<i32>, b: BT) kills a@items {\n    OPEN\n        if NONEMPTY {\n            let first = &l[0]\n            a.push(1)\n            a[0] = first\n        }\n    }\n}"),
        call: "@F(&mut @A, &@B)",
        alias: Expect::Refused(&["DZ0420", "DZ0413"]),
    },
    // One thread: a write that kills nothing, beside a read, is allowed (D-0094).
    Use {
        name: "writes",
        function: Some("fn @F(a: &mut List<i32>, b: BT) {\n    if a.len() > 0 {\n        a[0] = BLEN(b)\n    }\n}"),
        call: "@F(&mut @A, &@B)",
        alias: Expect::Accepted,
    },
    // The kill through a method's receiver, its first argument (§7.6).
    Use {
        name: "method_kills",
        function: Some("trait Pushes {\n    fn @F(&mut self, b: BT) kills self\n}\n\nimpl Pushes for List<i32> {\n    fn @F(&mut self, b: BT) kills self@items {\n        self.push(BLEN(b))\n    }\n}"),
        call: "@A.@F(&@B)",
        alias: Expect::Refused(&["DZ0420", "DZ0413"]),
    },
    // A write through the receiver, beside a read: allowed, as `writes` is.
    Use {
        name: "method_writes",
        function: Some("trait Writes {\n    fn @F(&mut self, b: BT)\n}\n\nimpl Writes for List<i32> {\n    fn @F(&mut self, b: BT) {\n        if self.len() > 0 {\n            self[0] = BLEN(b)\n        }\n    }\n}"),
        call: "@A.@F(&@B)",
        alias: Expect::Accepted,
    },
    // The kill in a generic callee, checked once for every element type (§8).
    Use {
        name: "generic_kills",
        function: Some("fn @F<T>(a: &mut List<T>, b: BT) kills a@items, a[*] {\n    if BLEN(b) > 0 {\n        a.clear()\n    }\n}"),
        call: "@F(&mut @A, &@B)",
        alias: Expect::Refused(&["DZ0420", "DZ0413"]),
    },
    // The kill through a function value, whose type carries the clause (§6.7).
    Use {
        name: "function_value_kills",
        function: Some("fn @F(a: &mut List<i32>, b: BT) kills a@items {\n    a.push(BLEN(b))\n}"),
        call: "let f: fn(a: &mut List<i32>, b: BT) kills a@items = @F\nf(&mut @A, &@B)",
        alias: Expect::Refused(&["DZ0420", "DZ0413"]),
    },
    // Two threads, in place: one call writes what the other reads (DZ0424).
    Use {
        name: "block_in_place",
        function: None,
        call: "let mut n = 0\nparallel {\n    bump(&mut @A)\n    COUNT(&@B, &mut n)\n}",
        alias: Expect::Refused(&["DZ0424"]),
    },
    // The same, the calls inside a function given the two: its `lends a` keeps them apart at
    // the call (DZ0434, T-0268).
    Use {
        name: "block_in_function",
        function: Some("fn @F(a: &mut List<i32>, b: BT) lends a {\n    let mut n = 0\n    parallel {\n        bump(a)\n        COUNT(b, &mut n)\n    }\n}"),
        call: "@F(&mut @A, &@B)",
        alias: Expect::Refused(&["DZ0434"]),
    },
    // A block that grows the list on another thread: its `kills` keeps it apart already.
    Use {
        name: "growing_block_in_function",
        function: Some("fn @F(a: &mut List<i32>, b: BT) kills a@items lends a {\n    let mut n = 0\n    parallel {\n        grow(a)\n        COUNT(b, &mut n)\n    }\n}"),
        call: "@F(&mut @A, &@B)",
        alias: Expect::Refused(&["DZ0420", "DZ0413"]),
    },
    // A function that passes its parameters on to one that lends: it lends in turn (§22.12).
    Use {
        name: "passed_on_to_a_block",
        function: Some("fn @G(a: &mut List<i32>, b: BT) lends a {\n    let mut n = 0\n    parallel {\n        bump(a)\n        COUNT(b, &mut n)\n    }\n}\n\nfn @F(a: &mut List<i32>, b: BT) lends a {\n    @G(a, b)\n}"),
        call: "@F(&mut @A, &@B)",
        alias: Expect::Refused(&["DZ0434"]),
    },
    // A block one of whose calls runs a block of its own, given the two.
    Use {
        name: "block_inside_a_block",
        function: Some("fn @F(a: &mut List<i32>, b: BT) lends a {\n    let mut n = 0\n    parallel {\n        bump(a)\n        COUNT(b, &mut n)\n    }\n}"),
        call: "let mut n = 0\nparallel {\n    @F(&mut @A, &@B)\n    COUNT(&@B, &mut n)\n}",
        alias: Expect::Refused(&["DZ0434", "DZ0424"]),
    },
    // Passes writing their elements while each reads the other list, in place (DZ0433).
    Use {
        name: "loop_in_place",
        function: None,
        call: "parallel for &mut x in @A {\n    x += BLEN(&@B)\n}",
        alias: Expect::Refused(&["DZ0433", "DZ0424"]),
    },
    // The same inside a function given the two: the passes write what `a` reaches, so the
    // function `lends a` though nothing grows (T-0268).
    Use {
        name: "loop_in_function",
        function: Some("fn @F(a: &mut List<i32>, b: BT) lends a {\n    parallel for &mut x in a {\n        x += BLEN(b)\n    }\n}"),
        call: "@F(&mut @A, &@B)",
        alias: Expect::Refused(&["DZ0434"]),
    },
    // A loop inside one of a block's calls, the block reading the second beside it.
    Use {
        name: "loop_inside_a_block",
        function: Some("fn @F(a: &mut List<i32>, b: BT) lends a {\n    parallel for &mut x in a {\n        x += BLEN(b)\n    }\n}"),
        call: "let mut n = 0\nparallel {\n    @F(&mut @A, &@B)\n    COUNT(&@B, &mut n)\n}",
        alias: Expect::Refused(&["DZ0434", "DZ0424"]),
    },
];

/// Combinations the compiler gets wrong today, by `use/pair`, with the task that fixes each.
/// Each is held to what it does now, so fixing one fails the test until it is taken off.
// None today: T-0268, T-0272, T-0273 and T-0281, which it found, are fixed.
const KNOWN: &[(&str, &str)] = &[];

/// Indents every line of `s` by four spaces.
fn indent(s: &str) -> String {
    s.lines().map(|l| format!("    {l}\n")).collect()
}

/// The program for one use of one pair.
fn program(u: &Use, pair: &Pair) -> String {
    let (_, a, b, kind, _, wrap) = *pair;
    let fill = |s: &str| {
        s.replace("BLEN", kind.len)
            .replace("COUNT", &kind.count())
            .replace("OPEN", kind.open)
            .replace("NONEMPTY", kind.nonempty)
            .replace("BT", kind.ty)
            .replace("@F", "use_them")
            .replace("@G", "lend_them")
    };
    let mut call = fill(&u.call.replace("@A", a).replace("@B", b));
    if let Some(wrap) = wrap {
        call = wrap.replace("BODY", indent(&call).trim_end());
    }
    let body = indent(&call);
    let function = u.function.map(|f| format!("{}\n", fill(f))).unwrap_or_default();
    let helpers: String = KINDS
        .iter()
        .map(|k| {
            format!(
                "fn {len}(b: {ty}) -> i32 {{\n    {body}\n}}\n\nfn {count}(b: {ty}, out: &mut \
                 i32) {{\n    out = {len}(b)\n}}\n\n",
                len = k.len,
                ty = k.ty,
                body = k.len_body,
                count = k.count()
            )
        })
        .collect();
    format!(
        "{SETUP}\n{helpers}{function}\non start() {{\n    let mut xs = List<i32>()\n    xs.push(1)\n    \
         let mut ys = List<i32>()\n    ys.push(2)\n    let mut p = Pair{{ left: List<i32>(), \
         right: List<i32>() }}\n    let mut ls = List<List<i32>>()\n    ls.push(List<i32>())\n    \
         ls.push(List<i32>())\n    let i: usize = 0\n    let j: usize = 1\n    let mut rc = \
         Rc<List<i32>>(List<i32>())\n    let rc2 = rc.clone()\n    let w = Weak<List<i32>>(&rc)\n    \
         let mut bx = Box<List<i32>>(List<i32>())\n    let mut t = (List<i32>(), List<i32>())\n    \
         let mut arr = [List<i32>(), List<i32>()]\n{body}}}\n"
    )
}

/// The error codes analysing `code` produces, in order.
fn errors(dir: &std::path::Path, code: &str) -> (Vec<&'static str>, String) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"aliasing\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { \
         open = true }\n\n[build]\noutput = \"executable\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), code).unwrap();
    let analysis = dz_driver::analyse(dir);
    let got = analysis
        .diags
        .iter()
        .filter(|d| d.severity == dz_diag::Severity::Error)
        .filter_map(|d| d.code)
        .collect();
    let rendered = dz_diag::render_to_string(&analysis.map, &analysis.diags);
    let _ = std::fs::remove_dir_all(dir);
    (got, rendered)
}

#[test]
fn every_pair_is_kept_apart_where_a_rule_needs_it() {
    let cases: Vec<(&Use, &Pair)> =
        USES.iter().flat_map(|u| PAIRS.iter().map(move |p| (u, p))).collect();
    let count = cases.len();
    let mut failures = parallel::filter_map(&cases, |&(u, pair)| {
        let name = format!("{}/{}", u.name, pair.0);
        let dir = std::env::temp_dir().join(format!("dz_aliasing_{}_{}", u.name, pair.0));
        let code = program(u, pair);
        let (got, rendered) = errors(&dir, &code);
        let wanted = if pair.4 { u.alias } else { Expect::Accepted };
        let right = match wanted {
            Expect::Accepted => got.is_empty(),
            Expect::Refused(codes) => !got.is_empty() && got.iter().all(|c| codes.contains(c)),
        };
        let known = KNOWN.iter().find(|(k, _)| *k == name).map(|(_, task)| *task);
        match (right, known) {
            (true, None) => None,
            (false, Some(_)) => None,
            (true, Some(task)) => Some(format!(
                "{name}: now right ({wanted:?}); {task} fixed it, so take it off `KNOWN`"
            )),
            (false, None) => {
                Some(format!("{name}: expected {wanted:?}, got {got:?}\n{code}\n{rendered}"))
            }
        }
    });
    failures.sort();
    assert!(
        failures.is_empty(),
        "{} of {count} cases failed:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}
