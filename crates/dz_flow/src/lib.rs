//! Ownership and flow analysis (spec §6).
//!
//! Everything here is a consequence of one sentence in §6.3: a type that owns a resource
//! is **move-only**, and every other rule is about keeping track of where the one live
//! copy is. Six things are checked:
//!
//! * a move-only value used where a copy would be needed (`DZ0403`);
//! * a value read after it was moved out of, on any path (`DZ0401`, `DZ0404`);
//! * `move` out of somewhere the function does not own (`DZ0402`);
//! * a value-returning function with a path that falls off the end (`DZ0405`);
//! * a binding nothing reads — a warning, not an error (`DZ0406`);
//! * a view kept from a temporary that is dropped at the end of its statement (`DZ0407`).
//!
//! **This pass reads the HIR and nothing else.** It needs a name to be a `LocalId` so a
//! place can be a map key, and every expression to carry its type so "is this move-only?"
//! is a lookup rather than an inference — which is exactly what §17.1 says the HIR is for.
//!
//! The analysis is *structured*, not a CFG: it walks the tree, threading a set of moved
//! places and merging at each join with a union. Union is the right merge because spec
//! §6.4 says a value moved on *some* path reaching a use is an error there, not only one
//! moved on all of them. That is stricter than a may/must distinction would be, and it is
//! the answer that produces the diagnostic the programmer needs.

use std::collections::HashMap;

use dz_check::TypeTable;
use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_hir::ty::Ty;
use dz_hir::{self as hir, BlockId, ExprId, Hir, LocalId, StmtId};
use dz_resolve::Resolution;
use dz_span::{FileId, SourceMap, Span};

pub mod arenas;
pub mod births;
pub mod cache;
pub(crate) mod drop_points;
mod freed;
pub mod given;
pub mod implicit;
pub mod no_heap;
pub mod opening;
pub mod placement;
pub mod rc_writes;
pub mod release;
mod reload;
pub mod steps;
pub(crate) mod storing;
pub(crate) mod thread_reads;
pub mod ties;
mod unread;
pub mod views;

/// Check every body in the program.
///
/// `map` is read only to lay out a fix's edit, as in `dz_check::check`: a tie the fix
/// declares goes on a line of its own among the type's members (spec §6.7).
pub fn check(hir: &Hir, table: &TypeTable, res: &Resolution, map: &SourceMap) -> Diagnostics {
    check_files(hir, table, res, map, None)
}

/// [`check`], for the bodies written in `only`'s files, or every body for `None`. A body is
/// checked against other functions' signatures alone, so the bodies of a module nothing
/// changed for need no checking again (T-0197).
///
/// `std`'s bodies are never checked here. They are the same in every program, and a body is
/// checked against signatures alone, so nothing a program declares can change what they
/// say; checking them was about a third of a small program's analysis (T-0025). The test
/// suite runs [`check_std`] instead, with each of `std`'s `#if` branches.
pub fn check_files(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    map: &SourceMap,
    only: Option<&std::collections::HashSet<FileId>>,
) -> Diagnostics {
    check_files_with(hir, table, res, map, only, None, None)
}

/// [`check_files`], answering each body whose text and the program's interface are what
/// they were in an earlier analysis from `cache` rather than checking it again, and leaving
/// in `cache` what this one found (T-0023). `salt` is whatever else decides what the
/// program's text means: the `#if` flags, the headers imported.
pub fn check_files_cached(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    map: &SourceMap,
    cache: &mut cache::BodyCache,
    salt: u64,
) -> Diagnostics {
    // Which `Rc` values a call writes is read from the callee's body, not its signature, so
    // a change to any body may change another's findings (T-0544).
    let writes = rc_writes::RcWrites::of(hir, table, res);
    let salt = salt ^ writes.fingerprint().rotate_left(17);
    cache.begin(cache::interface(hir, map, salt));
    check_files_with(hir, table, res, map, None, Some(cache), Some(writes))
}

fn check_files_with(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    map: &SourceMap,
    only: Option<&std::collections::HashSet<FileId>>,
    mut cache: Option<&mut cache::BodyCache>,
    writes: Option<rc_writes::RcWrites>,
) -> Diagnostics {
    let writes =
        std::sync::Arc::new(writes.unwrap_or_else(|| rc_writes::RcWrites::of(hir, table, res)));
    let prelude = prelude_files(res);
    let mut diags = Diagnostics::new();
    let mut unread = unread::Unread::default();
    let names = unread::Names::of(hir, table, res, map);
    // Each body, with what an earlier analysis found in it, or what it is to be kept as.
    let mut bodies: Vec<(&hir::Body, Known)> = Vec::new();
    for (_, body) in hir.bodies() {
        if prelude.contains(&body.file) || only.is_some_and(|only| !only.contains(&body.file)) {
            continue;
        }
        let known = match (cache.as_deref_mut(), cache::key(map, body)) {
            (Some(cache), Some((key, extent))) => {
                let found = cache.get(&key, body.file, extent.start);
                let count = if found.is_some() { &mut cache.reused } else { &mut cache.checked };
                *count += 1;
                Known { kept_as: Some((key, extent)), found }
            }
            _ => Known { kept_as: None, found: None },
        };
        bodies.push((body, known));
    }
    let left = bodies.iter().filter(|(_, k)| k.found.is_none()).map(|(b, _)| Part::Body(b));
    let wanted =
        |file: FileId| !prelude.contains(&file) && only.is_none_or(|only| only.contains(&file));
    let impls = (table.impls().iter().enumerate()).filter(|(_, of)| wanted(of.file));
    let parts: Vec<Part> = left.chain(impls.map(|(i, _)| Part::Impl(i))).collect();
    let second = steps::ties::Program::of(hir, table, res);
    let mut checked = check_each(&second, map, &writes, &parts).into_iter();
    let mut next = HashMap::new();
    for (body, known) in bodies {
        let (found, read_others) = match known.found {
            Some(found) => (found, false),
            None => checked.next().expect("each that is left was checked"),
        };
        // What another body says may change with no change to the interface.
        if let (Some((key, extent)), false) = (known.kept_as, read_others) {
            cache::BodyCache::kept(&mut next, key, body.file, extent, &found);
        }
        diags.extend(found);
        reload::check(body, table, res, &writes, &mut diags);
        // A trait method's parameters are declarations, not bindings anything could read:
        // its body exists only to hold their defaults (spec §7.6). A function awaiting
        // review has a body that stands in for the one its review writes (D-0173). A
        // `virtual fn` with no body has none to read them in (spec §7.3, T-1246).
        let placeholder = match body.owner {
            dz_hir::BodyOwner::TraitDefaults { .. } => true,
            dz_hir::BodyOwner::Fn(sym) => res.reviews.contains_key(&sym),
            dz_hir::BodyOwner::Method { owner, ref name } => table
                .methods_sig(owner)
                .and_then(|s| s.methods.get(name))
                .is_some_and(|m| !m.has_body && m.dispatch == dz_ast::Dispatch::Virtual),
            _ => false,
        };
        if !placeholder {
            unread::unused(body, &names, &mut unread);
        }
    }
    if let Some(cache) = cache {
        cache.replace(next);
    }
    for (found, _) in checked {
        diags.extend(found);
    }
    unread.report(&mut diags);
    diags.sort_by_position();
    diags
}

/// What is known of a body before it is checked.
struct Known {
    /// Where the cache is to keep what is found, for a body that has a text of its own.
    kept_as: Option<(cache::Key, Span)>,
    /// What an earlier analysis found.
    found: Option<Vec<Diagnostic>>,
}

/// Something to check on its own.
enum Part<'a> {
    Body(&'a hir::Body),
    /// The defaults that a type takes of a trait, by its implementation's number.
    Impl(usize),
}

/// What each of `parts` is told, in their order, and whether the bodies of other functions were read
/// for it.
fn check_each(
    second: &steps::ties::Program<'_>,
    map: &SourceMap,
    writes: &std::sync::Arc<rc_writes::RcWrites>,
    parts: &[Part<'_>],
) -> Vec<(Vec<Diagnostic>, bool)> {
    let (hir, table, res) = (second.hir, second.table, second.res);
    let first_too = std::env::var_os("DZ_FIRST_CHECK").is_some();
    let size = |part: &Part| match part {
        Part::Body(body) => body.exprs.len(),
        Part::Impl(_) => 1,
    };
    dz_span::share::on_each(parts, size, |part| {
        let cx = Program { hir, table, res, map, writes, second, first_too };
        let mut found = Diagnostics::new();
        let ((), read_others) = second.with_others(|| match part {
            Part::Body(body) => check_body(&cx, body, false, &mut found),
            Part::Impl(i) => check_defaults(*i, second, &mut found),
        });
        (found.iter().cloned().collect(), read_others)
    })
}

/// What [`check_files`] leaves out: every check of `std`'s own bodies but the unread
/// bindings, which are the compiler's business and noise in every program. The test suite
/// runs it, so a mistake in `std` fails there rather than in every build.
pub fn check_std(hir: &Hir, table: &TypeTable, res: &Resolution, map: &SourceMap) -> Diagnostics {
    let prelude = prelude_files(res);
    let writes = std::sync::Arc::new(rc_writes::RcWrites::of(hir, table, res));
    let second = steps::ties::Program::of(hir, table, res);
    let first_too = std::env::var_os("DZ_FIRST_CHECK").is_some();
    let cx = Program { hir, table, res, map, writes: &writes, second: &second, first_too };
    let mut diags = Diagnostics::new();
    for (_, body) in hir.bodies() {
        if prelude.contains(&body.file) {
            check_body(&cx, body, false, &mut diags);
        }
    }
    for (i, of) in table.impls().iter().enumerate() {
        if prelude.contains(&of.file) {
            check_defaults(i, &second, &mut diags);
        }
    }
    diags.sort_by_position();
    diags
}

/// The defaults that the `impl` numbered `i` takes, for its type: one whose references are right for some
/// types and not for others is told at the `impl` (spec §7.6, T-1404).
fn check_defaults(i: usize, program: &steps::ties::Program, diags: &mut Diagnostics) {
    let found = steps::ties::check_impl(i, program);
    diags.extend(steps::ties::tell_impl(i, program, &found));
}

/// The files of the prelude, `std`.
fn prelude_files(res: &Resolution) -> std::collections::HashSet<FileId> {
    res.symbols.iter().filter(|s| s.module == res.prelude).map(|s| s.file).collect()
}

/// Every check of one body but the unread bindings, which are gathered over all of them.
/// `hir` is read only for a help line: a body is still checked against signatures alone.
/// Each block of `body` whose end is reached, with the locals a move may have taken, wholly
/// or in part, on some path there: what the editor's drop hints read (T-0022). A local not
/// named is still whole at that end, so its `drop` runs there if it has one (spec §6.5); one
/// named is dropped only if, and as far as, nothing took it. A block no path leaves by its
/// end, ending in a `return` or a jump, is not named.
pub fn moved_at_block_ends(
    body: &hir::Body,
    table: &TypeTable,
    res: &Resolution,
) -> HashMap<hir::BlockId, std::collections::HashSet<LocalId>> {
    let mut unheard = Diagnostics::new();
    let mut cx = Flow {
        body,
        table,
        res,
        file: body.file,
        diags: &mut unheard,
        moved: HashMap::new(),
        cloneable: std::collections::HashSet::new(),
        freed: std::collections::HashSet::new(),
        emptied: std::collections::HashSet::new(),
        lent: std::collections::HashSet::new(),
        owed: std::collections::HashSet::new(),
        freed_by: HashMap::new(),
        not_asked: None,
        quiet: true,
        loops: Vec::new(),
        defers: Vec::new(),
        in_defer: false,
        deferred: std::collections::HashSet::new(),
        ends: Some(HashMap::new()),
    };
    cx.body();
    cx.ends.unwrap_or_default()
}

/// `DZ0553` for each value a constant or a default computes, views and hands back.
fn report_dying_views(body: &hir::Body, views: &[Span], diags: &mut Diagnostics) {
    let mut said: Vec<Span> = Vec::new();
    for span in views {
        if said.contains(span) {
            continue;
        }
        said.push(*span);
        diags.push(
            Diagnostic::error(
                codes::STATIC_INITIALISER,
                "a constant or a default may only view what is built from constants",
            )
            .at(body.file, *span, "computed here, and gone once it is viewed")
            .with_help(
                "write what it views with literals, constants, and structs and arrays of those, \
                 which are there for the whole program; what a call returns, what is behind a \
                 `&mut`, and what has a drop are not (spec §5.3)",
            ),
        );
    }
}

/// `DZ0553` for each static that owns memory a constant or a default hands back a view of.
fn report_default_views(
    body: &hir::Body,
    res: &Resolution,
    views: &[(dz_resolve::SymbolId, Span)],
    diags: &mut Diagnostics,
) {
    for (sym, span) in views {
        let of = &res.symbol(*sym).name;
        diags.push(
            Diagnostic::error(
                codes::STATIC_INITIALISER,
                "a constant or a default may only view what is built from constants",
            )
            .at(body.file, *span, format!("this views the static `{of}`, which owns memory"))
            .with_help(format!(
                "who leaves this out is not told that it is given a view of `{of}`, and may clear it \
                 while the view is read: give the view where the value is made or the call is \
                 written (spec §5.3)"
            )),
        );
    }
}

/// What the checks of every body of a program are given.
struct Program<'a> {
    hir: &'a Hir,
    table: &'a TypeTable,
    res: &'a Resolution,
    map: &'a SourceMap,
    writes: &'a std::sync::Arc<rc_writes::RcWrites>,
    second: &'a steps::ties::Program<'a>,
    /// The first refuses alone too: for `tools/steps_compare.py`, which asks what each says.
    first_too: bool,
}

/// `in_default` where `body` is a closure written in a default, which nothing names as it runs.
fn check_body(cx: &Program, body: &hir::Body, in_default: bool, diags: &mut Diagnostics) {
    let in_default = in_default || ties::runs_as_default(body, cx.table);
    let (mut found, mut views) = (Diagnostics::new(), Diagnostics::new());
    check_own(cx, body, in_default, &mut found, &mut views);
    // A parameter's default is run by a caller, before the function and with none of its
    // locals, so it is checked as a field's default is: a body that hands its value back.
    for value in dz_check::lift::default_values(body, cx.table) {
        check_own(cx, &value, true, &mut found, &mut views);
    }
    decide(cx, body, &mut found, views);
    diags.extend(found);
    let defaults: std::collections::HashSet<usize> = (body.param_defaults.iter().flatten())
        .flat_map(|e| hir::walk::subtree(body, *e))
        .filter_map(|e| match body.expr(e).kind {
            hir::ExprKind::Closure { index, .. } => Some(index),
            _ => None,
        })
        .collect();
    // A closure's body is checked as a function's, its captures its first parameters
    // (spec §7.8).
    for (i, c) in body.closures.iter().enumerate() {
        check_body(cx, c, in_default || defaults.contains(&i), diags);
    }
}

/// The check over simple instructions beside the one that reads the tree (T-1394), of `body` and its
/// parameters' defaults: `views` is what the first says of references, `found` what every other check
/// says.
///
/// The second decides (T-1452): a body it finds nothing wrong in is accepted, whatever the first says of
/// its references, and what both refuse is told in the words of the first. A body with another mistake
/// is not asked about by the second: what follows from that mistake would be told as one more.
fn decide(cx: &Program, body: &hir::Body, found: &mut Diagnostics, mut views: Diagnostics) {
    // What the first does not follow of `@home` is of where memory lives, and what a raw pointer is
    // of is for who made it to say: the second asks neither. Nor does it say what else is not in its
    // list of codes.
    // Nor does it see a function made a value for a type whose `drop` gives back what the function lends
    // (T-1119).
    let not_asked = [ties::SEVERAL_HOMES, ties::RAW_POINTER_KILLED, ties::GUARD_HANDED];
    let is_asked = |d: &Diagnostic| {
        // The second reads the bodies called for what an `Rc` given to them opens, and a change to a body
        // may refuse no caller of it (spec §6.7): two arguments that lead to one place are the first's.
        d.code.is_some_and(|c| c != codes::ALIASED_KILL && steps::ties::SAID.contains(&c))
            && !not_asked.iter().any(|m| d.message.ends_with(m))
    };
    let is_unfollowed = |d: &Diagnostic| d.code == Some(codes::UNFOLLOWED) && is_asked(d);
    // What a closure writes through a `&mut` that it captured, only the second sees, so only the second
    // knows that a `lends` says too much.
    let is_overstated = |d: &Diagnostic| d.code == Some(codes::LENDS_NEVER_HAPPENS);
    let is_error = |d: &Diagnostic| d.severity == dz_diag::Severity::Error;
    views.retain(|d| !is_overstated(d));
    if found.iter().any(is_error) || views.iter().any(|d| is_error(d) && !is_asked(d)) {
        found.extend(views);
        return;
    }
    let mut second = steps::ties::check(body, cx.second);
    // The first has no word for where a closure keeps what it captured.
    let closures: Vec<_> = second.iter().filter_map(|f| f.of_a_closure()).flatten().collect();
    let is_of_one = |code: Option<&str>, at: Span| {
        matches!(
            code,
            Some(codes::USE_AFTER_KILL | codes::RETURN_OUTSIDE_TIE | codes::SEND_NOT_DECLARED)
        ) && closures.iter().any(|c| c.start < at.end && at.start < c.end)
    };
    views.retain(|d| !d.labels.first().is_some_and(|l| is_of_one(d.code, l.span)));
    second.retain(|f| f.of_a_closure().is_some() || !is_of_one(Some(f.code), f.span));
    let is_refused = views.iter().any(|d| is_error(d) && !is_unfollowed(d));
    if second.is_empty() && !cx.first_too {
        views.retain(|d| !is_error(d));
    }
    if is_refused
        || second.iter().any(|f| f.code == codes::UNFOLLOWED) && views.iter().any(is_unfollowed)
    {
        found.extend(views);
        second.retain(|f| f.of_a_closure().is_some());
        found.extend(steps::ties::tell(body, cx.table, cx.res, &second));
        return;
    }
    views.retain(|d| !is_unfollowed(d));
    found.extend(views);
    found.extend(steps::ties::tell(body, cx.table, cx.res, &second));
}

/// [`check_body`] of what `body`'s own block and its `: Base(…)` do.
fn check_own(
    program: &Program,
    body: &hir::Body,
    in_default: bool,
    diags: &mut Diagnostics,
    views: &mut Diagnostics,
) {
    let Program { hir, table, res, map, writes, .. } = *program;
    let mut cx = Flow {
        body,
        table,
        res,
        file: body.file,
        diags,
        moved: HashMap::new(),
        cloneable: std::collections::HashSet::new(),
        freed: std::collections::HashSet::new(),
        emptied: std::collections::HashSet::new(),
        lent: std::collections::HashSet::new(),
        owed: std::collections::HashSet::new(),
        freed_by: HashMap::new(),
        not_asked: None,
        quiet: false,
        loops: Vec::new(),
        defers: Vec::new(),
        in_defer: false,
        deferred: std::collections::HashSet::new(),
        ends: None,
    };
    cx.body();
    // The closures it gives to another thread, those of its closures with its own (§22.7).
    if !matches!(body.owner, hir::BodyOwner::Closure { .. }) {
        given::check(body, table, res, diags);
    }
    // References used after their memory was killed, and clauses that do not say what
    // the body kills (spec §6.7).
    let walked = ties::with_held(body, hir, table, res, map);
    let mut analysis = ties::analyse_body_writing(&walked, table, res, writes.clone());
    analysis.in_default = in_default;
    // It reads what the other checks have said, so as not to say it again.
    let before = diags.len();
    ties::report(hir, &walked, table, res, map, &analysis, diags);
    views.extend(diags.iter().skip(before).cloned().collect::<Vec<_>>());
    diags.truncate(before);
    ties::report_missing_in(&walked, table, res, &analysis, diags);
    report_dying_views(body, &analysis.dying_views, diags);
    report_default_views(body, res, &analysis.default_views, diags);
    // What the body does with its inputs' memory, against `sends` and `in x@home` (D-0097).
    let homes = ties::analyse_homes(body, table, res);
    ties::report_homes(body, table, res, &homes, &analysis.view_sends, diags);
}

// ---------------------------------------------------------------------------
// places
// ---------------------------------------------------------------------------

/// A location a value can be moved out of: a local, or a field path from one.
///
/// The path is field *indices*, not names, because the HIR already resolved them — which
/// is what makes `a.b` and `a.c` distinguishable without consulting any declaration.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct Place {
    local: LocalId,
    path: Vec<usize>,
}

impl Place {
    /// Does moving `self` invalidate `other`, or the other way round?
    ///
    /// Moving `a` takes `a.b` with it, and moving `a.b` makes a later read of `a` a read
    /// of a partially-moved value. Both are prefix relationships, in opposite directions.
    fn overlaps(&self, other: &Place) -> bool {
        self.local == other.local && self.path.iter().zip(&other.path).all(|(a, b)| a == b)
    }

    fn is_prefix_of(&self, other: &Place) -> bool {
        self.local == other.local
            && self.path.len() <= other.path.len()
            && self.path.iter().zip(&other.path).all(|(a, b)| a == b)
    }
}

/// What an expression denotes, for the purpose of moving out of it.
enum Denotes {
    /// A place this function owns and can therefore reset to its defaults.
    Owned(Place),
    /// A place reached through a `&`, a `^`, or a dynamic index. The function does not
    /// own it, so nothing may be moved out of it (spec §6.4).
    Borrowed,
    /// A value with no home: a call result, a literal, an aggregate under construction.
    /// Moving one is a no-op, and copying one costs nothing anyone can observe.
    Temporary,
}

// ---------------------------------------------------------------------------

struct Flow<'a> {
    body: &'a hir::Body,
    table: &'a TypeTable,
    res: &'a Resolution,
    file: FileId,
    diags: &'a mut Diagnostics,
    /// Places moved so far, each with the span of the `move` that did it.
    moved: HashMap<Place, Span>,
    /// The moves nothing wrote whose value can be cloned: a read after one is fixed by
    /// cloning there instead, which is what the read meant before values moved by default
    /// (D-0106).
    cloneable: std::collections::HashSet<Span>,
    /// The moves that are a handle given to a function the recipe's `frees` names (T-0378).
    freed: std::collections::HashSet<Span>,
    /// The "moves" that are a `destroy(at)` of what a `&mut T` refers to (T-1135): the
    /// reference's local is in `moved` from there to the `construct(at, …)`, since the place
    /// is empty, and the value it belongs to is someone else's, so no way out may leave it so.
    emptied: std::collections::HashSet<Span>,
    /// The ones in `freed` whose pointer was in a place lent to this body, a field of `self`, and
    /// among them those that place must be given another value for (T-1145, [`mod@freed`]).
    lent: std::collections::HashSet<Span>,
    owed: std::collections::HashSet<Span>,
    /// By what each element in `freed` was found, its index's locals and a loop's names, which are
    /// others in the next pass.
    freed_by: HashMap<Span, Vec<LocalId>>,
    /// What the next read is of a part of, or only the length of, and so is not asked about.
    not_asked: Option<ExprId>,
    /// Set while replaying a loop body to find what it moves. The replay must not report,
    /// or every diagnostic inside a loop would appear twice.
    quiet: bool,
    /// The loops being walked, innermost last, each with what was moved at every `break`
    /// and `continue` that leaves or restarts it (T-0227).
    loops: Vec<LoopFrame>,
    /// The `defer`s of each block being walked, innermost last, in the order declared. A
    /// deferred statement runs when its scope is left, on every path out (spec §6.5, §10.5),
    /// so it is walked there, with what has been moved by then, and not where it is written.
    defers: Vec<Vec<StmtId>>,
    /// Set while a deferred statement is walked at a way out of its scope.
    in_defer: bool,
    /// What a deferred statement was already refused for, by where: it is walked at every
    /// way out of its scope, and one mistake in it is one error.
    deferred: std::collections::HashSet<(&'static str, Span)>,
    /// For [`moved_at_block_ends`]: what was moved at each block end reached, over every
    /// pass of a loop.
    ends: Option<HashMap<hir::BlockId, std::collections::HashSet<LocalId>>>,
}

/// One loop being walked: its label's id, when a nested loop names it, and the moved set at
/// each jump to it. A jump diverges, so what it moved reaches no join in the body; it reaches
/// the loop instead, at the next pass or after the loop.
struct LoopFrame {
    id: Option<u32>,
    /// How many blocks were open when the loop began: a jump to it leaves the rest.
    scopes: usize,
    /// The places already empty when the loop began, which a jump to it does not leave so.
    emptied: Vec<Place>,
    breaks: Vec<HashMap<Place, Span>>,
    continues: Vec<HashMap<Place, Span>>,
}

impl<'a> Flow<'a> {
    fn error(&mut self, d: Diagnostic) {
        if self.quiet {
            return;
        }
        if self.in_defer {
            let at = d.primary_span().map_or(Span::DUMMY, |(_, span)| span);
            if !self.deferred.insert((d.code.unwrap_or(""), at)) {
                return;
            }
        }
        self.diags.push(d);
    }

    /// Run the `defer`s of every block opened since the first `from`, innermost block first
    /// and each block's last one first, as a way out of those blocks does (spec §6.5). They
    /// stay where they are: another path out runs them again.
    fn run_defers(&mut self, from: usize) {
        // A `return` inside a deferred statement leaves that statement, not the scope again.
        if self.in_defer {
            return;
        }
        let pending: Vec<StmtId> = self.defers[from..]
            .iter()
            .rev()
            .flat_map(|scope| scope.iter().rev().copied())
            .collect();
        self.in_defer = true;
        for stmt in pending {
            self.stmt(stmt);
        }
        self.in_defer = false;
    }

    fn type_name(&self, t: &Ty) -> String {
        dz_check::type_name(self.res, t)
    }

    fn body(&mut self) {
        // `: Base(…)` runs first, and what it takes is gone in the block (spec §7.3).
        if let Some(init) = self.body.base_init {
            self.value(init);
        }
        let diverges = self.block(self.body.root);
        self.held_to_no_return(diverges);
        // Spec §7.2: a function that promises a value has to produce one on every path.
        // A fallible signature is included — `!-> void` still has to say it succeeded,
        // but codegen supplies that, so only a real return type is checked here.
        // A field's default is its value, as a constant's and a static's are; it has a type only when the
        // checker gave it its field's to convert to (T-0436).
        let wants_value = !matches!(self.body.ret, Ty::Void | Ty::Error | Ty::Never)
            && !dz_check::lift::is_value(&self.body.owner)
            && !matches!(self.body.owner, hir::BodyOwner::Static(_));
        // One that is written with no body, a trait's or an `extern` one, has an empty block here;
        // and so has a function whose body is empty, which returns nothing (T-1497).
        let is_awaiting =
            matches!(self.body.owner, hir::BodyOwner::Fn(s) if self.res.reviews.contains_key(&s));
        let has_body =
            placement::owner_sig(self.table, &self.body.owner).is_none_or(|s| s.has_body);
        if wants_value && !diverges && has_body && !is_awaiting {
            let ret = self.type_name(&self.body.ret);
            self.error(
                Diagnostic::error(
                    codes::MISSING_RETURN,
                    format!("this function must return `{ret}` and does not on every path"),
                )
                .at(self.file, self.body.span, "some path reaches the end without a value")
                .with_help(
                    "add a `return` at the end, or give the last `if` an `else` so every \
                     branch produces one",
                ),
            );
        }
    }

    /// `#[no_return]` is a promise of the body (spec §12.8): nothing in it returns, and its end is
    /// never reached. A caller has no value to go on with if it is.
    fn held_to_no_return(&mut self, diverges: bool) {
        let sig = placement::owner_sig(self.table, &self.body.owner);
        if !sig.is_some_and(|s| s.no_return && s.has_body) {
            return;
        }
        let returns = self.body.exprs.iter().filter(|e| matches!(e.kind, hir::ExprKind::Return(_)));
        let mut comes_back: Vec<(dz_span::Span, &str)> =
            returns.map(|e| (e.span, "this returns")).collect();
        if !diverges {
            comes_back.push((self.body.span, "some path reaches the end"));
        }
        for (at, label) in comes_back {
            self.error(
                Diagnostic::error(
                    codes::NO_RETURN_RETURNS,
                    "a `#[no_return]` function comes back to its caller",
                )
                .at(self.file, at, label)
                .with_help(
                    "every path ends in what never comes back: `panic!`, `Process::exit`, a `loop` \
                     with no `break`, or a call to another `#[no_return]` function (spec §12.8)",
                ),
            );
        }
    }

    // --- views of temporaries ----------------------------------------------

    /// Spec §6.5: a value that is kept — bound, assigned or returned — must not be a view
    /// into a temporary, which is dropped when the statement ends. Passing one to a call is
    /// fine, since the temporary outlives the call; keeping it is a read of freed memory
    /// once the statement is over, and nothing at run time says so.
    fn kept_view(&mut self, value: ExprId) {
        if !self.borrows(&self.body.ty(value).clone(), 0) {
            return;
        }
        let Some(owner) = self.viewed_temporary(value) else { return };
        let node = self.body.expr(owner);
        let ty = self.type_name(&node.ty);
        let span = node.span;
        self.error(
            Diagnostic::error(
                codes::VIEW_OF_TEMPORARY,
                format!(
                    "this keeps a view into a `{ty}` that is dropped at the end of the statement"
                ),
            )
            .at(self.file, span, "a temporary, gone once the statement ends")
            .with_help(format!(
                "bind the `{ty}` first so it lives on — `let owned = …`, then take the view \
                 from `owned` (spec §6.5)"
            )),
        );
    }

    /// Does a value of `ty` look into memory something else owns — a `str`, a slice, a
    /// reference or pointer, or a struct, tuple or optional holding one? A value that needs
    /// a drop owns what it holds, so it is no view: a `String` keeps a `^mut Allocator`,
    /// and `Path("a") / "b"` is a new `Path`, not a look into the old one.
    fn borrows(&self, ty: &Ty, depth: u32) -> bool {
        if depth > 8 || self.table.needs_drop(ty) {
            return false;
        }
        match ty {
            Ty::Str | Ty::CStr | Ty::Slice { .. } | Ty::Ref { .. } | Ty::Ptr { .. } => true,
            Ty::Optional(inner) | Ty::Array { elem: inner, .. } => self.borrows(inner, depth + 1),
            Ty::Tuple(parts) => parts.iter().any(|p| self.borrows(p, depth + 1)),
            Ty::Named { sym, args } => match self.table.struct_sig(*sym) {
                Some(sig) => self
                    .table
                    .field_types(*sym, args, &sig.fields)
                    .iter()
                    .any(|f| self.borrows(f, depth + 1)),
                None => false,
            },
            _ => false,
        }
    }

    /// The temporary a view computed by `e` looks into, following the chain a view is
    /// taken along — a method's receiver, a field, an element, a slice — to a value made
    /// in this statement that owns something. Not through a call's arguments: a function
    /// may return a view of anything, while a method on a temporary that hands back a view
    /// is handing back one of itself. What `&make()` and `&make().x` hold is not followed
    /// either, since it lives to the end of its block (§14.2).
    fn viewed_temporary(&self, e: ExprId) -> Option<ExprId> {
        // `&make()`, a part of that and a slice of its array are held to the end of the block
        // (`dz_check::storage::temporary_root`). What a method called on a temporary lends is
        // not: `&names()[0]`, an element of the list `names()` made.
        let held = match self.body.expr(e).kind {
            hir::ExprKind::Ref { place, .. } => Some(place),
            hir::ExprKind::SliceRange { base, .. }
                if matches!(self.body.ty(base), Ty::Array { .. }) =>
            {
                Some(base)
            }
            _ => None,
        };
        if let Some(mut at) = held {
            while let hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Index { base, .. } = self.body.expr(at).kind
            {
                at = base;
            }
            let lent = matches!(self.body.expr(at).kind, hir::ExprKind::Deref(_))
                || matches!(self.body.ty(at), Ty::Ref { .. });
            return if lent { self.viewed_temporary(at) } else { None };
        }
        // A view read out of a part of the temporary, a `&str` of the `List<&str>` a call made,
        // looks at what the list viewed, never at the list: a value holds no view of itself. If
        // that dies too, the ties check says so (T-0915). An element read by index is a `&` to
        // it in the tree, and the view it holds is what is kept.
        let node = self.body.expr(e);
        let read_out = match &node.kind {
            hir::ExprKind::Field { .. }
            | hir::ExprKind::TupleIndex { .. }
            | hir::ExprKind::Index { .. }
            | hir::ExprKind::Deref(_) => self.table.stored_as_view(&node.ty),
            hir::ExprKind::Call { callee: hir::Callee::Method { owner, name, .. }, .. }
                if (name == "index" && self.table.prelude_trait_named("Index") == Some(*owner))
                    || (name == "index_mut"
                        && self.table.prelude_trait_named("IndexMut") == Some(*owner)) =>
            {
                matches!(&node.ty, Ty::Ref { inner, .. } if self.table.stored_as_view(inner))
            }
            _ => false,
        };
        if read_out {
            return None;
        }
        let next = match &self.body.expr(e).kind {
            hir::ExprKind::Call {
                callee: hir::Callee::Method { recv, .. } | hir::Callee::BaseMethod { recv, .. },
                ..
            } => *recv,
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Index { base, .. }
            | hir::ExprKind::SliceRange { base, .. }
            | hir::ExprKind::DataPtr(base)
            | hir::ExprKind::Deref(base)
            | hir::ExprKind::Cast { operand: base, .. } => *base,
            _ => return None,
        };
        let node = self.body.expr(next);
        let made = matches!(
            node.kind,
            hir::ExprKind::Call { .. }
                | hir::ExprKind::Formatted { .. }
                | hir::ExprKind::StructLit { .. }
                | hir::ExprKind::ArrayLit(_)
                | hir::ExprKind::Tuple(_)
                // An owner these hand on is moved out of wherever it was (T-0770).
                | hir::ExprKind::Block(_)
                | hir::ExprKind::If { .. }
                | hir::ExprKind::IfLet { .. }
                | hir::ExprKind::Switch { .. }
                | hir::ExprKind::Or { .. }
        );
        // Inside a generic body a `T` may or may not own anything; only a type known to
        // need a drop is known to free what the view looks at.
        if made && !node.ty.has_params() && self.table.needs_drop(&node.ty) {
            return Some(next);
        }
        self.viewed_temporary(next)
    }

    // --- statements --------------------------------------------------------

    /// Walk a block, returning whether every path through it diverges.
    fn block(&mut self, id: BlockId) -> bool {
        let stmts = self.body.block(id).stmts.clone();
        let mut diverges = false;
        let empty = self.empty_places();
        self.defers.push(Vec::new());
        for s in stmts {
            if self.stmt(s) {
                diverges = true;
            }
        }
        // Falling off the end is a way out too. A block that never gets there was left by
        // a `return` or a jump, which ran them, or by a panic, which runs none.
        if !diverges {
            self.run_defers(self.defers.len() - 1);
            let at = self.body.block(id).span;
            let end = Span { start: at.end.max(at.start + 1) - 1, end: at.end };
            self.leaves_empty(&empty, end);
            if id == self.body.root {
                self.leaves_freed(end);
            }
            if let Some(ends) = &mut self.ends {
                ends.entry(id).or_default().extend(self.moved.keys().map(|p| p.local));
            }
        }
        self.defers.pop();
        diverges
    }

    fn stmt(&mut self, id: StmtId) -> bool {
        let stmt = self.body.stmt(id);
        match &stmt.kind {
            hir::StmtKind::Let { local, init } => {
                if let Some(init) = init {
                    let diverges = self.value(*init);
                    self.kept_view(*init);
                    // A `let` rebinds, so a local that was moved and is now the target of
                    // a fresh binding is live again.
                    if let Some(l) = local {
                        self.revive(&Place { local: *l, path: Vec::new() });
                    }
                    return diverges;
                }
                if let Some(l) = local {
                    self.revive(&Place { local: *l, path: Vec::new() });
                }
                false
            }
            hir::StmtKind::LetTuple { locals, init } => {
                let diverges = self.value(*init);
                self.kept_view(*init);
                for l in locals.iter().flatten() {
                    self.revive(&Place { local: *l, path: Vec::new() });
                }
                diverges
            }
            hir::StmtKind::Assign { target, op, value, .. } => {
                let diverges = self.value(*value);
                // Plain assignment overwrites, so it re-initialises a moved-from place.
                // A compound assignment *reads* the target first, so it does not.
                if *op == dz_hir::AssignOp::Assign {
                    self.kept_view(*value);
                    if let Denotes::Owned(p) = self.denotes(*target) {
                        self.check_owner_there(&p, self.body.expr(*target).span);
                        // Assigning drops what is there, which a `destroy` did already.
                        if self.emptied_reference(*target).is_some() {
                            self.check_live(&p, self.body.expr(*target).span);
                        }
                        self.revive(&p);
                        return diverges;
                    }
                    if !self.fills_lent(*target) {
                        self.place_only(*target);
                    }
                    return diverges;
                }
                self.read(*target) || diverges
            }
            hir::StmtKind::Expr(e) => self.value(*e),
            // A `loop` no `break` leaves ends only by `return`, so nothing after it runs and
            // a function may end with it (spec §10.2, D-0102). A `while` may always end.
            hir::StmtKind::While { cond, body, forever, label } => {
                self.read(*cond);
                self.loop_body(*body, &[], label.as_ref().map(|l| l.id));
                *forever
            }
            hir::StmtKind::For { bindings, subject, body, shape, label, .. } => {
                // A user iterator is copied or moved into the loop's own iterator, which
                // `advance` then mutates (spec §10.4) — so its subject is a value, which an
                // iterator that is not plain moves into. An array or slice is walked in place,
                // unless the loop consumes an array it owns (D-0106).
                if *shape == hir::ForShape::Consuming
                    || matches!(
                        self.body.ty(*subject).peeled(),
                        Ty::Named { .. } | Ty::Param(_) | Ty::Assoc(_)
                    )
                {
                    self.value(*subject);
                } else {
                    self.read(*subject);
                }
                let fresh: Vec<LocalId> = bindings.iter().flatten().copied().collect();
                self.loop_body(*body, &fresh, label.as_ref().map(|l| l.id));
                false
            }
            // A deferred statement runs at scope exit, among the drops in reverse order of
            // declaration (spec §6.5), so it is walked at each way out of its block
            // ([`Self::run_defers`]): a value moved between here and there is gone when it
            // runs, and `defer println!("{}", name)` before `take(name)` reads nothing.
            // One walked at a way out stays walked as a statement there.
            hir::StmtKind::Defer(inner) => {
                if self.in_defer {
                    return self.stmt(*inner);
                }
                let inner = *inner;
                self.defers.last_mut().expect("a statement is in a block").push(inner);
                false
            }
            // Followed one call after another: whatever two calls would make of the same
            // place at once, a move in one beside a read in the other included, the ties
            // analysis refuses (spec §22.3), so the order cannot show.
            // Each call's result is written to its hidden local every time the block runs,
            // as a `let` binds anew, so the `let` after the block that moves it out leaves
            // nothing moved for the next pass of a loop to find (T-0545).
            hir::StmtKind::Parallel { calls, results, .. } => {
                let (calls, results) = (calls.clone(), results.clone());
                let mut diverges = false;
                for c in calls {
                    diverges |= self.value(c);
                }
                for r in results.into_iter().flatten() {
                    self.revive(&Place { local: r, path: Vec::new() });
                }
                diverges
            }
            hir::StmtKind::Item(_) | hir::StmtKind::Error => false,
        }
    }

    /// A loop body runs an unknown number of times, so anything it moves is already moved
    /// when the body starts again. Replaying it from `entry ∪ what-it-moves` is what turns
    /// "moved on the previous iteration" into a diagnostic at the use rather than silence.
    ///
    /// `fresh` are a `for`'s bindings, which every pass binds anew: moving the element out
    /// of `x` in `for x in it { take(move(x)) }` leaves nothing for the next pass to find
    /// missing, because the next pass has another `x`.
    fn loop_body(&mut self, body: BlockId, fresh: &[LocalId], id: Option<u32>) {
        let revive_fresh = |this: &mut Self| {
            for l in fresh {
                this.revive(&Place { local: *l, path: Vec::new() });
            }
        };
        let join = |into: &mut HashMap<Place, Span>, from: HashMap<Place, Span>| {
            for (place, span) in from {
                into.entry(place).or_insert(span);
            }
        };
        let scopes = self.defers.len();
        let emptied = self.empty_places();
        let frame = || LoopFrame {
            id,
            scopes,
            emptied: emptied.clone(),
            breaks: Vec::new(),
            continues: Vec::new(),
        };
        revive_fresh(self);
        let entry = self.moved.clone();
        let before = self.elements_freed();
        let was_quiet = std::mem::replace(&mut self.quiet, true);
        self.loops.push(frame());
        let diverges = self.block(body);
        let first = self.loops.pop().expect("pushed above");
        self.quiet = was_quiet;
        // A pass starts again from the body's end, when that is reachable, and from each
        // `continue`: not from a `return`, which leaves the function, nor a `break` (T-0227).
        let ended = std::mem::replace(&mut self.moved, entry.clone());
        if !diverges {
            join(&mut self.moved, ended);
        }
        for state in first.continues {
            join(&mut self.moved, state);
        }
        // The next pass starts as this one did, so it would end as it did, and nothing is told of
        // it here. Walked all the same, each loop doubled the time of the one around it (T-1456).
        if was_quiet && self.freed_by.is_empty() && self.moved == entry {
            for state in first.breaks {
                join(&mut self.moved, state);
            }
            return;
        }
        let again = self.moved.clone();
        revive_fresh(self);
        self.other_elements(&before, fresh, body);
        self.loops.push(frame());
        let diverges = self.block(body);
        let second = self.loops.pop().expect("pushed above");
        // After the loop: where a pass begins, at which a `while` or `for` may stop, and
        // each `break`, whose moves reach what follows the loop.
        let ended = std::mem::replace(&mut self.moved, again);
        if !diverges {
            join(&mut self.moved, ended);
        }
        for state in second.continues.into_iter().chain(second.breaks) {
            join(&mut self.moved, state);
        }
    }

    // --- expressions -------------------------------------------------------

    /// The operand of `or`, or of a plain `if let` binding: a move-only optional held in a
    /// place the function owns is taken, leaving the place moved-from, as `move` would
    /// (spec §9.4). Anything else is an ordinary value.
    fn consumed(&mut self, e: ExprId) -> bool {
        let ty = self.body.ty(e).clone();
        if matches!(ty, Ty::Optional(_)) && !self.table.plain(&ty) && !self.body.is_clone(e) {
            if let Denotes::Owned(p) = self.denotes(e) {
                let span = self.body.expr(e).span;
                self.check_live(&p, span);
                self.walk_place_bases(e);
                self.moved.insert(p, span);
                return false;
            }
        }
        self.value(e)
    }

    /// An expression whose *value* is wanted. A value that is not plain data moves here
    /// (D-0106): the checker wrote a `Move` around every such read of a place the function
    /// owns, so what is left is a read written `a.clone()`, a temporary, or a place the
    /// function cannot move out of.
    fn value(&mut self, e: ExprId) -> bool {
        let ty = self.body.ty(e).clone();
        let moves = !self.table.plain(&ty)
            && !self.body.is_clone(e)
            && !matches!(self.body.expr(e).kind, hir::ExprKind::Move(_));
        if moves {
            match self.denotes(e) {
                // Already moved: `read` below reports that, and it is the more useful of
                // the two answers — saying "this would copy it" about a value that is not
                // there any more only buries the real mistake.
                Denotes::Owned(p) if self.moved.keys().any(|q| q.overlaps(&p)) => {}
                // The checker moves every such read (`dz_check::moves`), so one left here is
                // a context the two disagree about: reported, rather than copied silently.
                Denotes::Owned(_) => {
                    let name = self.type_name(&ty);
                    let why = self
                        .table
                        .move_only_because(&ty, &|t| self.type_name(t))
                        .unwrap_or_else(|| "it is not plain data".to_owned());
                    let span = self.body.expr(e).span;
                    let d = Diagnostic::error(
                        codes::IMPLICIT_COPY,
                        format!("`{name}` would be copied here, and is not plain data"),
                    )
                    .at(self.file, span, "this would copy it");
                    let d = self.clone_fix(d, e, &ty, why);
                    self.error(d);
                }
                Denotes::Borrowed => {
                    let name = self.type_name(&ty);
                    let span = self.body.expr(e).span;
                    let (from, label) = if self.in_static(e) {
                        ("a `static`", "this belongs to the program, not to this function")
                    } else if self.body.field_read(e) {
                        ("its struct in a `#for`", "the struct is still read for its next field")
                    } else {
                        ("a reference", "this is borrowed, not owned")
                    };
                    let d = Diagnostic::error(
                        codes::MOVE_OUT_OF_BORROW,
                        format!("`{name}` cannot be moved out of {from}"),
                    )
                    .at(self.file, span, label);
                    // Behind a `&mut`, `take` and `replace` move it out and leave the place
                    // valid (D-0141): named beside the copy, which is not always what is meant.
                    let writable = self.writable_place(e);
                    let why = if writable {
                        "a value is moved only out of something the function owns, since the \
                         source is reset to its defaults (spec §6.4); to move it out of a place \
                         behind `&mut` all the same, write `take(&mut …)`, which leaves its \
                         defaults, or `replace(&mut …, value)`"
                    } else {
                        "a value is moved only out of something the function owns, since the \
                         source is reset to its defaults (spec §6.4)"
                    }
                    .to_owned();
                    let d = self.clone_fix(d, e, &ty, why);
                    self.error(d);
                }
                Denotes::Temporary => {}
            }
        }
        self.read(e)
    }

    /// `help:` saying why, and for a type that can be cloned, the fix that clones it: a
    /// value read where it may not be moved is a copy, and `.clone()` is how a copy is
    /// written (D-0106). Certain, since it is what the read meant before values moved by
    /// default, and `dz fix` migrates a program by it.
    fn clone_fix(&self, d: Diagnostic, e: ExprId, ty: &Ty, why: String) -> Diagnostic {
        if !self.table.copyable(ty) {
            return d.with_help(why);
        }
        d.with_help(format!("{why}; write `.clone()` for a copy"))
            .with_fix("write `.clone()`", self.cloned(e))
    }

    /// The edits that make `e` a clone of what it reads. `total(&xs)` reads through a `&` that it
    /// writes itself, so that goes, and its parentheses: `total(xs.clone())`, for `&xs.clone()`
    /// is a `&` again (T-1495). What a `.` would take only the end of is put in parentheses.
    fn cloned(&self, e: ExprId) -> Vec<dz_diag::Edit> {
        use hir::ExprKind as K;
        let at = |start, end, text: &str| dz_diag::Edit {
            file: self.file,
            span: Span { start, end },
            text: text.to_owned(),
        };
        let whole = self.body.expr(e).span;
        // A read through a reference has the span of what gives the reference.
        let through = |e: ExprId| match self.body.expr(e).kind {
            K::Deref(inner) if self.body.expr(inner).span == self.body.expr(e).span => Some(inner),
            _ => None,
        };
        let mut of = e;
        while let Some(inner) = through(of) {
            of = inner;
        }
        let mut lent = false;
        while let K::Ref { place, .. } = self.body.expr(of).kind {
            (of, lent) = (place, true);
        }
        let own = self.body.expr(of).span;
        let loose = matches!(
            self.body.expr(of).kind,
            K::Unary { .. }
                | K::Binary { .. }
                | K::Cast { .. }
                | K::Or { .. }
                | K::If { .. }
                | K::Switch { .. }
        );
        let (open, close) = if loose { ("(", ").clone()") } else { ("", ".clone()") };
        match lent && whole.start < own.start && own.end <= whole.end {
            true => vec![at(whole.start, own.start, open), at(own.end, whole.end, close)],
            false if loose => {
                vec![at(whole.start, whole.start, open), at(whole.end, whole.end, close)]
            }
            false => vec![at(whole.end, whole.end, close)],
        }
    }

    /// An expression evaluated for its effects and its sub-reads, but not copied: the base
    /// of a `.`, the operand of `&`, a method receiver.
    fn place_only(&mut self, e: ExprId) -> bool {
        self.read(e)
    }

    /// Walk what a place expression is *built from*, without checking the place itself.
    ///
    /// `a.b[i].c` reads `i`, and the caller has already asked about `a.b[i].c` as a whole,
    /// so this exists to visit the parts without asking twice.
    fn walk_place_bases(&mut self, e: ExprId) -> bool {
        match self.body.expr(e).kind {
            hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
                self.walk_place_bases(base)
            }
            hir::ExprKind::Index { base, index } => {
                self.element_read(e, true);
                self.place_only(base);
                self.value(index);
                false
            }
            hir::ExprKind::Deref(inner) => {
                if self.element_read(inner, true) {
                    return self.walk_call(inner);
                }
                self.place_only(inner)
            }
            hir::ExprKind::Local(_) => false,
            // The value a part is read of, `make(s).name`: what makes it runs here (T-0785).
            _ if self.element_read(e, true) => self.walk_call(e),
            _ => self.place_only(e),
        }
    }

    /// Walk an expression, checking every place it reads and recording every move it
    /// performs. Returns whether it always diverges.
    fn read(&mut self, e: ExprId) -> bool {
        let node = self.body.expr(e);
        let span = node.span;
        match node.kind.clone() {
            hir::ExprKind::Local(_)
            | hir::ExprKind::Field { .. }
            | hir::ExprKind::TupleIndex { .. } => {
                if let Denotes::Owned(p) = self.denotes(e) {
                    self.check_live(&p, span);
                } else if let Some(at) = self.emptied_reference(e) {
                    self.check_live(&at, span);
                } else {
                    self.check_lent(e);
                }
                self.walk_place_bases(e)
            }
            hir::ExprKind::Index { base, index } => {
                self.element_read(e, false);
                self.place_only(base);
                self.value(index);
                false
            }
            hir::ExprKind::Deref(inner) => self.place_only(inner),
            hir::ExprKind::Ref { place, .. } => self.place_only(place),

            hir::ExprKind::Move(inner) => {
                let ty = self.body.ty(inner).clone();
                match self.denotes(inner) {
                    Denotes::Owned(p) => {
                        // Checked against the `move(…)` node's span, not the operand's,
                        // and the operand is then walked for its *bases* only — checking
                        // it again would report the same mistake at two columns of the
                        // same expression (invariant 6 in CLAUDE.md).
                        self.check_live(&p, span);
                        self.walk_place_bases(inner);
                        let root = self.body.local(p.local).ty.clone();
                        self.refuse_move_out_of_drop(root, &p.path, span);
                        // A move ends its source whatever the type: a copyable value is
                        // moved-from afterwards like any other (spec §6.4, §18.33).
                        self.moved.insert(p, span);
                        // One the checker wrote has its operand's span (`dz_check::moves`).
                        if self.body.expr(inner).span == span && self.table.copyable(&ty) {
                            self.cloneable.insert(span);
                        }
                    }
                    Denotes::Borrowed => {
                        let name = self.type_name(&ty);
                        let (from, label) = if self.in_static(inner) {
                            ("a `static`", "this belongs to the program, not to this function")
                        } else {
                            ("a reference", "this is borrowed, not owned")
                        };
                        self.error(
                            Diagnostic::error(
                                codes::MOVE_OUT_OF_BORROW,
                                format!("cannot move `{name}` out of {from}"),
                            )
                            .at(self.file, span, label)
                            .with_help(
                                "the source of a move is reset to its defaults, and a borrow \
                                 does not give the right to do that (spec §6.4); to copy the \
                                 value instead, write `.clone()`",
                            ),
                        );
                        self.place_only(inner);
                    }
                    Denotes::Temporary => {
                        if let Some((root, path)) = self.body.part_of_temporary(inner) {
                            let root = self.body.ty(root).clone();
                            self.refuse_move_out_of_drop(root, &path, span);
                        }
                        self.value(inner);
                    }
                }
                false
            }

            hir::ExprKind::Unary { operand, .. } => self.value(operand),
            hir::ExprKind::Binary { op, lhs, rhs } => {
                if let Some(asked) = self.body.asked_if_none(op, lhs, rhs) {
                    return self.place_only(asked);
                }
                let a = self.value(lhs);
                let b = self.value(rhs);
                a && b
            }
            hir::ExprKind::Cast { operand, .. } => self.value(operand),
            hir::ExprKind::Range { start, end, .. } => {
                for x in [start, end].into_iter().flatten() {
                    self.value(x);
                }
                false
            }

            // In the order they are written, as they run (spec §7.2, D-0049): the HIR holds
            // them in the order the type declares them, so `Pair{ b: s, a: s.clone() }`
            // walked in that order would see the clone before the move (T-0723).
            hir::ExprKind::StructLit { fields: parts, .. }
            | hir::ExprKind::UnionVariant { payload: parts, .. } => {
                let parts: Vec<ExprId> = parts.into_iter().flatten().collect();
                for k in self.body.in_turn(e, parts.len()) {
                    self.value(parts[k]);
                }
                false
            }
            hir::ExprKind::Tuple(parts)
            | hir::ExprKind::ArrayLit(parts)
            | hir::ExprKind::Closure { env: parts, .. } => {
                for p in parts {
                    self.value(p);
                }
                false
            }
            // A pack's tuple passed on as its elements, each taken (spec §8.7).
            hir::ExprKind::Spread { base: inner, .. } => self.value(inner),
            // A pattern over a pack: its tuple taken when the pattern takes the element,
            // which the moves pass wrote as a move of the tuple, and read otherwise.
            hir::ExprKind::Expand { over, elem, pattern, .. } => {
                for o in &over {
                    if matches!(self.body.expr(*o).kind, hir::ExprKind::Move(_)) {
                        self.value(*o);
                    } else {
                        self.place_only(*o);
                    }
                }
                // Once per type, as a loop's body runs once per pass: what one copy moves,
                // the next finds moved. The element is another one each time.
                let was_quiet = std::mem::replace(&mut self.quiet, true);
                self.value(pattern);
                self.quiet = was_quiet;
                for e in &elem {
                    self.revive(&Place { local: *e, path: Vec::new() });
                }
                self.value(pattern)
            }
            hir::ExprKind::Expanded(copies) => {
                for c in copies {
                    self.value(c);
                }
                false
            }

            hir::ExprKind::Call { ref callee, .. } => {
                self.element_read(e, false);
                self.elements_not_read(callee);
                self.walk_call(e)
            }
            // Asking a container its length reads nothing out of it, so the container is a
            // place here — `.len` on an array of move-only elements is not a copy.
            hir::ExprKind::Len(base) => {
                self.len_read(base);
                self.place_only(base)
            }
            hir::ExprKind::DataPtr(base) => self.place_only(base),
            // `construct(dst, …)` and `destroy(dst)` act on `dst` in place (spec §14.3): it is
            // storage being initialised or torn down, not a value being read, so it is
            // neither copied nor moved out of — the same as a method receiver. Treating it as
            // a value made `destroy(m_data[i])` a "move out of a borrow".
            hir::ExprKind::Builtin { name, args }
                if matches!(name.as_str(), "construct" | "destroy" | "move_out") =>
            {
                let mut rest = args.into_iter();
                let dst = rest.next();
                // `destroy(at)` of what a `&mut` refers to empties the place, and `construct(at,
                // …)` fills it again, once what it stores is made (spec §14.3, T-1135).
                if let Some(at) = dst.and_then(|d| crate::referred_to(self.body, d)) {
                    let place = Place { local: at, path: Vec::new() };
                    match name.as_str() {
                        "destroy" => {
                            self.check_live(&place, span);
                            self.emptied.insert(span);
                            self.moved.insert(place, span);
                            return false;
                        }
                        "construct" => {
                            let mut diverges = false;
                            for a in rest {
                                diverges |= self.value(a);
                            }
                            self.revive(&place);
                            return diverges;
                        }
                        _ => {}
                    }
                }
                if let Some(dst) = dst {
                    self.place_only(dst);
                }
                for a in rest {
                    self.value(a);
                }
                false
            }
            hir::ExprKind::Builtin { args, .. } | hir::ExprKind::Intrinsic { args, .. } => {
                for a in args {
                    self.value(a);
                }
                // `panic!("…")` with nothing to format is a builtin, and never comes back.
                matches!(self.body.ty(e), Ty::Never)
            }

            hir::ExprKind::Block(b) => self.block(b),
            hir::ExprKind::If { cond, then, else_branch } => {
                self.value(cond);
                // An `if` with no `else` still has the path where nothing happens, and
                // that path reaches whatever follows — so it is a branch, not an absence.
                let other = else_branch.map(Branch::Block).unwrap_or(Branch::Nothing);
                self.branches(&[Branch::Block(then)], Some(other))
            }
            // The operand is read as `or` reads it; then the two blocks are the branches.
            // The guard is initialised like a `let`; the pointer is then read from it.
            hir::ExprKind::Guarded { guard, init, value } => {
                let diverges = self.value(init);
                self.revive(&Place { local: guard, path: Vec::new() });
                self.value(value) || diverges
            }
            // A formatting macro's arguments are a call's (spec §12.9): each is read and
            // bound, then the body writes them.
            hir::ExprKind::Formatted { args, params, body } => {
                let mut diverges = false;
                for a in args {
                    diverges |= self.value(a);
                }
                for p in params {
                    self.revive(&Place { local: p, path: Vec::new() });
                }
                self.block(body) || diverges
            }
            // A reference binding (`&v`, `&mut v`) refers into the operand, so it is only
            // read in place; a plain one takes the value out, as `or` does (18.61).
            hir::ExprKind::IfLet { binding, operand, then, else_branch } => {
                if matches!(self.body.local(binding).ty, Ty::Ref { .. }) {
                    self.place_only(operand);
                } else {
                    self.consumed(operand);
                }
                // Bound anew each time it runs, as a `let` is: what a loop's first pass moved
                // out is there again in the next (T-0953).
                self.revive(&Place { local: binding, path: Vec::new() });
                let other = else_branch.map(Branch::Block).unwrap_or(Branch::Nothing);
                self.branches(&[Branch::Block(then)], Some(other))
            }
            hir::ExprKind::Switch { subject, arms, default } => {
                self.place_only(subject);
                for l in arms.iter().filter_map(|a| a.binding) {
                    self.revive(&Place { local: l, path: Vec::new() });
                }
                // Where no arm has to match, the path past them all is one more branch
                // (T-0786); elsewhere "every arm diverges" means the whole switch does.
                let skips = self.body.switch_may_skip(subject, &arms, default);
                let branches: Vec<Branch> = arms.iter().map(|a| Branch::Block(a.body)).collect();
                let other = default.map(Branch::Block).or(skips.then_some(Branch::Nothing));
                self.branches(&branches, other)
            }
            hir::ExprKind::Or { operand, clause } => {
                self.consumed(operand);
                // `{ e -> … }` binds a new error each time the clause runs, so a loop's
                // second pass finds one there even if the first moved it (T-0617).
                if let hir::OrClause::Block { binding: Some(b), .. } = &clause {
                    self.revive(&Place { local: *b, path: Vec::new() });
                }
                let fail = match &clause {
                    hir::OrClause::Value(v) => Branch::Expr(*v),
                    hir::OrClause::Block { body, .. } => Branch::Block(*body),
                    // Neither produces a value, and neither diverges.
                    hir::OrClause::Ignore | hir::OrClause::Unreachable => Branch::Nothing,
                };
                // The success path does nothing observable; only the clause can move or
                // diverge, so the join is "clause ran" against "it did not".
                self.branches(&[Branch::Nothing], Some(fail))
            }

            hir::ExprKind::Return(v) => {
                if let Some(v) = v {
                    // `return x` of a whole local is a move C++ already makes, and the
                    // checker leaves it unwritten so the value can be built in place
                    // (`dz_check::moves`): nothing after it can see the local again. Not
                    // `self`, a receiver the method borrows: `return self` of a value that
                    // is not plain would copy it (T-0241).
                    if matches!(self.body.expr(v).kind, hir::ExprKind::Local(_))
                        && matches!(self.denotes(v), Denotes::Owned(_))
                    {
                        self.read(v);
                    } else {
                        self.value(v);
                    }
                    self.kept_view(v);
                }
                // The value is made first; then every scope of the function is left.
                self.run_defers(0);
                self.leaves_empty(&[], span);
                self.leaves_freed(span);
                true
            }
            // A jump diverges: what it moved goes to the loop it names, the innermost or the
            // one its label's id picks, at the next pass or after the loop (T-0227).
            hir::ExprKind::Break(target) | hir::ExprKind::Continue(target) => {
                let at = match target {
                    None => self.loops.len().checked_sub(1),
                    Some(id) => self.loops.iter().rposition(|f| f.id == Some(id)),
                };
                if let Some(i) = at {
                    // The blocks opened inside the loop are left, and what their `defer`s
                    // move goes with the jump.
                    self.run_defers(self.loops[i].scopes);
                    let empty = self.loops[i].emptied.clone();
                    self.leaves_empty(&empty, span);
                    let state = self.moved.clone();
                    let frame = &mut self.loops[i];
                    if matches!(self.body.expr(e).kind, hir::ExprKind::Break(_)) {
                        frame.breaks.push(state);
                    } else {
                        frame.continues.push(state);
                    }
                }
                true
            }
            // A slice views its base in place; the ends are values (spec §5.3).
            hir::ExprKind::SliceRange { base, start, end } => {
                self.place_only(base);
                for x in [start, end].into_iter().flatten() {
                    self.value(x);
                }
                false
            }
            // `panic!(...)` never comes back, which is what its `Never` type says.
            _ => matches!(self.body.ty(e), Ty::Never),
        }
    }

    /// What the call `e` is given, in the order it runs.
    fn walk_call(&mut self, e: ExprId) -> bool {
        let hir::ExprKind::Call { callee, args } = self.body.expr(e).kind.clone() else {
            return self.place_only(e);
        };
        // A base-qualified call borrows its receiver exactly as `recv.m()` does
        // (spec §7.3, 18.32).
        if let hir::Callee::Method { recv, .. } | hir::Callee::BaseMethod { recv, .. } = &callee {
            self.place_only(*recv);
        } else if let hir::Callee::Value(v) = &callee {
            self.value(*v);
        }
        // A pointer the recipe's `frees` says the call frees is gone after it, as a
        // moved value is: using the handle again is a use after move (T-0378).
        let freed = match &callee {
            hir::Callee::Fn { sym, .. } => match self.table.get(*sym) {
                Some(dz_check::ItemSig::Fn(sig)) => sig.params.iter().position(|p| p.frees),
                _ => None,
            },
            _ => None,
        };
        // In the order they run, which a call passing some by name may not pass them
        // in (spec §7.2).
        for i in self.body.in_turn(e, args.len()) {
            let a = args[i];
            self.value(a);
            if freed == Some(i) {
                self.frees(a, &callee);
            }
        }
        // `Process::exit` never comes back.
        matches!(self.body.ty(e), Ty::Never)
    }

    /// Analyse alternative paths from one state and merge the results.
    ///
    /// The merge is a union: a place moved on any path is moved after the join, because
    /// §6.4 makes "moved on some paths reaching here" an error at the use.
    fn branches(&mut self, arms: &[Branch], default: Option<Branch>) -> bool {
        let entry = self.moved.clone();
        let mut merged: HashMap<Place, Span> = HashMap::new();
        // Every listed path has to diverge for the whole construct to. A caller that
        // passes no default is saying the paths given are all of them.
        let mut all_diverge = true;

        let run = |cx: &mut Self, b: &Branch| -> bool {
            cx.moved = entry.clone();
            match b {
                Branch::Block(id) => cx.block(*id),
                Branch::Expr(e) => cx.value(*e),
                Branch::Nothing => false,
            }
        };

        for b in arms {
            let diverges = run(self, b);
            if !diverges {
                // A path that diverges never reaches the join, so what it moved cannot
                // be observed after it.
                for (p, s) in self.moved.clone() {
                    merged.entry(p).or_insert(s);
                }
            }
            all_diverge &= diverges;
        }
        if let Some(b) = &default {
            let diverges = run(self, b);
            if !diverges {
                for (p, s) in self.moved.clone() {
                    merged.entry(p).or_insert(s);
                }
            }
            all_diverge &= diverges;
        }

        // Nothing moved on any path that goes on is not the same as no path going on: `x = a`
        // in each branch gives back an `x` moved before them.
        self.moved = if all_diverge { entry } else { merged };
        all_diverge
    }

    // --- the moved set -----------------------------------------------------

    /// The places `destroy` has emptied through a `&mut` and nothing has filled yet.
    fn empty_places(&self) -> Vec<Place> {
        let empty = self.moved.iter().filter(|(_, at)| self.emptied.contains(at));
        empty.map(|(p, _)| p.clone()).collect()
    }

    /// The reference `e` is a part of the referent of, `at` in `at.name`, while that is empty.
    fn emptied_reference(&self, e: ExprId) -> Option<Place> {
        let mut e = e;
        loop {
            match self.body.expr(e).kind {
                hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
                    e = base
                }
                hir::ExprKind::Deref(inner) => e = inner,
                hir::ExprKind::Local(local) => {
                    let place = Place { local, path: Vec::new() };
                    let at = self.moved.get(&place)?;
                    return self.emptied.contains(at).then_some(place);
                }
                _ => return None,
            }
        }
    }

    /// Report a way out, at `span`, of the block where `destroy(at)` emptied what a `&mut`
    /// refers to, with nothing put back (spec §14.3, T-1135): its owner would drop it again.
    /// `before` were empty as the block began, which is an outer block's to answer for.
    fn leaves_empty(&mut self, before: &[Place], span: Span) {
        // A deferred statement leaves nothing: the way out that runs it is asked.
        if self.in_defer {
            return;
        }
        for place in self.empty_places() {
            if before.contains(&place) {
                continue;
            }
            let at = self.moved[&place];
            let name = self.body.local(place.local).name.clone();
            self.error(
                Diagnostic::error(
                    codes::MOVE_OUT_OF_BORROW,
                    format!("this leaves what `{name}` refers to destroyed"),
                )
                .at(self.file, span, "a way out with nothing in its place")
                .with_secondary(self.file, at, "destroyed here")
                .with_help(format!(
                    "the value belongs to whoever lent it, who will use it and drop it again: \
                     `construct({name}, …)` before every way out of this block, and make the \
                     value first where making it may fail (spec §14.3)"
                )),
            );
            // Said once: the ways out after this one leave the same place.
            self.moved.remove(&place);
        }
    }

    fn revive(&mut self, p: &Place) {
        self.moved.retain(|q, _| !p.is_prefix_of(q) && !q.is_prefix_of(p));
    }

    /// Report a field assigned in a value that was moved: one field does not give the others
    /// back, and `x.n = 2` after `eat(x)` made the whole of `x` readable again, a function it
    /// held null (spec §6.4, T-1116).
    fn check_owner_there(&mut self, p: &Place, span: Span) {
        let gone =
            self.moved.iter().find(|(q, _)| q.path.len() < p.path.len() && q.is_prefix_of(p));
        let Some((q, at)) = gone.map(|(q, s)| (q.clone(), *s)) else { return };
        let owner = self.field_path(&q);
        self.error(
            Diagnostic::error(
                codes::USE_AFTER_MOVE,
                format!("`{owner}` was moved, so it has no field to assign"),
            )
            .at(self.file, span, "a field of what is gone")
            .with_secondary(self.file, at, "moved here")
            .with_help(format!(
                "one field does not bring the others back: give `{owner}` a whole new value, \
                 `{owner} = …`, or move only the field you want out of it (spec §6.4)"
            )),
        );
    }

    /// Report if `p`, anything containing it, or anything inside it has been moved.
    fn check_live(&mut self, p: &Place, span: Span) {
        let hit = self.moved.iter().find(|(q, _)| q.overlaps(p)).map(|(q, s)| (q.clone(), *s));
        let Some((q, at)) = hit else { return };
        // A local the checker made, as a `parallel` result's `result·`, has no name in the
        // program: say what it holds instead (invariant 5, T-0545).
        let name = self.body.local(p.local).name.clone();
        let name = if name == dz_ast::IF_LET_WHOLE {
            "what this `if let` takes apart".to_owned()
        } else if name.ends_with('·') {
            "what this call returns".to_owned()
        } else {
            format!("`{name}`")
        };
        let whole = q.is_prefix_of(p);
        // The move and the use being the same expression means the loop carried it round:
        // the value was moved on the previous iteration, not before the loop.
        let looped = at.start <= span.start && span.end <= at.end;
        let d = if self.emptied.contains(&at) {
            Diagnostic::error(
                codes::USE_AFTER_MOVE,
                format!("what {name} refers to was destroyed and cannot be used"),
            )
            .at(self.file, span, "nothing is there")
            .with_secondary(self.file, at, "destroyed here")
            .with_help(
                "between `destroy(at)` and `construct(at, …)` the place is empty, so nothing \
                 may read it, write it or refer to it: read what is needed before the `destroy` \
                 (spec §14.3)",
            )
        } else if self.freed.contains(&at) && (whole || self.lent.contains(&at)) {
            let freed = self.field_path(&q);
            Diagnostic::error(
                codes::USE_AFTER_MOVE,
                match whole {
                    true => format!("`{freed}` was freed and cannot be used again"),
                    false => format!("{name} holds a pointer that was freed, `{freed}`"),
                },
            )
            .at(self.file, span, "used here after it was freed")
            .with_secondary(self.file, at, "freed here")
            .with_help(
                "the library's recipe lists the function in `frees`: it frees the pointer it is \
                 given, so this one points at nothing now; get a new one from the library \
                 (spec §15.1)",
            )
        } else if whole {
            Diagnostic::error(
                codes::USE_AFTER_MOVE,
                format!("{name} was moved and cannot be used again"),
            )
            .at(
                self.file,
                span,
                if looped {
                    "this runs more than once, and the second time it finds nothing here"
                } else if self.in_defer {
                    "a `defer` runs when its scope ends, which is after the move"
                } else {
                    "used here after the move"
                },
            )
            .with_secondary(self.file, at, "moved here")
            .with_help(if self.cloneable.contains(&at) {
                "a value that is not plain data moves when it is used by value, and a \
                 moved-from value is left at its defaults (spec §6.4); to keep this one, \
                 move a copy of it: write `.clone()` where it moved"
            } else {
                "a moved-from value is left at its defaults, and reading it back would \
                 almost never be what was meant (spec §6.4)"
            })
        } else {
            let field = self.field_path(&q);
            Diagnostic::error(
                codes::USE_OF_PARTIAL_MOVE,
                format!("{name} is only partly there: `{field}` was moved out of it"),
            )
            .at(self.file, span, "the whole value is used here")
            .with_secondary(self.file, at, "this field was moved out")
            .with_help(
                "move the remaining fields out one at a time, or move the whole value \
                 before taking any field out of it (spec §6.4)",
            )
        };
        // A move nothing wrote, of a value that can be cloned, is what was a copy before
        // values moved by default; writing `.clone()` there keeps it one (D-0106).
        let d = if self.cloneable.contains(&at) {
            let edit = dz_diag::Edit {
                file: self.file,
                span: Span { start: at.end, end: at.end },
                text: ".clone()".to_owned(),
            };
            d.with_fix("clone it where it moved: write `.clone()`", vec![edit])
        } else {
            d
        };
        self.error(d);
    }

    /// `a.b.c`, for a diagnostic that names which field went missing.
    fn field_path(&self, p: &Place) -> String {
        let mut out = self.body.local(p.local).name.clone();
        let mut ty = self.body.local(p.local).ty.clone();
        for index in &p.path {
            if let Some(n) = freed::element_step(*index) {
                out.push_str(&n.map_or("[..]".to_owned(), |n| format!("[{n}]")));
                ty = match ty.peeled() {
                    Ty::Array { elem, .. } => (**elem).clone(),
                    Ty::Optional(inner) => (**inner).clone(),
                    Ty::Named { args, .. } => args.last().cloned().unwrap_or(Ty::Error),
                    _ => Ty::Error,
                };
                continue;
            }
            let name = match ty.peeled() {
                Ty::Named { sym, .. } => self
                    .table
                    .struct_sig(*sym)
                    .and_then(|s| s.fields.get(*index))
                    .map(|f| (f.name.clone(), f.ty.clone())),
                _ => None,
            };
            match name {
                Some((n, t)) => {
                    out.push('.');
                    out.push_str(&n);
                    ty = t;
                }
                None => {
                    out.push_str(&format!(".{index}"));
                    ty = Ty::Error;
                }
            }
        }
        out
    }

    /// What an expression denotes: an owned place, a borrow, or a temporary.
    /// A field moved out of a value whose type has a `drop` of its own: that `drop` runs on
    /// the whole value, which would be missing a part, and never runs on a moved-from one,
    /// so it cannot be given the value without it (spec §6.4, T-0618). Rust's E0509.
    fn refuse_move_out_of_drop(&mut self, root: Ty, path: &[usize], span: Span) {
        let mut ty = root;
        for &i in path {
            if let Ty::Named { sym, .. } = &ty {
                let own =
                    self.table.struct_sig(*sym).is_some_and(|s| s.drop.is_some() || s.cpp_owned)
                        || self.table.base_has_drop(*sym);
                if own {
                    let name = self.type_name(&ty);
                    self.error(
                        Diagnostic::error(
                            codes::MOVE_OUT_OF_DROP,
                            format!("cannot move a field out of a `{name}`, which has a `drop`"),
                        )
                        .at(self.file, span, format!("`{name}`'s `drop` needs this field"))
                        .with_help(
                            "a value whose type has a `drop` is dropped whole, so a field moves \
                             out of it only by leaving something in its place: write \
                             `take(&mut …)`, which leaves the field's defaults, or \
                             `replace(&mut …, value)` (spec §6.4)",
                        ),
                    );
                    return;
                }
            }
            ty = match &ty {
                Ty::Named { sym, args } => match self.table.struct_sig(*sym) {
                    Some(s) => match self.table.field_types(*sym, args, &s.fields).get(i) {
                        Some(t) => t.clone(),
                        None => return,
                    },
                    None => return,
                },
                Ty::Tuple(ts) => match ts.get(i) {
                    Some(t) => t.clone(),
                    None => return,
                },
                _ => return,
            };
        }
    }

    fn denotes(&self, e: ExprId) -> Denotes {
        match &self.body.expr(e).kind {
            hir::ExprKind::Local(l) => {
                // A method's `self` is a receiver, not something the method owns: §7.3
                // gives methods `&self`/`&mut self`, and the HIR records the struct type
                // because `.` reaches through either way.
                if self.body.local(*l).name == "self" {
                    Denotes::Borrowed
                } else {
                    Denotes::Owned(Place { local: *l, path: Vec::new() })
                }
            }
            hir::ExprKind::Field { base, index } | hir::ExprKind::TupleIndex { base, index } => {
                // Reaching through a pointer or reference lands outside this function.
                if matches!(
                    self.body.ty(*base),
                    Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. }
                ) {
                    return Denotes::Borrowed;
                }
                match self.denotes(*base) {
                    Denotes::Owned(mut p) => {
                        p.path.push(*index);
                        Denotes::Owned(p)
                    }
                    other => other,
                }
            }
            // An index is a runtime value, so which element moved is not knowable here.
            hir::ExprKind::Index { .. } | hir::ExprKind::Deref(_) => Denotes::Borrowed,
            // A `static` belongs to the whole program, not to this function, so nothing may
            // be moved or copied out of it any more than out of a borrow (spec §7.7).
            hir::ExprKind::Static(_) => Denotes::Borrowed,
            _ => Denotes::Temporary,
        }
    }

    /// Is this place part of a `static`, reached without going through a pointer? Only for
    /// wording: the rules are a borrow's.
    /// Whether `e` is a place this body may write though it does not own it: through a
    /// `&mut` or a `^mut`, or `self` in a `&mut self` method, where `take` and `replace`
    /// can move its value out (D-0141).
    fn writable_place(&self, e: ExprId) -> bool {
        match self.body.expr(e).kind {
            hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
                match self.body.ty(base) {
                    Ty::Ref { mutable, .. } | Ty::Ptr { mutable, .. } => *mutable,
                    _ => self.writable_place(base),
                }
            }
            hir::ExprKind::Local(l) => match &self.body.local(l).ty {
                Ty::Ref { mutable, .. } | Ty::Ptr { mutable, .. } => *mutable,
                _ if self.body.local(l).name == "self" => match &self.body.owner {
                    hir::BodyOwner::Method { owner, name } => self
                        .table
                        .methods_sig(*owner)
                        .and_then(|s| s.methods.get(name))
                        .is_some_and(|m| m.takes_self == Some(true)),
                    _ => false,
                },
                _ => false,
            },
            _ => false,
        }
    }

    fn in_static(&self, e: ExprId) -> bool {
        match self.body.expr(e).kind {
            hir::ExprKind::Static(_) => true,
            hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
                !matches!(self.body.ty(base), Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. })
                    && self.in_static(base)
            }
            _ => false,
        }
    }
}

/// One alternative path through an `if`, a `switch` arm or an `or` clause.
#[derive(Clone, Copy)]
enum Branch {
    Block(BlockId),
    Expr(ExprId),
    /// The path where nothing happens: an `if` with no `else`, an `or` that succeeded.
    Nothing,
}

/// The parameter `at: &mut T` whose referent `dst`, the storage a `construct` or a `destroy` is
/// given, is the whole of: `at` in `destroy(at)`, which the checker reads as `at`'s referent.
/// Not a local's: what `let at = &mut s` refers to has a name here, `s`, which reads it with
/// `at` nowhere in sight. Nor a closure's, whose captures are the names of another body.
pub(crate) fn referred_to(body: &hir::Body, dst: ExprId) -> Option<LocalId> {
    let hir::ExprKind::Deref(inner) = body.expr(dst).kind else { return None };
    let hir::ExprKind::Local(at) = body.expr(inner).kind else { return None };
    let given = body.params.contains(&at) && !matches!(body.owner, hir::BodyOwner::Closure { .. });
    (given && matches!(body.local(at).ty, Ty::Ref { mutable: true, .. })).then_some(at)
}
