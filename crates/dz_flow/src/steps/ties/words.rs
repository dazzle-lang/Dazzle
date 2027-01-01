//! What each finding says to who wrote the program: the place by the name it has there, where it
//! ended, and what to write instead. The words are those of the check there was (`ties/report.rs`),
//! which tells of what both find.

use dz_ast::Vis;
use dz_check::{type_name_in_file, TypeTable};
use dz_diag::{Diagnostic, Edit, Label};
use dz_hir::ty::Ty;
use dz_hir::{Body, BodyOwner};
use dz_resolve::Resolution;
use dz_span::Span;

use super::place::{Hop, Place, Root};
use super::state::View;
use super::{Finding, OfDefault, Program, Walk};
use crate::steps::print::owner_name;
use crate::steps::{Element, NameId, NameKind, Op};
use crate::ties::report::kills_fix;

/// What a clause should say, whole, and where the one written is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Clause {
    pub text: String,
    pub at: Option<Span>,
}

/// What a finding is of, by the names of the program; a place that has none there is `None`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Told {
    /// A view of `of` is used. `ended` is where that ended, and how.
    Used { of: Option<String>, ended: Option<Span>, how: &'static str },
    /// A closure written at `made` is used, or the caller is given back `to` with it in, when what it captured is gone,
    /// which was kept in the function, or in the pass of a `parallel for`.
    Closure { made: Span, to: Option<String>, pass: bool, ended: Option<Span> },
    /// What the caller lent as `of` goes back with a view of `from`, which ended.
    GivenBack { of: Option<String>, from: Option<String>, ended: Option<Span> },
    /// The same, where that is in what an `rc` keeps, and may have ended through another handle.
    Freed { of: Option<String>, rc: String, ended: Option<Span> },
    /// What an `rc` keeps is used, and the guard that kept it there ended: it was taken at `taken`.
    Unheld { rc: String, taken: Option<Span>, ended: Option<Span> },
    /// What the call runs frees `killed`, in what an `Rc` keeps, through a handle of its own, and an
    /// argument leads there.
    AliasedByHandle { killed: Option<String>, by_value: bool },
    /// The call runs C's code, which may write `killed`, a global of its own, or what may be one.
    AliasedByC { killed: Option<String> },
    /// The call ends `killed` by its clause, and what it runs opens a handle to that.
    Opened { killed: Option<String> },
    /// Two calls that run together, of which `writer`, at `writes`, writes `of`.
    Together {
        of: Option<String>,
        writer: String,
        reader: String,
        writes: Span,
        both: bool,
        rc: Option<String>,
        /// Whether one of them runs a function value, which is given all that a closure captured.
        by_value: bool,
    },
    /// Every pass of the loop at `passes` writes `of`.
    PassWrites { of: Option<String>, rc: Option<String>, passes: Span },
    /// A pass reads `of`, where another pass of the loop at `passes` may write.
    PassReads { of: Option<String>, rc: Option<String>, passes: Span },
    /// `callee` gives another thread what its `lent` is, and another argument leads there too.
    LentTwice { of: Option<String>, callee: String, lent: String, rc: Option<String> },
    /// A pass ended the memory that the loop walks, `of`.
    NextPass { of: Option<String>, ended: Option<Span> },
    /// The body gives another thread what `lent` is, and its `lends` does not say so.
    Lends { lent: String, clause: Clause },
    /// The body's `lends` names `lent`, and nothing gives that to another thread.
    LendsNever { lent: String, clause: Clause },
    /// Another thread is given a reference into the `#[thread_local]` static `name`.
    ThreadLocal { name: String },
    /// A call ends `killed`, and another argument leads into it.
    Aliased { killed: Option<String> },
    /// A closure ends `killed`, which it captured.
    Captured { killed: Option<String> },
    /// A closure ends `killed`, a static's or through a parameter of its own, and its type does not
    /// say so.
    TypeKills { killed: Option<String>, of_static: bool },
    /// The body ends `killed`, and its `kills` does not say so.
    Kill { killed: Option<String> },
    /// A view of `from` is kept in `to`, and its `sends` does not say so.
    Send { from: Option<String>, to: Option<String> },
    /// A view of `of` is returned, and its `in` does not say so.
    Return { of: Option<String> },
    /// The check cannot tell where something points.
    Lost,
}

/// The findings of `body` as `dz check` shows them, each mistake once: a use inside another of what
/// ended at one place is the one told.
pub fn tell(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    found: &[Finding],
) -> Vec<Diagnostic> {
    let end_of = |f: &Finding| match &f.told {
        Told::Used { ended, .. }
        | Told::Freed { ended, .. }
        | Told::Closure { ended, .. }
        | Told::Unheld { ended, .. }
        | Told::NextPass { ended, .. } => Some(*ended),
        _ => None,
    };
    let is_told_inside = |f: &Finding| {
        found.iter().any(|g| {
            g.span != f.span
                && f.span.start <= g.span.start
                && g.span.end <= f.span.end
                && end_of(f).is_some()
                && end_of(f) == end_of(g)
        })
    };
    let mut told: Vec<&Finding> = Vec::new();
    for f in found.iter().filter(|f| !is_told_inside(f)) {
        // All that one call frees through a handle is one mistake of it, and so are the places it ends
        // under another argument: the arguments given it.
        let by_handle = |t: &Told| matches!(t, Told::AliasedByHandle { .. });
        let is_alias = |t: &Told| matches!(t, Told::Aliased { .. });
        let same = |t: &Finding| {
            t.told == f.told
                || by_handle(&t.told) && by_handle(&f.told)
                || is_alias(&t.told) && is_alias(&f.told)
        };
        if !told.iter().any(|t| t.code == f.code && t.span == f.span && same(t)) {
            told.push(f);
        }
    }
    // One clause says all of them, so the first has the fix.
    let is_kill = |f: &Finding| matches!(f.told, Told::Kill { .. });
    let kills = told.iter().filter(|f| is_kill(f)).map(|f| match &f.told {
        Told::Kill { killed } => killed.as_deref(),
        _ => None,
    });
    let kills: Option<Vec<&str>> = kills.collect();
    let mut fix = kills.and_then(|k| kills_fix(body, table, res, &k));
    let mut has_lends = false;
    let said = |f: &Finding| {
        let d = one(body, table, res, f);
        let lends = match &f.told {
            Told::Lends { clause, .. } | Told::LendsNever { clause, .. } if !has_lends => {
                has_lends = true;
                lends_fix(body, clause)
            }
            _ => None,
        };
        match lends.or_else(|| fix.take_if(|_| is_kill(f))) {
            Some((title, edit)) => d.with_fix(title, vec![edit]),
            None => d,
        }
    };
    told.into_iter().map(said).collect()
}

/// The `lends` that `body` needs, as a fix; none of a function that a macro wrote, which has every token at
/// the invocation.
fn lends_fix(body: &Body, clause: &Clause) -> Option<(String, Edit)> {
    let start = body.block(body.root).span.start;
    if start <= body.span.end {
        return None;
    }
    let title = match (clause.text.is_empty(), clause.at) {
        (true, _) => "remove the clause".to_owned(),
        (false, Some(_)) => format!("write `{}`", clause.text),
        (false, None) => format!("add `{}`", clause.text),
    };
    let (span, text) = match clause.at {
        Some(at) => (at, clause.text.clone()),
        None => (Span::new(start as usize, start as usize), format!("{} ", clause.text)),
    };
    Some((title, Edit { file: body.file, span, text }))
}

/// The findings in the defaults that the implementation numbered `imp` takes, each told there.
pub fn tell_impl(imp: usize, program: &Program<'_>, found: &[OfDefault]) -> Vec<Diagnostic> {
    let (table, res) = (program.table, program.res);
    let at = &table.impls()[imp];
    let mut out = Vec::new();
    for f in found {
        let Some(body) = program.body(&f.of) else { continue };
        let default = match &f.of {
            BodyOwner::Closure { parent, .. } => parent,
            owner => owner,
        };
        let (taken, ty) =
            (owner_name(default, table, res), type_name_in_file(res, at.file, &at.self_ty));
        let mut d = one(body, table, res, &f.finding);
        d.message = format!("`{ty}` takes the default `{taken}`, and {}", d.message);
        for l in &mut d.labels {
            l.primary = false;
        }
        let name = taken.rsplit("::").next().unwrap_or(&taken);
        let label = format!("`{ty}` has no `{name}` of its own");
        let label = Label::primary(at.file, at.span, label);
        d.labels.insert(0, label);
        d.notes = vec![format!(
            "help: a trait's default is checked for each type that takes it, and this one is right for a type \
             with nothing to end: write the method in this `impl`, for what `{ty}` is (spec §6.7, §7.6)"
        )];
        out.push(d);
    }
    out
}

fn one(body: &Body, table: &TypeTable, res: &Resolution, f: &Finding) -> Diagnostic {
    let file = body.file;
    let is_ctor = matches!(body.owner, BodyOwner::Ctor { .. });
    let owner = match &body.owner {
        BodyOwner::Closure { .. } => "this closure".to_owned(),
        BodyOwner::Ctor { owner, .. } => format!("`{}`", res.symbol(*owner).name),
        owner => format!("`{}`", owner_name(owner, table, res)),
    };
    let of = |n: &Option<String>, or: &str| match n {
        Some(n) => format!("`{n}`"),
        None => or.to_owned(),
    };
    let error = |message: String| Diagnostic::error(f.code, message);
    match &f.told {
        Told::Used { of: None, ended, .. } => {
            let d = error("used after the value it points into was dropped".to_owned())
                .at(file, f.span, "points into a value that was made and not kept");
            let d = match ended {
                Some(at) if *at != f.span => d.with_secondary(file, *at, "dropped once this is done"),
                _ => d,
            };
            d.with_help(
                "a value that no `let` keeps is dropped at the end of its statement, or of the branch that \
                 makes it: bind it to a `let` that lives as long, and take the view from that (spec §6.5)",
            )
        }
        // It goes as the body does, so nothing here is a place to point at.
        Told::Used { of: Some(what), ended, how }
            if matches!(*how, "it went out of scope" | "it was returned")
                && ended.is_none_or(|at| at == f.span || at == body.span) =>
        {
            error(format!("this returns a view into `{what}`, which dies as the function returns"))
                .at(file, f.span, format!("points into `{what}`"))
                .with_help(format!(
                    "`{what}` is this function's own, a local or a parameter taken by value: return \
                     something owned (a `String` rather than a `str`), or take it by reference so what is \
                     returned outlives the call (spec §6.7)"
                ))
        }
        Told::Used { of: Some(what), ended, how } => {
            let what = format!("`{what}`");
            let d = error(format!("used after the memory it points into was killed: {what}"))
                .at(file, f.span, format!("points into {what}"));
            let d = match ended {
                // A loop comes round to it, or it is all one call.
                Some(at) if *at != f.span => d.with_secondary(file, *at, ending(how, &what)),
                _ => d,
            };
            d.with_help(
                "a call, write, move or drop that can move or free memory ends every reference into it: \
                 use this before that happens, or get it again after (spec §6.7)",
            )
        }
        Told::NextPass { of: what, ended } => {
            let what = of(what, "what it walks");
            let d = error(format!("the loop goes on over memory its body killed: {what}"))
                .at(file, f.span, format!("the next pass reads {what}"));
            let d = match ended {
                Some(at) if *at != f.span => {
                    d.with_secondary(file, *at, format!("this kills {what}"))
                }
                _ => d,
            };
            d.with_help(
                "a loop walks its container's memory, so moving that memory ends the loop: `break` right \
                 after the call, or collect what to do and do it once the loop is over (spec §6.7)",
            )
        }
        Told::Closure { made, to, pass, .. } => {
            let of = match pass {
                true => "the pass of `parallel for`",
                false => "the function",
            };
            let kept = format!("what it captured is kept in {of}, and goes with it");
            let d = error(format!("this closure outlives {of} it is written in"));
            let d = match made.start < f.span.end && f.span.start < made.end {
                true => d.at(file, *made, kept),
                false => {
                    let leaves = match to {
                        Some(to) => format!("the caller gets {to} back with it"),
                        None => "it is still in use here".to_owned(),
                    };
                    d.at(file, f.span, leaves).with_secondary(file, *made, kept)
                }
            };
            d.with_help(
                "a closure that captures anything, `self` and its fields too, is a view of where it is written: \
                 pass it down and call it there, or give a function that captures nothing (spec §7.8)",
            )
        }
        Told::Freed { of: what, rc, ended } => {
            let what = of(what, "what an `Rc` keeps");
            let d = error(format!("used after the memory it points into was killed: {what}"))
                .at(file, f.span, format!("points into {what}"));
            let d = match ended {
                Some(at) if *at != f.span => {
                    d.with_secondary(file, *at, format!("what runs here may free {what}"))
                }
                _ => d,
            };
            d.with_help(
                "no signature says what a function, a `drop` or an operator frees through an `Rc` or a `Weak` \
             of its own: use this before that runs, or get it again after (spec §6.7, §14.5)",
            )
            .with_note(shared_note(rc))
        }
        Told::Unheld { rc, taken, .. } => {
            let d = error(format!("used after the `{rc}` that kept it alive ended"))
                .at(file, f.span, "nothing holds the value any more");
            let d = match taken {
                Some(at) if *at != f.span => d.with_secondary(
                    file,
                    *at,
                    format!("reaching the value here takes a strong `{rc}`, held until the block ends"),
                ),
                _ => d,
            };
            d.with_help(
                "`if let` and `or` hold an `Rc`'s value only while their block runs, and after it any `Rc` \
             of it may go: use this inside that block, take the `or` in the block that uses it, or copy \
             out what is needed (spec §14.5)",
            )
        }
        Told::AliasedByHandle { killed, by_value } => {
            let killed = of(killed, "what an `Rc` keeps");
            // This body cannot tell which it was given (T-1368).
            let who = match by_value {
                true => {
                    "the function called may be any that the program makes into a value of this type, a closure \
             or a `fn`, and one of them"
                }
                false => "the function, or one it calls,",
            };
            error(format!(
                "this call frees {killed} through another handle to it, and what it is given points there"
            ))
            .at(file, f.span, format!("this call frees {killed}"))
            .with_help(format!(
                "{who} opens an `Rc` or a `Weak` that may be to the same value and frees part of it, and \
             inside it the argument would then point at freed memory: give it a copy, `.clone()`, of what \
             it reads, or do the freeing after the call (spec §14.5, D-0185)"
            ))
        }
        Told::AliasedByC { killed } => {
            let killed = of(killed, "a global of its own");
            error(format!("this call runs C that may write {killed}, and what it is given points there"))
                .at(file, f.span, format!("this call may write {killed}"))
                .with_help(
                    "C may write any of its globals whenever it runs, and inside the function the argument would \
                     then be of what is there no longer: give it a copy, `.clone()`, of what it reads \
                     (spec §15.2)",
                )
        }
        Told::Opened { killed } => {
            let killed = of(killed, "what an `Rc` keeps");
            error(format!("this call kills {killed}, and opens another handle to it"))
                .at(file, f.span, format!("this call kills {killed}"))
                .with_help(
                    "the function takes what it was lent and what its `Rc` or `Weak` keeps to be apart, so inside \
             it a view of the one would point at freed memory: pass a handle to another value, or call it \
             with no block of the same value open (spec §14.5, D-0185)",
                )
        }
        Told::Together { of: what, writer, reader, writes, both, rc, by_value } => {
            let what = of(what, "memory that has no name here");
            let (message, label) = match both {
                true => (
                    format!("`{writer}` and `{reader}` both write {what}, and they run at the same time"),
                    format!("`{reader}` writes {what}"),
                ),
                false => (
                    format!("`{writer}` writes {what}, which `{reader}` reads at the same time"),
                    format!("`{reader}` reads {what}"),
                ),
            };
            let d = error(message)
                .at(file, f.span, label)
                .with_secondary(file, *writes, format!("`{writer}` writes {what}"))
                .with_help(
                    "the calls in `parallel` run at the same time, so a place one of them writes is \
             touched by no other: give each call memory of its own, or call these two one after the \
             other (spec §22.3)",
                );
            let d = match by_value {
                true => d.with_note(crate::ties::CLOSURES_TOGETHER),
                false => d,
            };
            with_shared_note(d, rc)
        }
        Told::PassWrites { of: what, rc, passes } => {
            let what = of(what, "memory from outside the loop");
            let d = error(format!("every pass of `parallel for` may write {what}"))
                .at(file, f.span, format!("this writes {what}"))
                .with_secondary(file, *passes, "the passes run at the same time")
                .with_help(
                    "a pass writes the element that it is given, and nothing else from outside the loop: write \
             it before or after the loop, or keep what each pass writes in its own element (spec \
             §22.3, §22.4)",
                );
            with_shared_note(d, rc)
        }
        Told::PassReads { of: what, rc, passes } => {
            let what = of(what, "memory from outside the loop");
            let d = error(format!("a pass of `parallel for` reads {what}, which another pass may write"))
                .at(file, f.span, format!("this reads {what}"))
                .with_secondary(file, *passes, "the passes write the elements of this")
                .with_help(
                    "the passes run at the same time, each writing its own element, so none may read \
             another's, under any name: read what the passes need before the loop (spec §22.3)",
                );
            with_shared_note(d, rc)
        }
        Told::LentTwice { of: what, callee, lent, rc } => {
            let what = of(what, "that");
            let d = error(format!(
                "`{callee}` lends `{lent}` to another thread, and something else it is given reaches it"
            ))
            .at(file, f.span, format!("another thread writes {what}, and this leads there twice"))
            .with_help(
                "a function that `lends` a parameter has another thread write what it reaches while the \
             function runs, and it is checked once, for every caller, with its parameters taken as \
             separate: give it something no other argument reaches, or a copy (spec §22.3, §22.12)",
            );
            with_shared_note(d, rc)
        }
        Told::Lends { lent, clause } => error(format!(
            "{owner} lets another thread change what `{lent}` reaches, and does not say so"
        ))
        .at(file, f.span, format!("`{lent}` is lent to another thread here"))
        .with_help(format!(
            "a caller reads this clause to keep what it lends apart from its other arguments, since another \
             thread writes it, and to put it where that thread may grow it: the body needs `{}` (spec §22.12)",
            clause.text
        )),
        Told::LendsNever { lent, .. } => {
            error(format!("{owner} never lends `{lent}` to code that runs at the same time"))
                .at(file, f.span, "more than the body lends")
                .with_help(
                    "`lends` makes callers put what they give where another thread may grow it, so it says \
             exactly what one may change (spec §22.12)",
                )
        }
        Told::ThreadLocal { name } => error(format!(
            "a reference into the `#[thread_local]` static `{name}` goes to another thread"
        ))
        .at(file, f.span, format!("another thread is given this thread's `{name}`"))
        .with_help(format!(
            "each thread that names `{name}` has its own, and this reference is to the one of the thread it was \
             taken on, which may write it at the same time: copy the value into a local first and lend that, or \
             name `{name}` in the code that runs there, for that thread's own (spec §7.7, §22.3)"
        )),
        Told::GivenBack { of: to, from, ended } => {
            let (to, from) = (of(to, "what the caller lent"), of(from, "a value with no name"));
            let d = error(format!("{to} is left pointing into {from}, which has ended"))
                .at(file, f.span, format!("the caller gets {to} back here"));
            let d = match ended {
                Some(at) if *at != f.span => {
                    d.with_secondary(file, *at, format!("{from} ends here"))
                }
                _ => d,
            };
            d.with_help(
                "what a caller lends has to be good when it is given back: put something in it that \
                 outlives the call (spec §6.7)",
            )
        }
        Told::Aliased { killed } => {
            let killed = of(killed, "memory");
            error(format!("this call ends {killed}, and another argument points into it"))
                .at(file, f.span, format!("one argument lets the call end {killed}, and another points there"))
                .with_help(
                    "the function is checked once, for every caller, with its arguments taken as separate, \
                     so inside it one would point at freed memory: pass a copy, or something the other \
                     does not own (spec §6.7)",
                )
        }
        Told::Kill { killed } => {
            let killed = of(killed, "memory of its caller's");
            error(format!("{owner} kills {killed}, and its `kills` clause does not say so"))
                .at(file, f.span, format!("kills {killed}"))
                .with_help(
                    "a signature says what a call may kill, so a caller knows which of its references \
                     survive: name this in `kills`, by its tie where the caller cannot see the field (spec §6.7)",
                )
        }
        Told::Captured { killed } => {
            let killed = of(killed, "memory");
            error(format!("this closure kills {killed}, which it captured"))
                .at(file, f.span, format!("kills {killed}"))
                .with_help(
                    "a closure is a view of what it captures, so it kills none of it: change it after the \
             call instead, or pass it to the function that takes the closure (spec §7.8)",
                )
        }
        Told::TypeKills { killed, of_static } => {
            let killed = of(killed, "memory of its caller's");
            error(format!("this closure kills {killed}, which its type does not allow"))
                .at(file, f.span, format!("kills {killed}"))
                .with_help(match of_static {
                    true => {
                        "a call through a closure kills what the `kills` clause of its `view fn` type says, \
             and its callers rely on that: do this in a function, whose own clause says it, or \
             pass the closure as a type that does (spec §6.7, §7.8)"
                    }
                    false => {
                        "a closure kills through its parameters at most what the `kills` clause of the \
             `view fn` type it is passed as says, since its callers rely on that: add the path \
             to that type's clause (spec §6.7, §7.8)"
                    }
                })
        }
        Told::Send { from, to } => {
            let (from, to) = (of(from, "memory of its caller's"), of(to, "what it was lent"));
            error(format!(
                "{owner} keeps a view of {from} in {to}, and its `sends` clause does not say so"
            ))
            .at(file, f.span, format!("{to} views {from} from here on"))
            .with_help(
                "a signature says which argument's memory a call leaves in another, so a caller keeps \
                 the one for as long as the other: `sends a to b` (spec §6.7)",
            )
        }
        Told::Return { of: what } if is_ctor => {
            let what = of(what, "memory that it does not name");
            error(format!("{owner} keeps a view of {what} in a tie that its `into` gives to another"))
                .at(file, f.span, format!("a tie of what this makes may point into {what}"))
                .with_help(
                    "a caller keeps each argument for as long as the tie that its `into` names is used: fill \
                     that tie from it alone, and call no method that moves one tie's view to another (spec §6.7)",
                )
        }
        Told::Return { of: what } => {
            let what = of(what, "memory that its `in` does not name");
            error(format!("{owner} returns a view of {what}, and its `in` clause does not say so"))
                .at(file, f.span, format!("points into {what}"))
                .with_help(
                    "a caller keeps a result for as long as what its `in` names lives: name this place too, \
                     or return what is in one that it names (spec §6.7)",
                )
        }
        Told::Lost => error("the ownership check cannot follow this".to_owned())
            .at(file, f.span, "not followed")
            .with_help(
                "nothing here says where this points, so nothing can say that it is still there: take it \
                 from what holds it, by a name (spec §6.7)",
            ),
    }
}

fn with_shared_note(d: Diagnostic, rc: &Option<String>) -> Diagnostic {
    match rc {
        Some(rc) => d.with_note(shared_note(rc)),
        None => d,
    }
}

/// Why two handles were taken to be of one value.
fn shared_note(rc: &str) -> String {
    format!(
        "two `{rc}`s hold one value only if they may come from one `{rc}(…)`, and these may: one may be a \
             clone of the other, both may be made by one `{rc}(…)` that runs for each, as one constructor's does for \
             two values, or both kept where every handle is taken as any other kept there, one field of a struct, a \
             container, a tuple or a type parameter (spec §14.5)"
    )
}

/// What the instruction that ended `what` did to it.
fn ending(how: &str, what: &str) -> String {
    match how {
        "a call ends what it is in" => format!("this call kills {what}"),
        "it was moved" => format!("the move here takes {what} with it"),
        "it was written over" => format!("{what} is written over here, which drops it"),
        "it went out of scope" => format!("{what} is dropped here"),
        _ => format!("{what} ends here"),
    }
}

impl Walk<'_> {
    pub(super) fn told_used(&self, v: View) -> Told {
        let (site, how) = self.reasons.borrow()[v.dead as usize];
        if let (true, Some(rc)) = (v.lender, self.handle_named(&self.places.ty(v.at))) {
            let taken = match self.places.root_of(v.at) {
                Root::Name(n) => match self.steps.names[n.index()].kind {
                    NameKind::Local(l) | NameKind::Param(l) => Some(self.body.local(l).span),
                    _ => None,
                },
                _ => None,
            };
            return Told::Unheld { rc, taken, ended: self.span_of(site) };
        }
        if let Root::Shared(n) = self.places.root_of(v.at) {
            let rc = self.handle_named(&self.shared.borrow()[n as usize].0.handle);
            let rc = rc.unwrap_or_else(|| "Rc".to_owned());
            return Told::Freed { of: self.spelled(v.at), rc, ended: self.span_of(site) };
        }
        if let Some(made) = self.closure_at(v) {
            let pass = self.is_of_a_pass(site);
            return Told::Closure { made, to: None, pass, ended: self.span_of(site) };
        }
        Told::Used { of: self.spelled(v.at), ended: self.span_of(site), how }
    }

    pub(super) fn told_given_back(&self, slot: Place, v: View) -> Told {
        let (site, _) = self.reasons.borrow()[v.dead as usize];
        if let Some(made) = self.closure_at(v) {
            // The slot is in the function value.
            let value = self.places.parent(slot).map_or(slot, |(up, _)| up);
            let to = match self.spelled(value) {
                Some(slot) => Some(format!("`{slot}`")),
                None => Some("what it lent".to_owned()),
            };
            let pass = self.is_of_a_pass(site);
            return Told::Closure { made, to, pass, ended: self.span_of(site) };
        }
        Told::GivenBack {
            of: self.spelled(slot),
            from: self.spelled(v.at),
            ended: self.span_of(site),
        }
    }

    /// Whether what ends at `site` does with the passes of a `parallel for`, and not with the function.
    fn is_of_a_pass(&self, (block, at): (u32, u32)) -> bool {
        let Some(block) = self.steps.blocks.get(block as usize) else { return false };
        let after = block.instrs.get(at as usize..).unwrap_or_default();
        let next = after.iter().find(|i| !matches!(i.op, Op::End { .. }));
        matches!(next.map(|i| &i.op), Some(Op::Parallel { begins: false, passes: true }))
    }

    /// Where the closure is written that keeps what it captured at `v`, if one does.
    fn closure_at(&self, v: View) -> Option<Span> {
        let Root::Name(n) = self.places.root_of(v.at) else { return None };
        let name = &self.steps.names[n.index()];
        (name.kind == NameKind::Captures).then_some(name.span)
    }

    /// `ty` as this file writes it, if it is a handle's.
    pub(super) fn handle_named(&self, ty: &Ty) -> Option<String> {
        let named = |ty| dz_check::type_name_in_file(self.places.res, self.body.file, ty);
        self.program.counted.is_handle(ty).then(|| named(ty))
    }

    fn span_of(&self, (block, at): (u32, u32)) -> Option<Span> {
        let block = self.steps.blocks.get(block as usize)?;
        Some(block.instrs.get(at as usize)?.span)
    }

    /// `p` by the names this body can see, as far as they go: `list[0].name`, `s.cur`. A field that
    /// it cannot name stands for nothing, so what `xs[0]` of a `List` is in is `xs[0]`, and the text
    /// of a `String` is the `String`.
    pub(super) fn spelled(&self, p: Place) -> Option<String> {
        let mut steps = Vec::new();
        let mut at = p;
        while let Some((up, hop)) = self.places.parent(at) {
            steps.push((up, hop));
            at = up;
        }
        let mut out = match self.places.root_of(p) {
            Root::Name(n) => self.name_of(n)?,
            Root::Static(s) => self.places.res.symbol(s).name.clone(),
            Root::Caller(slot) => self.spelled(slot)?,
            Root::Shared(n) => self.handle_named(&self.shared.borrow()[n as usize].0.handle)?,
            _ => return None,
        };
        // Past a field that has no name here, only the element it is in is told.
        let mut hidden = false;
        // The tie that field is of, told where the place is in the memory behind it and no further.
        let mut tie = None;
        let mut behind = false;
        for (up, hop) in steps.into_iter().rev() {
            behind |= hidden && matches!(hop, Hop::Owned | Hop::Inline | Hop::Range);
            match hop {
                Hop::Field(n) | Hop::Overlaid(n) if !hidden => {
                    match self.is_seen(&self.places.ty(up), &n) {
                        true => out += &format!(".{n}"),
                        false => {
                            hidden = true;
                            tie = self.tie_of(&self.places.ty(up), &n);
                        }
                    }
                }
                Hop::Part(i) if !hidden => out += &format!(".{i}"),
                Hop::Element(e) => {
                    out += &match e {
                        Element::Literal(v) => format!("[{v}]"),
                        Element::Name { name, plus } => match (self.name_of(name), plus) {
                            (Some(i), 0) => format!("[{i}]"),
                            (Some(i), n) if n > 0 => format!("[{i} + {n}]"),
                            (Some(i), n) => format!("[{i} - {}]", -n),
                            (None, _) => "[*]".to_owned(),
                        },
                        Element::Any => "[*]".to_owned(),
                    };
                    (hidden, behind, tie) = (false, false, None);
                }
                Hop::Range if !hidden => {
                    out += "[..]";
                    break;
                }
                Hop::Payload(_) | Hop::Some | Hop::Ok | Hop::Error | Hop::Owned | Hop::Object => {}
                Hop::Field(_) | Hop::Overlaid(_) | Hop::Part(_) | Hop::Range => {}
                Hop::AnyField
                | Hop::Parts(..)
                | Hop::AnyPart
                | Hop::Key(..)
                | Hop::Inline
                | Hop::Under(_)
                | Hop::Within(_) => break,
            }
        }
        if let (true, Some(tie)) = (behind, tie) {
            out += &format!("@{tie}");
        }
        Some(out)
    }

    /// The tie that a `ty` declares for what its field `n` leads to, if it is for nothing deeper.
    fn tie_of(&self, ty: &Ty, n: &str) -> Option<String> {
        let Ty::Named { sym, .. } = ty else { return None };
        let ties = &self.places.table.struct_sig(*sym)?.ties;
        let is_it = |p: &dz_ast::TiePath| p.root.name == n && p.steps.is_empty();
        ties.iter().find(|t| t.paths.iter().any(is_it))?.name.clone()
    }

    fn name_of(&self, n: NameId) -> Option<String> {
        match &self.steps.names[n.index()].kind {
            NameKind::Local(l) | NameKind::Param(l) => Some(self.body.local(*l).name.clone()),
            NameKind::Static(s) => Some(self.places.res.symbol(*s).name.clone()),
            NameKind::Const(_) | NameKind::Literal(_) | NameKind::Temp | NameKind::Captures => None,
        }
    }

    /// Whether this body's file may name the field `n` of a `ty`.
    fn is_seen(&self, ty: &Ty, n: &str) -> bool {
        let Ty::Named { sym, .. } = ty else { return true };
        let table: &TypeTable = self.places.table;
        let from = table.field_declarer(*sym, n);
        if Some(self.places.res.symbol(from).module)
            == self.places.res.module_of_file(self.body.file)
        {
            return true;
        }
        let Some(sig) = table.struct_sig(from) else { return true };
        sig.fields.iter().any(|f| f.name == n && f.vis == Vis::Public)
    }
}
