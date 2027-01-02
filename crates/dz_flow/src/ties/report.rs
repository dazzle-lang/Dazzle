//! The tie analysis's findings as diagnostics, in terms of the user's code (spec §6.7).
//!
//! A place is shown as a tie path a signature could write: the parameter, its public
//! fields, and the ties a type declares rather than the private fields behind them, so
//! `SlotMap`'s `m_slot_of`'s array reads as `@items`. A clause mismatch carries the clause
//! the body needs, as a fix `dz fix` applies and the editor offers.

use dz_ast::{Ident, TiePath, TieStep};
use dz_check::{FnSig, TypeTable};
use dz_diag::{codes, Diagnostic, Diagnostics, Edit, Fix};
use dz_hir::ty::Ty;
use dz_hir::{Body, BodyOwner, Hir};
use dz_resolve::{Resolution, SymbolId};
use dz_span::{SourceMap, Span};

use super::body::{
    analyse_body_assuming, body_signature, BodyAnalysis, Called, InvalidUse, KillKind, Signature,
};
use super::narrow::{Narrower, NarrowerKills};
use super::{canonical_place, export_steps, minimal, ties, Mismatch, Place, Step};

/// A use of what was got from a view struct with a `drop`, `lender`, which `killed` ended
/// (spec §6.7, D-0226).
fn got_from_ended(body: &Body, u: &InvalidUse, lender: &str, killed: &str) -> Diagnostic {
    let returned = u.killed.kind == KillKind::Drop && u.killed.span == u.span;
    // A body is checked once for every `T` it will be given, which may be one.
    let which = match u.tie.local {
        l if l.index() < body.locals.len() => match body.local(l).ty.peeled_refs() {
            Ty::Param(p) => format!("`{}` may be a `view struct` with a `drop`, which", p.name),
            _ => "a `view struct` with a `drop`".to_owned(),
        },
        _ => "a `view struct` with a `drop`".to_owned(),
    };
    if returned {
        // Written as an `in`, it is asked of each call instead.
        let unless = match u.tie.local {
            l if l.index() < body.locals.len()
                && body.params.contains(&l)
                && matches!(body.local(l).ty, Ty::Param(_)) =>
            {
                format!("; `in {lender}@*` on the result says that no such struct is given here")
            }
            _ => String::new(),
        };
        return Diagnostic::error(
            codes::USE_AFTER_KILL,
            format!("this hands on what was got from `{lender}`, which ends here"),
        )
        .at(body.file, u.span, format!("`{lender}` gave it, and takes it back in its `drop`"))
        .with_help(format!(
            "{which} gives back what it lends when it ends, although the memory is still \
             there: return `{lender}` itself, copy out what is needed, or take \
             it by `&` or `&mut`, so that it outlives the call{unless} (spec §6.7)"
        ));
    }
    let label = if u.next_pass {
        format!("the loop's next pass uses what was got from `{lender}`")
    } else if u.by_drop {
        format!("got from `{lender}`, and its `drop` may use it when this is dropped")
    } else {
        format!("got from `{lender}`")
    };
    let how = match u.killed.kind {
        KillKind::Call => format!("this call ends `{killed}`"),
        KillKind::Assign => format!("`{killed}` is written over here, which drops it"),
        KillKind::Move => format!("`{killed}` is moved here"),
        KillKind::Free => format!("what `{killed}` points at is freed here"),
        KillKind::Drop => format!("`{killed}` ends here"),
    };
    // One a call made and nothing named ends with its statement.
    let longer = if lender.ends_with(')') {
        format!("give it a name first, `let owned = {lender}`, so that it lives on")
    } else {
        format!("use this while `{lender}` lasts, make `{lender}` live longer")
    };
    Diagnostic::error(
        codes::USE_AFTER_KILL,
        format!("used after `{lender}`, which it was got from, ended"),
    )
    .at(body.file, u.span, label)
    .with_secondary(body.file, u.killed.span, how)
    .with_help(format!(
        "{which} gives back what it lends when it ends, as a guard does its lock, although the \
         memory is still there: {longer}, or copy out what is needed (spec §6.7)"
    ))
}

/// A use of what is in an `Rc`'s value, after the block of the `if let` or `or` that took a strong
/// `Rc` of its own to reach it (spec §14.5, T-1323).
fn got_from_an_rc(body: &Body, u: &InvalidUse, rc: &str) -> Diagnostic {
    let label = if u.next_pass {
        "the loop's next pass uses it, which nothing holds any more"
    } else if u.by_drop {
        "its `drop` may use what nothing holds any more"
    } else if u.killed.kind == KillKind::Drop && u.killed.span == u.span {
        "handed on from here, where nothing holds the value any more"
    } else {
        "nothing holds the value any more"
    };
    Diagnostic::error(
        codes::USE_AFTER_KILL,
        format!("used after the `{rc}` that kept it alive ended"),
    )
    .at(body.file, u.span, label)
    .with_secondary(
        body.file,
        body.local(u.tie.local).span,
        format!("reaching the value here takes a strong `{rc}`, held until the block ends"),
    )
    .with_help(
        "`if let` and `or` hold an `Rc`'s value only while their block runs, and after it any `Rc` \
         of it may go: use this inside that block, take the `or` in the block that uses it, or \
         copy out what is needed (spec §14.5)",
    )
}

/// Report what [`super::analyse_body`] found in `body`. `map` is only for laying out the
/// tie a fix declares, and `hir` only for what a help says of a function `body` calls: the
/// findings themselves come from `body` and signatures alone.
pub fn report(
    hir: &Hir,
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    map: &SourceMap,
    a: &BodyAnalysis,
    diags: &mut Diagnostics,
) {
    let file = body.file;
    let show = |p: &Place| render(table, res, body, p);
    // A place rooted at an `Rc` guard stands for every value an `Rc` of that type holds.
    let rc_sym = res.lookup(res.prelude, "Rc");
    let shared = |p: &Place| {
        let ty = super::local_ty(body, table, p.local);
        let rc = matches!(ty, Ty::Named { sym, .. } if Some(sym) == rc_sym);
        (rc && super::is_guard(body, p.local)).then(|| {
            let rc = dz_check::type_name_in_file(res, file, &body.local(p.local).ty);
            shared_note(&rc)
        })
    };
    let start = diags.iter().count();
    // `std`'s bodies are trusted, as §1.1 lists them. The one place the check cannot follow
    // there is `SliceIterMut::part`, which builds its result from an `unsafe` slice (T-0275).
    let in_std = map.try_get(file).is_some_and(|f| f.path().starts_with("<std>"));
    // A shape already refused for what it is, `return String::from(x).as_str()` by DZ0407,
    // is not refused again for being one the check cannot follow: one error a place.
    let refused: Vec<Span> = diags
        .iter()
        .filter(|d| matches!(d.severity, dz_diag::Severity::Error))
        .filter_map(|d| d.primary_span())
        .filter(|(f, _)| *f == file)
        .map(|(_, s)| s)
        .collect();
    let overlaps = |s: Span| refused.iter().any(|r| r.start < s.end && s.start < r.end);
    for i in a.unfollowed.iter().filter(|i| !in_std && !overlaps(i.span)) {
        // A C library's handle handed through the program's own functions: what the call
        // does to it is the library's business, which a binding says once (T-0678).
        let help = if i.reason == super::body::RAW_POINTER_KILLED {
            "a raw pointer says nothing of what it points at, so the check cannot tell what \
             this call ends; keep a C library's handle in a struct that owns it (an `own ^T` \
             field, freed in its `drop`), call C from its methods, and pass the struct by \
             `&mut` instead (spec §15.2); or put the call in `unsafe { … }` if you vouch \
             for it"
        } else if i.reason == super::body::SEVERAL_HOMES {
            "`@home` is where what a parameter owns is kept, and a result is in one of them: a view \
             that may be any of several parameters is `in (a, b)`, with no `@home` (spec §6.7)"
        } else {
            "safe code is checked so that no view outlives what it points into, and this \
             is a shape the check does not model yet, so it could hide a use of freed \
             memory; keep the value itself, or the owner and an index into it, in place of the \
             view, or put it in `unsafe { … }` if you vouch for it (spec §6.7)"
        };
        diags.push(
            Diagnostic::error(
                codes::UNFOLLOWED,
                format!("the ownership check cannot follow this: {}", i.reason),
            )
            .at(file, i.span, "not followed")
            .with_help(help),
        );
    }
    for k in &a.aliased_kills {
        let killed = show(&k.killed);
        let (through, other) = (&k.through, &k.other);
        if k.by_handle {
            let place = match (other.as_str(), k.other_span) {
                ("self", _) | (_, None) => k.span,
                (_, Some(at)) => at,
            };
            // Nothing of a static is in an `Rc`: C writes this one, or it may be a C global.
            let in_rc = k.killed.steps.first() == Some(&super::Step::Storage);
            if !in_rc {
                diags.push(
                    Diagnostic::error(
                        codes::ALIASED_KILL,
                        format!("this call runs C that may write `{killed}`, and `{other}` points into it"),
                    )
                    .at(file, place, format!("`{other}` points into `{killed}`"))
                    .with_help(format!(
                        "C may write any of its globals, and then what `{other}` points at may not be \
                         there: give it a copy of what it reads, or make the call after (spec §15.2)"
                    )),
                );
                continue;
            }
            // A parameter of a function value has no name.
            let other = match other.as_str() {
                super::body::NO_NAME => "what it is given".to_owned(),
                name => format!("`{name}`"),
            };
            let mut d = Diagnostic::error(
                codes::ALIASED_KILL,
                format!(
                    "this call frees `{killed}` through another handle to it, and {other} points \
                     there"
                ),
            )
            .at(file, place, format!("{other} points into `{killed}`, or holds it"));
            if place != k.span {
                d = d.with_secondary(file, k.span, format!("this call frees `{killed}`"));
            }
            let by_value = body.exprs.iter().any(|e| {
                e.span == k.span
                    && matches!(
                        &e.kind,
                        dz_hir::ExprKind::Call { callee: dz_hir::Callee::Value(_), .. }
                    )
            });
            let who = match by_value {
                // This body cannot tell which it was given (T-1368).
                true => {
                    "the function called may be any that the program makes into a value of this \
                         type, a closure or a `fn`, and one of them"
                }
                false => "the function, or one it calls,",
            };
            diags.push(d.with_help(format!(
                "{who} opens an `Rc` or a `Weak` that may be to the same value and frees part of it, \
                 and inside it {other} would then point at freed memory: give it a copy, `.clone()`, \
                 of what it reads, or do the freeing after the call (spec §14.5, D-0185)"
            )));
            continue;
        }
        let mut d = Diagnostic::error(
            codes::ALIASED_KILL,
            format!("this call kills `{killed}` through `{through}`, and `{other}` reaches it"),
        );
        d = match k.other_span {
            Some(at) => d.at(file, at, format!("`{other}` reaches `{killed}`")).with_secondary(
                file,
                k.span,
                format!("this call kills `{killed}`"),
            ),
            None => {
                d.at(file, k.span, format!("`{other}` reaches `{killed}`, which this call kills"))
            }
        };
        diags.push(d.with_help(format!(
            "the function is checked once, for every caller, with `{through}` and `{other}` \
             taken as separate, so inside it `{other}` would point at freed memory: pass \
             something `{through}` does not own, or a copy of it (spec §6.7)"
        )));
    }
    let mut tried: Vec<(Called, Option<NarrowerIn>)> = Vec::new();
    // The call that killed says more than its body kills, and what its body kills leaves
    // this use alone: the narrower clause is the cure, and one a reader of `kills self`
    // cannot see from here (D-0142). Tried once for each function called.
    let mut narrower: Option<Narrower> = None;
    let mut tried_kills: Vec<(Called, Option<NarrowerKills>)> = Vec::new();
    let mut narrower_kills = |u: &super::InvalidUse| -> Option<(String, Fix)> {
        if u.killed.kind != KillKind::Call {
            return None;
        }
        // Every body is listed for it, so it is made at the first use that asks.
        let narrower = narrower.get_or_insert_with(|| Narrower::new(hir, table, res, map));
        let who = narrower.called_at(body, u.killed.span)?;
        if !tried_kills.iter().any(|(w, _)| *w == who) {
            let found = narrower.offer(body, &who);
            tried_kills.push((who.clone(), found));
        }
        let (_, found) = tried_kills.iter().find(|(w, _)| *w == who)?;
        let n = found.as_ref().filter(|n| !n.still.contains(&u.span))?;
        let (name, written) = (&n.name, &n.written);
        let narrow = match &n.clause {
            Some(c) => format!("write `{c}`"),
            None => "write no `kills` clause".to_owned(),
        };
        let (too, title) = match n.others {
            0 => (String::new(), format!("{narrow} on `{name}`")),
            1 => (
                ", and what its body kills on the function it calls that says more than it \
                 kills too"
                    .to_owned(),
                format!("write what their bodies kill on `{name}` and the function it calls"),
            ),
            others => (
                format!(
                    ", and what their bodies kill on the {others} functions it calls that say \
                     more than they kill too"
                ),
                format!("write what their bodies kill on `{name}` and {others} functions it calls"),
            ),
        };
        let help = format!(
            "`{name}` says `{written}`, which is the most it may kill, and its body kills \
             less, leaving this memory alone: {narrow} on `{name}`{too}, or keep no reference \
             across the call (spec §6.7)"
        );
        let fix = Fix { title, edits: n.edits.clone(), certain: false, revises_fix: true };
        Some((help, fix))
    };
    let narrowed = |d: Diagnostic, found: Option<(String, Fix)>, otherwise: &str| match found {
        Some((help, fix)) => {
            let mut d = d.with_help(help);
            d.fix = Some(fix);
            d
        }
        None => d.with_help(otherwise),
    };
    let made = |u: &InvalidUse| body.made.iter().any(|(_, l)| *l == u.killed.place.local);
    // DZ0407 refused keeping a view of a temporary where it was kept, so its uses are not refused
    // again.
    let uses: Vec<&InvalidUse> = a
        .invalid_uses
        .iter()
        .filter(|u| !(made(u) && refused.contains(&body.local(u.killed.place.local).span)))
        .collect();
    for u in uses.iter().copied() {
        let tie = show(&u.tie);
        let killed = show(&u.killed.place);
        // A `return` of a view into something the function owns, which dies as it returns.
        if made(u) && u.killed.span == u.span {
            let d = Diagnostic::error(
                codes::USE_AFTER_KILL,
                format!("this hands on a view into `{killed}`, which ends with it"),
            )
            .at(file, u.span, format!("points into `{tie}`, gone once this is done"));
            diags.push(d.with_help(
                "what a branch, an `or` or a block makes ends with it, before what is around it \
                 reads the value: bind it to a `let` outside, and take the view from that \
                 (spec §6.5)",
            ));
            continue;
        }
        if !u.guard && u.killed.span == u.span && u.killed.kind == KillKind::Drop {
            diags.push(
                Diagnostic::error(
                    codes::USE_AFTER_KILL,
                    format!(
                        "this returns a view into `{killed}`, which dies as the function returns"
                    ),
                )
                .at(file, u.span, format!("points into `{tie}`"))
                .with_help(format!(
                    "`{killed}` is this function's own, a local or a parameter taken by value: \
                     return something owned (a `String` rather than a `str`), or take it by \
                     reference so what is returned outlives the call (spec §6.7)"
                )),
            );
            continue;
        }
        // Still where it was, but given back: the view struct it was got from has a `drop`.
        if u.guard {
            let held = body.locals.get(u.tie.local.index()).map(|l| &l.ty);
            let rc = held.filter(|_| u.tie.steps.is_empty() && super::is_guard(body, u.tie.local));
            diags.push(match rc {
                Some(ty @ Ty::Named { sym, .. }) if Some(*sym) == rc_sym => {
                    got_from_an_rc(body, u, &dz_check::type_name_in_file(res, file, ty))
                }
                _ => got_from_ended(body, u, &tie, &killed),
            });
            continue;
        }
        let how = match u.killed.kind {
            KillKind::Call => "this call kills",
            KillKind::Assign => "this write kills",
            KillKind::Move => "this move kills",
            KillKind::Free => "this call frees",
            KillKind::Drop => "this drop kills",
        };
        // The loop itself, going on over what its body moved: no use is written there.
        if u.next_pass {
            let d = Diagnostic::error(
                codes::USE_AFTER_KILL,
                format!("the loop goes on over memory its body killed: `{tie}`"),
            )
            .at(file, u.span, format!("the next pass reads `{tie}`"))
            .with_secondary(file, u.killed.span, format!("{how} `{killed}`"));
            diags.push(narrowed(
                d,
                narrower_kills(u),
                "a loop walks its container's memory, so moving that memory ends the \
                 loop: `break` right after the call, or collect what to do and do it \
                 once the loop is over (spec §6.7)",
            ));
            continue;
        }
        // A value dropped where no line shows a use: its `drop` may read its views.
        if u.by_drop {
            let d = Diagnostic::error(
                codes::USE_AFTER_KILL,
                format!("dropped after the memory its views point into was killed: `{tie}`"),
            )
            .at(file, u.span, format!("its `drop` may read `{tie}` when this value is dropped"))
            .with_secondary(file, u.killed.span, format!("{how} `{killed}`"));
            diags.push(narrowed(
                d,
                narrower_kills(u),
                "a value whose type has a `drop` uses its views when it is dropped, at the \
                 end of its scope or when it is assigned over: end it before the kill, in \
                 a block of its own or by moving it out, or make it after (spec §6.7)",
            ));
            continue;
        }
        let d = Diagnostic::error(
            codes::USE_AFTER_KILL,
            format!("used after the memory it points into was killed: `{tie}`"),
        )
        .at(file, u.span, format!("points into `{tie}`"))
        .with_secondary(file, u.killed.span, format!("{how} `{killed}`"));
        // Tied to all of `tie` only because the function it came from says no `in`: where
        // an `in` there would mend this use, that is the cure, and the one a reader of
        // "points into `world`" would not think of (T-0308). Tried once for each function.
        let narrower = u.unsaid.as_ref().and_then(|unsaid| {
            if !tried.iter().any(|(who, _)| who == unsaid) {
                tried.push((unsaid.clone(), narrower_in(hir, table, res, map, body, unsaid)));
            }
            let (_, found) = tried.iter().find(|(who, _)| who == unsaid)?;
            found.as_ref().filter(|n| !n.still.contains(&u.span))
        });
        diags.push(match narrower {
            Some(n) => {
                let (name, clause) = (&n.name, &n.clause);
                let d = d.with_help(format!(
                    "`{name}` says no `in`, so its result is tied to all of `{tie}`, and a \
                     kill of any part of it ends the result. Its body returns a view of less, \
                     which this kill does not end: write `{clause}` after its result's type, \
                     or use this before the kill (spec §6.7)"
                ));
                match &n.edit {
                    Some(edit) => d.with_suggestion(
                        format!("write `{clause}` on `{name}`"),
                        vec![edit.clone()],
                    ),
                    None => d,
                }
            }
            // A kill through a parameter ending a view of a static: the parameter may be
            // that static's memory, which a caller can pass and nothing here shows (T-0469).
            None if super::static_of(u.tie.local).is_some()
                && super::static_of(u.killed.place.local).is_none() =>
            {
                let param = show(&Place::local(u.killed.place.local));
                let stat = show(&Place::local(u.tie.local));
                d.with_help(format!(
                    "a caller may give `{param}` memory of `{stat}`, and this function is \
                     checked once for every caller, so a kill through `{param}` ends its \
                     references into `{stat}`: get this again after the kill, or take it from \
                     `{stat}` as a parameter, which the caller keeps apart (spec §6.7)"
                ))
            }
            // A value of the statement that made it, which is over (spec §6.5).
            None if made(u) => d.with_help(
                "a value used where it is made lasts to the end of its statement, or of its block \
                 when it has no drop, and every view into it ends with it: bind it first so it lives on, `let owned = …`, and take the view from \
                 `owned` (spec §6.5)",
            ),
            None => narrowed(
                d,
                narrower_kills(u),
                "a call, write, move or drop that can move or free memory ends every \
                 reference into it: use this before that happens, or get it again after \
                 (spec §6.7)",
            ),
        });
    }
    // One diagnostic each, in order: the aliased kills, then the uses.
    let places = a.aliased_kills.iter().map(|k| &k.killed).chain(uses.iter().map(|u| &u.tie));
    for (d, place) in diags.iter_mut().skip(start).zip(places) {
        if let Some(note) = shared(place) {
            d.notes.push(format!("note: {note}"));
        }
    }
    for c in &a.parallel_conflicts {
        let writer = call_name(body, res, c.writer);
        let other = call_name(body, res, c.other);
        if let Some(rc) = &c.shared {
            // Said at the whole call: its body writes through a handle, one it was given or one
            // it reaches itself, which the walk does not tell apart (T-0544, T-0591).
            let itself = body.expr(c.writer).span == c.writer_at;
            diags.push(parallel_handle_conflict(file, res, c, rc, &writer, &other, itself));
            continue;
        }
        let place = c.place.as_ref().map(show);
        // Every argument is evaluated before any call starts, so a value moved into one call
        // is gone before the other runs.
        let writes = if c.writer_moves { "is given" } else { "writes" };
        let (message, label) = match (&place, c.other_writes) {
            (Some(p), true) if !c.writer_moves => (
                format!("`{writer}` and `{other}` both write `{p}`, and they run at the same time"),
                format!("`{other}` writes `{p}`"),
            ),
            (Some(p), _) if c.writer_moves => (
                format!("`{writer}` is given `{p}`, which `{other}` reaches at the same time"),
                format!("`{other}` reaches `{p}`"),
            ),
            (Some(p), _) => (
                format!("`{writer}` writes `{p}`, which `{other}` reads at the same time"),
                format!("`{other}` reads `{p}`"),
            ),
            (None, _) => (
                format!(
                    "`{writer}` writes through a reference this check cannot follow, while \
                     `{other}` runs"
                ),
                format!("`{other}` may reach what `{writer}` writes"),
            ),
        };
        let wrote = match &place {
            Some(p) => format!("`{writer}` {writes} `{p}`"),
            None => format!("`{writer}` writes through this"),
        };
        let d = Diagnostic::error(codes::PARALLEL_CONFLICT, message)
            .at(file, c.other_at, label)
            .with_secondary(file, c.writer_at, wrote)
            .with_help(
                "the calls in `parallel` run at the same time, so a place one of them writes \
                 is touched by no other: give each call memory of its own, or call these two \
                 one after the other (spec §22.3)",
            );
        // The two may write fields of their own, which a call would say and a closure does not.
        let is_whole = |p: &Place| {
            p.steps.is_empty()
                && matches!(body.local(p.local).ty.peeled_refs(), dz_hir::ty::Ty::Named { .. })
        };
        let of_closures = c.other_writes
            && c.place.as_ref().is_some_and(is_whole)
            && (is_closure(body, c.writer) || is_closure(body, c.other));
        diags.push(if of_closures { d.with_note(CLOSURES_TOGETHER) } else { d });
    }
    for (sym, at, through) in &a.thread_locals_lent {
        let name = &res.symbol(*sym).name;
        let mut d = Diagnostic::error(
            codes::THREAD_LOCAL_LENT,
            format!(
                "a reference into the `#[thread_local]` static `{name}` goes to another thread"
            ),
        )
        .at(file, *at, format!("points at this thread's `{name}`"));
        if let Some((file, at)) = through {
            d = d.with_secondary(*file, *at, "given to another thread here");
        }
        diags.push(d.with_help(format!(
            "each thread that names `{name}` has its own, and this reference is to the one of \
                 the thread it was taken on, which may write it at the same time: copy the value \
                 into a local first and lend that, or name `{name}` in the code that runs there, \
                 for that thread's own (spec §7.7, §22.3)"
        )));
    }
    for r in &a.pass_handle_reads {
        let rc = dz_check::type_name_in_file(res, file, &r.rc);
        let mut d = Diagnostic::error(
            codes::PARALLEL_LOOP_READS_WRITTEN,
            format!(
                "a pass of `parallel for` reads an `{rc}`, whose value may hold what the passes \
                 write"
            ),
        )
        .at(file, r.read, format!("this `{rc}` may hold the elements another pass writes"))
        .with_secondary(file, r.subject, format!("the passes write elements in an `{rc}`'s value"))
        .with_help(
            "the passes run at the same time, each writing its own element, so none may read \
             another's; read what the passes need out of the `Rc` before the loop (spec §22.3, \
             §22.4)",
        );
        d.notes.push(format!("note: {}", shared_note(&rc)));
        diags.push(d);
    }
    for w in &a.pass_handle_writes {
        let name = w.rc.as_ref().map(|rc| dz_check::type_name_in_file(res, file, rc));
        let rc = match &name {
            Some(n) => format!("an `{n}`"),
            None => "an `Rc`".to_owned(),
        };
        let label = if w.call {
            format!("this call writes the value of {rc}")
        } else {
            format!("this writes the value of {rc}")
        };
        let mut d = Diagnostic::error(
            codes::PARALLEL_LOOP_WRITES,
            format!("every pass of `parallel for` may write the value of {rc}"),
        )
        .at(file, w.at, label)
        .with_secondary(file, w.subject, "the passes run at the same time")
        .with_help(
            "two passes may write one value through two handles at once: write it before or \
             after the loop, keep what each pass writes in its own element, reached by an index \
             into a list the element holds rather than through an `Rc`, or put it behind a \
             `Mutex` in the value (spec §22.3, §22.4)",
        );
        d.notes.push(format!("note: {}", shared_note(name.as_deref().unwrap_or("Rc"))));
        diags.push(d);
    }
    for r in &a.pass_alias_reads {
        let local = &r.local;
        let d = Diagnostic::error(
            codes::PARALLEL_LOOP_READS_WRITTEN,
            format!(
                "a pass of `parallel for` reads `{local}`, which reaches what the passes write"
            ),
        )
        .at(file, r.read, format!("`{local}` reaches the elements another pass writes"))
        .with_secondary(file, r.subject, "the passes write the elements of this")
        .with_help(
            "the passes run at the same time, each writing its own element, so none may read \
             another's, under any name: read what the passes need before the loop (spec §22.3)",
        );
        diags.push(d);
    }
    for c in &a.lent_aliases {
        let (callee, lent, other) = (&c.callee, &c.lent, &c.other);
        let at = c.other_at.or(c.lent_at).unwrap_or(c.span);
        let mut d = Diagnostic::error(
            codes::LENT_ARGUMENT_REACHED,
            format!("`{callee}` lends `{lent}` to another thread, and `{other}` reaches it too"),
        )
        .at(file, at, format!("`{other}` reaches what `{lent}` is given"));
        if let Some(lent_at) = c.lent_at.filter(|l| *l != at) {
            d = d.with_secondary(
                file,
                lent_at,
                format!("another thread writes what `{lent}` reaches"),
            );
        }
        d = d.with_help(
            "a function that `lends` a parameter has another thread write what it reaches while \
             the function runs, and it is checked once, for every caller, with its parameters \
             taken as separate: give it something no other argument reaches, or a copy \
             (spec §22.3, §22.12)",
        );
        if let Some(rc) = &c.shared {
            let rc = dz_check::type_name_in_file(res, file, rc);
            d.notes.push(format!("note: {}", shared_note(&rc)));
        }
        diags.push(d);
    }
    report_lends(body, table, res, a, diags);
    // Wrapping the code in `unsafe` vouches for it, which only its author can: offered,
    // never applied by `dz fix`.
    let vouch = |at: &Span| {
        vec![
            Edit { file, span: Span { start: at.start, end: at.start }, text: "unsafe { ".into() },
            Edit { file, span: Span { start: at.end, end: at.end }, text: " }".into() },
        ]
    };
    for (span, whole) in &a.untied_conversions {
        diags.push(
            Diagnostic::error(
                codes::UNTIED_POINTER_CONVERTED,
                "this pointer has no tie, so it cannot become a reference here",
            )
            .at(file, *span, "untied: nothing says what it points into")
            .with_suggestion("vouch for it in `unsafe`", vouch(whole))
            .with_help(
                "a pointer parameter, a pointer field with no tie, a cast or C's pointer may \
                 point at memory already gone, which nothing here can check; write the \
                 conversion in `unsafe { … }` to vouch for it, or get the pointer from a call \
                 that says where it points with `in` (spec §5.2, §6.7)",
            ),
        );
    }
    for span in &a.untied_references {
        diags.push(
            Diagnostic::error(
                codes::UNTIED_POINTER_CONVERTED,
                "this reference is into a pointer C was given, so nothing says how long it lives",
            )
            .at(file, *span, "a reference into what a pointer argument points at")
            .with_suggestion("vouch for it in `unsafe`", vouch(span))
            .with_help(
                "a C or C++ function returning a reference into a pointer it takes says \
                 nothing of how long that lives: a handle may be freed while the reference is \
                 held. Write the call in `unsafe { … }` to vouch for it (spec §15.2)",
            ),
        );
    }
    for (local, returned, span) in &a.given_away {
        let name = &body.local(*local).name;
        diags.push(
            Diagnostic::error(
                codes::USE_AFTER_MOVE,
                format!("`{name}` was returned, and this `defer` would change what the caller got"),
            )
            .at(file, *span, "a `defer` runs after the `return` has handed the value over")
            .with_secondary(file, *returned, "returned here")
            .with_help(
                "a local a function returns moves to the caller (spec §6.4); a `defer` may still \
                 read it, but not move it, replace it or change the memory it owns: do that before \
                 the `return`, or return a copy, `.clone()`",
            ),
        );
    }
    for (span, given) in &a.guards_handed {
        let given = dz_check::type_name(res, given);
        diags.push(
            Diagnostic::error(
                codes::USE_AFTER_KILL,
                format!("this takes a `{given}` {}", super::body::GUARD_HANDED),
            )
            .at(file, *span, format!("the `{given}` ends before the result is used"))
            .with_help(
                "a `view struct` with a `drop` gives back what it lends when it ends, although the \
                 memory is still there, and this function's `in` says its result is used after: \
                 lend it, to a function that takes a `&` or a `&mut` (spec §6.7)",
            ),
        );
    }
    for (span, value) in &a.untied_returns {
        diags.push(
            Diagnostic::error(
                codes::UNTIED_POINTER_RETURNED,
                "this returns a pointer with no tie as if it had one",
            )
            .at(file, *span, "nothing says what this points into")
            .with_suggestion("vouch for it in `unsafe`", vouch(value))
            .with_help(
                "a caller trusts the result's tie, and would turn it into a reference safely; \
                 return it from `unsafe { … }` to vouch for it, or return what the signature's \
                 `in` names (spec §6.7)",
            ),
        );
    }
    // A function that fills a view struct's ties with `into` and writes no `in` is in those
    // arguments, and is told so in the words it wrote (D-0155 point 5).
    let filled = (!a.invalid_returns.is_empty())
        .then(|| body_signature(body, table, res))
        .flatten()
        .is_some_and(|s| s.sig.params.iter().any(|p| p.into.is_some()));
    for r in &a.invalid_returns {
        let actual = show(&r.actual);
        // As the signature wrote it, `@*` included (T-0728).
        let written = |i: usize, e: &Place| {
            let star = if r.expected_anywhere.get(i) == Some(&true) { "@*" } else { "" };
            format!("{}{star}", show(e))
        };
        let expected = match r.expected.as_slice() {
            [one] => written(0, one),
            many => format!(
                "({})",
                many.iter().enumerate().map(|(i, e)| written(i, e)).collect::<Vec<_>>().join(", ")
            ),
        };
        // A path to one type's part is spelt as the memory it is in, so where the type is
        // what is wrong, the message has to say so.
        let part = r.expected.iter().any(|e| e.local == r.actual.local && e.names_a_part());
        // Anywhere under a place the signature names, into what it owns, where `in` names
        // only the place's own bytes: `Once::get` of a static, `-> &T in self`, is a `&T`
        // anywhere in it. The words are `@*`, which the message has to give, since the two
        // places print alike (T-0635). So does one inside a tuple, `h.t.0@text`, which no
        // path can go into: it prints as `h.t` (T-0942).
        let under = r.expected.iter().find(|e| {
            e.covers(&r.actual) && !e.names_a_part() && (r.anywhere || show(e) == actual)
        });
        // A view taken by value, `p: &[]T`, whose place is this function's own (T-1140).
        let copied = r.actual.steps.is_empty()
            && r.expected.contains(&r.actual)
            && super::static_of(r.actual.local).is_none()
            && {
                let l = body.local(r.actual.local);
                l.name != "self" && !matches!(l.ty, Ty::Ref { .. }) && table.placed_as_view(&l.ty)
            };
        let is_view_struct = |e: &Place| {
            e.steps.is_empty()
                && matches!(body.local(e.local).ty.peeled(), Ty::Named { sym, .. } if table.is_view_struct(*sym))
        };
        let (message, help) = if copied {
            (
                format!("this refers to `{actual}` itself, which goes as the function returns"),
                format!(
                    "`{actual}` is a view taken by value, and `in {actual}` is in what it views: \
                     take it by reference, `{actual}: &…`, to hand on a reference to it, or \
                     return the view (spec §6.7)"
                ),
            )
        } else if let Some(e) = under {
            let e = show(e);
            (
                format!(
                    "this may point anywhere under `{actual}`, into what it owns, and `in {e}` \
                     names only its own bytes"
                ),
                format!(
                    "a call's result of another type than the place it is `in` may be anywhere \
                     under it: write `in {e}@*` to say the result is anywhere under `{e}` \
                     (spec §6.7)"
                ),
            )
        } else if part {
            (
                format!(
                    "this is not shown to be in the type's part the signature names in `{expected}`"
                ),
                "the signature's `in` names one type's part, which callers keep apart from \
                 every other's: return memory of that type's part itself, as `get<T>` gives \
                 for `self@[T]` (spec §22.8)"
                    .to_owned(),
            )
        } else if filled {
            (
                format!("this points into `{actual}`, which no `into` fills"),
                "the struct this returns is tied to the arguments written `into @t`, and to \
                 nothing else, and a caller would let this die while it lives. Write `into \
                 @t` on the parameter it views, or build it from one that says so (spec §6.7)"
                    .to_owned(),
            )
        } else {
            (
                format!("this points into `{actual}`, and the signature says `in {expected}`"),
                match r.expected.iter().find(|e| {
                    e.local == r.actual.local
                        && !e.names_a_part()
                        && r.actual.steps.starts_with(&e.steps)
                }) {
                    // A view struct's own, which `in` the whole of it is not (T-1656).
                    Some(e) if is_view_struct(e) => format!(
                        "`{0}` is a view struct, and `in {0}` or `in {0}@*` is in what it views, \
                         which a caller keeps when the struct is gone: name what it owns, \
                         `in {actual}` (spec §6.7)",
                        show(e)
                    ),
                    // What a call of the same function gives back, further down (T-1400).
                    Some(e) => format!(
                        "a returned reference must point where its signature's `in` says, since \
                         that is what a caller trusts it to survive: write `in {}@*` to say that \
                         it is anywhere under `{}` (spec §6.7)",
                        show(e),
                        show(e)
                    ),
                    None => "a returned reference must point where its signature's `in` says, \
                             since that is what a caller trusts it to survive (spec §6.7)"
                        .to_owned(),
                },
            )
        };
        diags.push(
            Diagnostic::error(codes::RETURN_OUTSIDE_TIE, message)
                .at(file, r.span, format!("points into `{actual}`"))
                .with_help(help),
        );
    }
    report_kept(body, table, res, a, diags);
    // A view handed to a list of views the body was lent: the caller's list views it from
    // then on, which the caller learns only from `sends` (T-0313).
    for (from, to, at) in &a.view_escapes {
        let (f, t) = (&body.local(*from).name, &body.local(*to).name);
        if super::is_guard(body, *from) {
            diags.push(
                Diagnostic::error(
                    codes::USE_AFTER_KILL,
                    format!("`{t}` is handed a view of what is reached here, which may go once this block ends"),
                )
                .at(file, *at, format!("`{t}` views it from here, and the caller keeps it"))
                .with_secondary(file, body.local(*from).span, "reached here")
                .with_help(
                    "`if let` and `or` hold an `Rc`'s value only while their block runs, and after it \
                     any `Rc` of it may go: hand on a copy, or the `Rc` itself (spec §14.5)",
                ),
            );
            continue;
        }
        diags.push(
            Diagnostic::error(
                codes::USE_AFTER_KILL,
                format!("`{t}` is handed a view of `{f}`, which dies as the function returns"),
            )
            .at(file, *at, format!("`{t}` views `{f}` from here, and the caller keeps it"))
            .with_help(format!(
                "a container the caller lent outlives this call, and `{f}` does not: hand it a \
                 view of something the caller passed in, and say so with `sends` (T-0313)"
            )),
        );
    }
    if !a.view_sends.is_empty() {
        if let Some(signature) = body_signature(body, table, res) {
            for (from, to, at) in &a.view_sends {
                let t = &body.local(*to).name;
                if let Some(sym) = super::static_of(*from) {
                    report_static_sent(body, table, res, &signature, (sym, t, *at), diags);
                    continue;
                }
                let f = &body.local(*from).name;
                let declared = signature
                    .sig
                    .sends
                    .iter()
                    .any(|s| s.what.root.name == *f && s.to.root.name == *t);
                if declared {
                    continue;
                }
                // From one of its fields to where another leads.
                let within = from == to;
                let dropped = matches!(body.owner, BodyOwner::Drop(_));
                let (into, label) = if within {
                    (
                        format!("what a `&mut` in `{t}` refers to"),
                        format!("the caller's value views what `{f}` does from here"),
                    )
                } else {
                    (format!("`{t}`"), format!("`{t}` views what `{f}` does from here"))
                };
                let help = match (dropped, within) {
                    (true, _) => "whoever drops the value is told nothing of it, and a `drop` \
                                  takes no `sends`: hand it over in a method that the program \
                                  calls, whose `sends` says so (spec §6.7)"
                        .to_owned(),
                    _ if within && taken_view(body, table, *from) => format!(
                        "`{f}` is a view taken by value, whose fields no `sends` can name: take it \
                         as `&mut`, `{f}: &mut …`, and write `sends {f}.a to {f}.b`, with the \
                         field it is viewed through and the one it goes to (spec §6.7)"
                    ),
                    (_, true) => format!(
                        "a caller's list of views holds what this hands it only if the \
                         signature says so: write `sends {f}.a to {f}.b`, with the field it is \
                         viewed through and the one it goes to (spec §6.7)"
                    ),
                    // A closure takes no clause, so telling it to write one helps nobody (T-1356).
                    _ if matches!(body.owner, BodyOwner::Closure { .. }) => format!(
                        "a closure cannot say what it hands on, so whoever calls it is not told that \
                         `{t}` now views what `{f}` does: write a `fn` that takes `{t}` as a `&mut` \
                         and says `sends {f} to {t}`, or do this where the closure is called (spec \
                         §6.7, §7.8)"
                    ),
                    _ => format!(
                        "a caller's list of views holds what this hands it only if the \
                         signature says so: write `sends {f} to {t}` (T-0313)"
                    ),
                };
                diags.push(
                    Diagnostic::error(
                        codes::SEND_NOT_DECLARED,
                        format!(
                            "`{}` hands what `{f}` views to {into}, and its `sends` clause does \
                             not say so",
                            signature.name
                        ),
                    )
                    .at(file, *at, label)
                    .with_help(help),
                );
            }
        }
    }
    let closure = matches!(body.owner, dz_hir::BodyOwner::Closure { .. });
    if a.in_default && !closure && report_default_kills(body, table, res, a, diags) {
        return;
    }
    if a.mismatches.is_empty() {
        return;
    }
    // A closure has no clause to write: it may kill nothing it captured (spec §7.8).
    if closure {
        let mut default_said = false;
        let captures = &body.params[..body.captures];
        for Mismatch::Missing { actual } in &a.mismatches {
            let place = &a.actual[*actual];
            let root = super::local_ty(body, table, place.local);
            let shown = show(&canonical_place(table, res, &root, place));
            let at = a.kills.iter().find(|k| place.covers(&k.place)).map_or(body.span, |k| k.span);
            // No local of the closure's: a static, which its type may let it kill, and nothing
            // may in a default (T-1235).
            if super::static_of(place.local).is_some() {
                if a.in_default {
                    default_said = default_said || report_default_kills(body, table, res, a, diags);
                    continue;
                }
                diags.push(
                    Diagnostic::error(
                        codes::FN_KILLS_TOO_MUCH,
                        format!("this closure kills `{shown}`, which its type does not allow"),
                    )
                    .at(file, at, format!("kills `{shown}`, a static's"))
                    .with_help(format!(
                        "a call through a closure kills what the `kills` clause of its `view fn` \
                         type says, and its callers rely on that: do this in a function, whose \
                         own clause says it, or pass the closure as a type that does, `view \
                         fn() kills {shown}` (spec §6.7, §7.8)"
                    )),
                );
                continue;
            }
            let name = body.local(place.local).name.clone();
            if !captures.contains(&place.local) {
                // Through its own parameter: the most it may kill is what its type says.
                diags.push(
                    Diagnostic::error(
                        codes::FN_KILLS_TOO_MUCH,
                        format!("this closure kills `{shown}`, which its type does not allow"),
                    )
                    .at(file, at, format!("kills `{shown}` through `{name}`"))
                    .with_help(
                        "a closure kills through its parameters at most what the `kills` clause \
                         of the `view fn` type it is passed as says, since its callers rely on \
                         that: add the path to that type's clause (spec §6.7, §7.8)",
                    ),
                );
                continue;
            }
            diags.push(
                Diagnostic::error(
                    codes::CLOSURE_KILLS_CAPTURE,
                    format!("this closure kills `{shown}`, which it captured"),
                )
                .at(file, at, format!("kills `{shown}`"))
                .with_help(format!(
                    "a closure is a view of what it captures, so it kills none of it: change \
                     `{name}` after the call instead, or pass it to the function that takes \
                     the closure (spec §7.8)"
                )),
            );
        }
        return;
    }
    let Some(signature) = body_signature(body, table, res) else { return };
    let sig = &signature.sig;
    let name = &signature.name;
    let scope = signature.scope(table, res);
    let root = |p: &Place| super::local_ty(body, table, p.local);
    // The clause the body needs: what it kills that a caller can see, each spelt as the
    // ties that name it, and nothing that names no memory. What the clause already says
    // stays, however wide: it is the most the function may kill (D-0135), a promise the fix
    // adds to and never takes back.
    // What is behind a `&mut` in a view struct's field is said by a path through the field alone, so
    // `kills w`, a promise too, neither covers one nor stands for it (T-1308).
    let of = |p: &Place| super::root_ty(body, table, p.local);
    let called =
        |p: &Place| a.kills.iter().any(|k| k.place == *p && k.kind == super::body::KillKind::Call);
    let behind = |p: &Place| super::body::is_behind_a_field(table, &of(p), &p.steps, called(p));
    let says_it = |p: &Place| super::body::says_what_is_behind(table, &of(p), &p.steps);
    let promised: Vec<Place> = a.declared.iter().flat_map(|d| ties(&scope, d, &root(d))).collect();
    let unnamed_behind = |p: &Place| {
        let missing = |Mismatch::Missing { actual }: &Mismatch| a.actual[*actual] == *p;
        behind(p) && a.mismatches.iter().any(missing)
    };
    let (through, needed): (Vec<Place>, Vec<Place>) =
        a.actual.iter().cloned().partition(|p| unnamed_behind(p));
    let through: Vec<Place> = through
        .iter()
        .map(|p| super::body::as_a_clause_says(table, &of(p), p))
        .map(|p| canonical_place(table, res, &root(&p), &p))
        .collect();
    let needed: Vec<Place> = minimal(
        &a.declared
            .iter()
            // A slice owns nothing, so `kills xs` of one names no memory, and would cover the
            // `xs[*]` the body needs and be told as what is missing (T-1342).
            .filter(|d| {
                !matches!(root(d).peeled(), Ty::Slice { .. })
                    || !ties(&scope, d, &root(d)).is_empty()
            })
            .cloned()
            .chain(
                needed
                    .iter()
                    .filter(|p| {
                        let leaves = ties(&scope, p, &root(p));
                        !leaves.is_empty()
                            && !leaves.iter().all(|l| promised.iter().any(|d| d.contains(l)))
                    })
                    .map(|p| canonical_place(table, res, &root(p), p)),
            )
            .collect::<Vec<_>>(),
    );
    // Four paths or more under one parameter are written as the parameter, `kills world`,
    // whether or not they are everything it owns (D-0142): a clause is the most a function
    // may kill, a long one says "most of the world" at length, and every field the type
    // gains would change it, here and in each caller that lists the same paths. Fewer are
    // left as they are: `kills self@items, self[*]` tells a reader what `kills self` does
    // not. A function used as a value keeps its exact clause, since the function type it
    // is stored in may allow no more (`DZ0568`); a caller that needs less than the
    // parameter is offered the narrower clause where its reference dies
    // ([`super::narrow`]). A clause that already lists four paths under it was written
    // that way, by its author or for such a caller, and is added to as it stands.
    let needed: Vec<Place> = {
        let as_value = needed.len() >= COLLAPSE_AT && used_as_value(hir, body);
        let mut out: Vec<Place> = Vec::new();
        for p in &needed {
            let whole = Place { local: p.local, steps: Vec::new() };
            if out.contains(&whole) {
                continue;
            }
            let under = needed.iter().filter(|q| q.local == p.local).count();
            let said = a.declared.iter().filter(|q| q.local == p.local).count();
            if under >= COLLAPSE_AT
                && said < COLLAPSE_AT
                && !as_value
                && !ties(&scope, &whole, &root(&whole)).is_empty()
            {
                out.push(whole);
            } else {
                out.push(p.clone());
            }
        }
        for p in minimal(&through) {
            if !out.iter().any(|q| q.covers(&p) && says_it(q)) {
                out.push(p);
            }
        }
        out
    };
    // What is ended through a view taken by value has no path a clause may start with
    // (`DZ0564`), so it is left out of the one written, and there may be nothing left to write
    // (T-1167).
    let (unnamed, needed): (Vec<Place>, Vec<Place>) =
        needed.into_iter().partition(|p| taken_view(body, table, p.local));
    let nothing_to_write = !unnamed.is_empty()
        && needed.len() == a.declared.len()
        && needed.iter().all(|p| a.declared.contains(p));
    let mut paths: Vec<String> = Vec::new();
    // A path through a field some caller cannot see is not a clause the function may write
    // (§6.7): the type must declare a tie for the field first. `ties` is that tie for each
    // such path, and `tied` the clause naming them, when every one has a tie to declare.
    let mut hidden: Option<String> = None;
    let mut new_ties = NewTies::default();
    let mut tied: Option<Vec<String>> = Some(Vec::new());
    let mut beyond = None;
    // The handler of an event ends all it is lent, and nobody writes so (§3.1).
    let lent =
        |p: &Place| sig.entry_point && p.steps.is_empty() && super::static_of(p.local).is_none();
    for p in needed.iter().filter(|p| !lent(p)) {
        let (path, held) = tie_path_held(table, res, body, p);
        beyond = beyond.or_else(|| beyond_trait(body, table, res, sig, &path));
        let s = dz_ast::dump::tie_path_str(&path);
        let mut named = Some(s.clone());
        if let Err(e) = dz_check::ties::resolve(&scope, &path) {
            if e.code == codes::TIE_PATH_NOT_VISIBLE {
                hidden.get_or_insert(s.clone());
                named = new_ties.add(table, &scope, &path, &held);
            }
        }
        match (&mut tied, named) {
            (Some(t), Some(n)) if !t.contains(&n) => t.push(n),
            (_, Some(_)) => {}
            (_, None) => tied = None,
        }
        if !paths.contains(&s) {
            paths.push(s);
        }
    }
    let clause = if paths.is_empty() { None } else { Some(format!("kills {}", paths.join(", "))) };
    // Where the clause goes: over the one written, or before a `sends` or `lends` written
    // after it, or else before the body's `{`.
    let write = |c: &Option<String>| match (c, sig.kills_span) {
        (Some(c), Some(at)) => {
            Some((format!("write `{c}`"), Edit { file, span: at, text: c.clone() }))
        }
        (Some(c), None) => {
            let at = clause_goes_at(body, &[sig.sends_span, sig.lends_span]);
            Some((
                format!("add `{c}`"),
                Edit { file, span: Span::new(at, at), text: format!("{c} ") },
            ))
        }
        (None, Some(at)) => {
            Some(("remove the clause".to_owned(), Edit { file, span: at, text: String::new() }))
        }
        (None, None) => None,
    };
    let written = write(&clause);
    if written.is_none() && !nothing_to_write {
        return;
    }
    // With a hidden field, the fix declares the tie and writes the clause that names it.
    // The tie's name is the author's choice, so it is only offered; without one to
    // declare, the clause as it stands is offered, and the help says what is missing.
    let declaring = match (&hidden, tied) {
        (Some(_), Some(t)) => new_ties.edits(table, res, map).and_then(|decls| {
            let c = Some(format!("kills {}", t.join(", ")));
            let (_, edit) = write(&c)?;
            let shown: Vec<String> =
                new_ties.decls.iter().map(|d| format!("`{}`", d.text())).collect();
            let title = format!("declare {} and write `{}`", shown.join(", "), c?);
            Some((title, [decls, vec![edit]].concat(), shown))
        }),
        _ => None,
    };
    // A function a macro wrote has every token at the invocation (§12), so its body does
    // not follow its name: the clause belongs in the macro, and no edit here can write it.
    let written_by_macro = body.block(body.root).span.start <= body.span.end;
    let fix = |d: Diagnostic| match (&hidden, &declaring, written_by_macro) {
        (_, _, true) => d.with_note("the function is written by a macro: its clause belongs there"),
        // Written here, the clause would only be the next error, `DZ0573`.
        _ if beyond.is_some() => {
            let of = beyond.as_deref().unwrap_or_default();
            // The help says it for a `drop` and a `reload`.
            if of == "Drop::drop" || of == "Reload::reload" {
                return d;
            }
            d.with_note(format!(
                "a call through the trait relies on `{of}`, whose `kills` does not allow this: \
                 kill less, or widen the clause there first"
            ))
        }
        _ if nothing_to_write => d,
        (None, _, false) => match &written {
            Some((title, edit)) => d.with_fix(title.clone(), vec![edit.clone()]),
            None => d,
        },
        (Some(_), Some((title, edits, _)), false) => {
            d.with_suggestion(title.clone(), edits.clone())
        }
        (Some(_), None, false) => match &written {
            Some((title, edit)) => d.with_suggestion(title.clone(), vec![edit.clone()]),
            None => d,
        },
    };
    let wanted = match (&clause, &hidden, &declaring) {
        (Some(c), None, _) => format!("the body needs `{c}`"),
        (Some(c), Some(h), Some((_, _, shown))) => format!(
            "the body needs `{c}`, but `{h}` goes through a field `{name}`'s callers cannot \
             see; have the type declare a tie for it and name the tie, as in {}",
            shown.join(", ")
        ),
        (Some(c), Some(h), None) => format!(
            "the body needs `{c}`, but `{h}` goes through a field `{name}`'s callers cannot \
             see; have the type declare a tie for it (`tie @name = …`) and name the tie"
        ),
        (None, _, _) => "the body kills nothing a caller can see".to_owned(),
    };
    // One clause was left out, however many ties it should have named, and one edit mends
    // it: so one diagnostic for the kills that share a help, with a label at each place one
    // happens (T-0304). Each is still "an error where it happens" (spec §6.7).
    let mut missing: Vec<(String, Vec<(Span, String)>)> = Vec::new();
    for Mismatch::Missing { actual } in &a.mismatches {
        let place = &a.actual[*actual];
        // The label says this place is killed there, so it goes where the place itself is,
        // `ui.line = …`, before a kill merely under it, `ui.line.clear()`, which comes first
        // in the body and would read as killing more than it does (T-0453).
        let at = (a.kills.iter())
            .find(|k| place.covers(&k.place) && k.place.covers(place))
            .or_else(|| a.kills.iter().find(|k| place.covers(&k.place)))
            .map(|k| k.span);
        let shown = show(&canonical_place(table, res, &root(place), place));
        let help = if taken_view(body, table, place.local) {
            let taken = body.local(place.local).name.clone();
            format!(
                "`{taken}` is a view taken by value: what it views is the caller's, \
                     and no `kills` clause can name what is ended through it. Take it as \
                     `&mut`, `{taken}: &mut …`, and name it in the clause (spec §6.7)"
            )
        } else if super::body::lends_mutable(&super::local_ty(body, table, place.local), table) {
            let lent = body.local(place.local).name.clone();
            format!(
                "`{lent}` is lent to be read, and what the `&mut`s in it refer to is the \
                     caller's: no `kills` clause can name what is ended through it. Take what \
                     is changed as a `&mut` of its own, and name it in the clause (spec §6.7)"
            )
        } else if a.declared.iter().any(|d| d.local == place.local && d.names_a_part()) {
            "the clause names one type's part, and this kill is not shown to be in \
                 that type's: kill that type's part itself, or name every part with a \
                 tie over them all (spec §22.8)"
                .to_owned()
        } else if matches!(body.owner, BodyOwner::Drop(_)) {
            "`Drop::drop` takes no `kills`: whoever drops the value is told nothing of it, so it may \
             end nothing of theirs, a static's memory or what a `&mut` in a field refers to. Do it \
             in a method that the program calls, whose `kills` says so (spec §6.7)"
                .to_owned()
        } else if beyond.as_deref() == Some("Reload::reload") {
            "new code runs `reload` for each value where that is kept, which may be in this static, so \
             it ends nothing a static holds: implement `Reload` for the type of what the static \
             holds, or do it in `on tick` (spec §17.6)"
                .to_owned()
        } else {
            format!(
                "a signature says what a call may kill, so a caller knows which of \
                     its references survive: {wanted} (spec §6.7)"
            )
        };
        let found = (at.unwrap_or(body.span), shown);
        match missing.iter_mut().find(|(h, _)| *h == help) {
            Some((_, kills)) => kills.push(found),
            None => missing.push((help, vec![found])),
        }
    }
    for (help, mut kills) in missing {
        kills.sort_by_key(|(span, _)| span.start);
        // Ties killed at one place share its label.
        let mut places: Vec<(Span, Vec<String>)> = Vec::new();
        for (span, shown) in kills {
            match places.iter_mut().find(|(s, _)| *s == span) {
                Some((_, names)) => names.push(shown),
                None => places.push((span, vec![shown])),
            }
        }
        let label = |names: &[String]| {
            format!(
                "kills {}",
                names.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ")
            )
        };
        let all: Vec<String> = places.iter().flat_map(|(_, names)| names.clone()).collect();
        let mut d = Diagnostic::error(
            codes::KILL_NOT_DECLARED,
            format!(
                "`{name}` kills {}, and its `kills` clause does not say so",
                all.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ")
            ),
        )
        .at(file, places[0].0, label(&places[0].1));
        for (span, names) in &places[1..] {
            d = d.with_label(dz_diag::Label::secondary(file, *span, label(names)));
        }
        diags.push(fix(d.with_help(help)));
    }
}

/// Whether `body` is run where a value is made at its default, by nothing that names it: a
/// field's or a payload's default, a parameter's, or the constructor `let x: T` calls, one that
/// needs no argument (spec §6.2).
pub(crate) fn runs_as_default(body: &Body, table: &TypeTable) -> bool {
    match &body.owner {
        BodyOwner::Ctor { owner, index } => (table.struct_sig(*owner))
            .and_then(|s| s.ctors.get(*index))
            .is_some_and(|c| c.required() == 0),
        owner => dz_check::lift::is_value(owner),
    }
}

/// A default that kills a static (D-0270). `let x: T`, `resize` and a call that leaves an
/// argument out run it where no signature says so, a generic's body among them, so nothing
/// could end the caller's views into the static; a `drop` is refused for the same reason. Says
/// whether it reported one.
fn report_default_kills(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    a: &BodyAnalysis,
    diags: &mut Diagnostics,
) -> bool {
    let of_static = |p: &Place| super::static_of(p.local).is_some();
    let Some(killed) = a.actual.iter().chain(&a.declared).find(|p| of_static(p)) else {
        return false;
    };
    let signature = body_signature(body, table, res);
    let sig = signature.as_ref().map(|s| &s.sig);
    // Where it happens, or the clause that lets it, of a body that does not.
    let at = (a.kills.iter().find(|k| killed.covers(&k.place)).map(|k| k.span))
        .or_else(|| {
            let clauses = sig.map_or(&[][..], |s| &s.kills);
            let root = |p: &&dz_ast::TiePath| {
                p.root.name != "self"
                    && !sig.is_some_and(|s| s.params.iter().any(|q| q.name == p.root.name))
            };
            clauses.iter().find(root).map(|p| p.span)
        })
        .unwrap_or(body.span);
    let shown = canonical_place(table, res, &super::local_ty(body, table, killed.local), killed);
    let shown = render(table, res, body, &shown);
    let what = match &signature {
        Some(s) if matches!(body.owner, BodyOwner::Ctor { .. }) => {
            format!("this constructor makes a `{}` at its default, and", s.name)
        }
        _ => "a default".to_owned(),
    };
    diags.push(
        Diagnostic::error(codes::DEFAULT_KILLS_STATIC, format!("{what} kills `{shown}`"))
            .at(body.file, at, format!("kills `{shown}`, a static's"))
            .with_help(
                "a default runs wherever a value is made or an argument is left out, inside a \
                 generic function too, and no signature says so: a caller could go on reading \
                 what it freed. Do it in a function, or in a constructor that takes an argument, \
                 whose `kills` clause its callers see (spec §6.7)",
            ),
    );
    true
}

/// The trait method `body` implements, `Trait::method`, where its clause does not let the
/// implementation kill `path`: a clause here may say no more than the trait's (spec §6.7,
/// `DZ0573`), so none that names `path` can be written. Parameters pair up by position, as
/// the two may name them differently.
fn beyond_trait(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    sig: &FnSig,
    path: &dz_ast::TiePath,
) -> Option<String> {
    let (imp, name) = match &body.owner {
        BodyOwner::Drop(_) => return Some("Drop::drop".to_owned()),
        BodyOwner::ImplMethod { imp, name } => (&table.impls()[*imp as usize], name),
        _ => return None,
    };
    let of = table.trait_method(&imp.trait_ref, &imp.self_ty, name)?;
    // Which of what it is given a path starts at, `self` first; none for a static.
    let position = |s: &FnSig, root: &str| match root {
        "self" => Some(0),
        _ => s.params.iter().position(|p| p.name == root).map(|i| i + 1),
    };
    let mine = position(sig, &path.root.name);
    // The handler of an event says itself what it ends of a static, and callers see it (§3.1).
    if sig.entry_point && mine.is_none() {
        return None;
    }
    let steps = |p: &dz_ast::TiePath| {
        let shown = dz_ast::dump::tie_path_str(p);
        shown.strip_prefix(p.root.name.as_str()).unwrap_or(&shown).to_owned()
    };
    let allowed = of.kills.iter().any(|p| {
        p.module.is_empty()
            && position(&of, &p.root.name) == mine
            && (mine.is_some() || p.root.name == path.root.name)
            && steps(path).starts_with(&steps(p))
    });
    (!allowed).then(|| format!("{}::{name}", res.symbol(imp.trait_ref.trait_sym).name))
}

/// How many paths under one parameter the clause a fix writes names before it names the
/// parameter instead (D-0142). Measured on the examples: the clauses of four paths or more
/// held three quarters of all the paths written, and no caller kept a reference across one
/// of those calls that the parameter named whole would have ended (T-0328).
const COLLAPSE_AT: usize = 4;

/// The clause that says that `body` kills each of `paths`, as a fix: a path is written as the program
/// spells it, and as the parameter it starts with where some caller cannot see a field on the way. None
/// where no clause here may say it: a closure's, a macro's, an implementation of a trait's method.
pub(crate) fn kills_fix(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    paths: &[&str],
) -> Option<(String, Edit)> {
    let written_by_macro = body.block(body.root).span.start <= body.span.end;
    let signature = body_signature(body, table, res).filter(|_| !written_by_macro)?;
    let (sig, scope) = (&signature.sig, signature.scope(table, res));
    let mut said: Vec<String> = sig.kills.iter().map(dz_ast::dump::tie_path_str).collect();
    let before = said.len();
    for path in paths {
        let path = clause_path(path)?;
        let whole = dz_ast::TiePath { steps: Vec::new(), ..path.clone() };
        let path = match dz_check::ties::resolve(&scope, &path) {
            Ok(_) => path,
            Err(_) => whole,
        };
        if beyond_trait(body, table, res, sig, &path).is_some()
            || dz_check::ties::resolve(&scope, &path).is_err()
        {
            return None;
        }
        let path = dz_ast::dump::tie_path_str(&path);
        if !said.contains(&path) {
            said.push(path);
        }
    }
    if said.len() == before {
        return None;
    }
    let clause = format!("kills {}", said.join(", "));
    let (span, text) = match sig.kills_span {
        Some(at) => (at, clause.clone()),
        None => {
            let at = clause_goes_at(body, &[sig.sends_span, sig.lends_span]);
            (Span::new(at, at), format!("{clause} "))
        }
    };
    Some((format!("write `{clause}`"), Edit { file: body.file, span, text }))
}

/// `self.units[*]@items` read as a clause's path: fields, `[*]` and a tie, and nothing else.
fn clause_path(text: &str) -> Option<dz_ast::TiePath> {
    let ident = |name: &str| dz_ast::Ident { span: Span::DUMMY, name: name.into() };
    let is_name = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
    let (path, tie) = match text.split_once('@') {
        Some((path, tie)) => (path, Some(tie)),
        None => (text, None),
    };
    let (mut root, mut steps) = (None, Vec::new());
    for part in path.split('.') {
        let name = part.trim_end_matches("[*]");
        if !is_name(name) {
            return None;
        }
        match root {
            None => root = Some(ident(name)),
            Some(_) => steps.push(dz_ast::TieStep::Field(ident(name))),
        }
        let elements = (part.len() - name.len()) / "[*]".len();
        steps.extend((0..elements).map(|_| dz_ast::TieStep::Elements(Span::DUMMY)));
    }
    if let Some(tie) = tie {
        steps.push(is_name(tie).then(|| dz_ast::TieStep::Tie(ident(tie)))?);
    }
    Some(dz_ast::TiePath { span: Span::DUMMY, module: Vec::new(), root: root?, steps })
}

/// Where a clause not yet written goes: before the first of the clauses `later` that is
/// written, since every clause in `std` and the examples comes in the order `kills`, `sends`,
/// `lends` (§20 takes any order), or else before the body's `{`.
fn clause_goes_at(body: &Body, later: &[Option<Span>]) -> usize {
    let first = later.iter().flatten().map(|s| s.start).min();
    first.unwrap_or(body.block(body.root).span.start) as usize
}

/// Whether the function `body` is written for is used as a value anywhere in the program:
/// `let f: fn(l: &mut Ledger) kills l.lines = spend`, `Shelf::add`. The type it is stored
/// in says the most it may kill (spec §6.7), so its clause is written exact.
fn used_as_value(hir: &Hir, body: &Body) -> bool {
    hir.bodies().any(|(_, b)| {
        b.exprs.iter().any(|e| match (&e.kind, &body.owner) {
            (dz_hir::ExprKind::FnItem { sym, .. }, BodyOwner::Fn(own)) => sym == own,
            (
                dz_hir::ExprKind::MethodItem { owner, name, .. },
                BodyOwner::Method { owner: own, name: own_name },
            ) => owner == own && name == own_name,
            _ => false,
        })
    })
}

/// Hold a function's `lends` to its body (spec §22.12): every parameter the body lets another
/// thread change, through a call in a `parallel` block or a function that `lends` it, is
/// named, and nothing else is. A missing one is the error that matters, since a caller would
/// place that memory in a region two threads could grow at once.
fn report_lends(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    a: &BodyAnalysis,
    diags: &mut Diagnostics,
) {
    let Some(signature) = body_signature(body, table, res) else { return };
    let sig = &signature.sig;
    if !sig.has_body {
        return;
    }
    let file = body.file;
    let offset = usize::from(sig.takes_self.is_some());
    // The parameters by position, `self` first, as the clause names them.
    let named = |l: dz_hir::LocalId| -> Option<String> {
        let i = body.params.iter().position(|p| *p == l)?;
        if offset == 1 && i == 0 {
            // Only `&mut self` reaches memory its caller owns that a thread could change.
            return (sig.takes_self == Some(true)).then(|| "self".to_owned());
        }
        let ty = &body.local(l).ty;
        let changes = matches!(
            ty,
            Ty::Ref { mutable: true, .. }
                | Ty::Ptr { mutable: true, .. }
                | Ty::Slice { mutable: true, .. }
        ) || table.placed_as_view(ty);
        changes.then(|| body.local(l).name.clone())
    };
    let mut needed: Vec<(usize, String, Span)> = Vec::new();
    for (l, at) in a.lent.iter().chain(&a.written_on_threads) {
        let Some(name) = named(*l) else { continue };
        let i = body.params.iter().position(|p| p == l).unwrap_or(0);
        if !needed.iter().any(|(_, n, _)| *n == name) {
            needed.push((i, name, *at));
        }
    }
    needed.sort_by_key(|(i, _, _)| *i);
    let declared: Vec<(String, Span)> =
        sig.lends.iter().map(|p| (p.root.name.clone(), p.span)).collect();
    let names: Vec<&str> = needed.iter().map(|(_, n, _)| n.as_str()).collect();
    let clause = (!names.is_empty()).then(|| format!("lends {}", names.join(", ")));
    let fix = match (&clause, sig.lends_span) {
        (Some(c), Some(at)) => {
            Some((format!("write `{c}`"), Edit { file, span: at, text: c.clone() }))
        }
        (Some(c), None) => {
            let at = body.block(body.root).span.start as usize;
            Some((
                format!("add `{c}`"),
                Edit { file, span: Span::new(at, at), text: format!("{c} ") },
            ))
        }
        (None, Some(at)) => {
            Some(("remove the clause".to_owned(), Edit { file, span: at, text: String::new() }))
        }
        (None, None) => None,
    };
    // A function a macro wrote has every token at the invocation (§12): no edit here can
    // write its clause.
    let written_by_macro = body.block(body.root).span.start <= body.span.end;
    let mut fixed = false;
    let mut with_fix = |d: Diagnostic| -> Diagnostic {
        match (&fix, written_by_macro, fixed) {
            (Some((title, edit)), false, false) => {
                fixed = true;
                d.with_fix(title.clone(), vec![edit.clone()])
            }
            _ => d,
        }
    };
    let needs = match &clause {
        Some(c) => format!("the body needs `{c}`"),
        None => "the body lends nothing, so it needs no `lends` clause".to_owned(),
    };
    let name = &signature.name;
    if let Some((_, lent, at)) =
        needed.iter().find(|(_, n, _)| !declared.iter().any(|(d, _)| d == n))
    {
        let d = Diagnostic::error(
            codes::LENDS_NOT_DECLARED,
            format!(
                "`{name}` lets another thread change what `{lent}` reaches, and does not say so"
            ),
        )
        .at(file, *at, format!("`{lent}` is lent to another thread here"))
        .with_help(format!(
            "a caller reads this clause to keep what it lends apart from its other arguments, \
             since another thread writes it, and to put it on the heap where that thread may \
             grow it; {needs} (spec §22.12)"
        ));
        diags.push(with_fix(d));
    }
    // Only where the walk saw everything the body does: an unknown call could lend.
    if a.incomplete.is_empty() {
        if let Some((n, at)) = declared.iter().find(|(d, _)| !needed.iter().any(|(_, n, _)| n == d))
        {
            let d = Diagnostic::error(
                codes::LENDS_NEVER_HAPPENS,
                format!("`{name}` never lends `{n}` to a `parallel` block"),
            )
            .at(file, *at, "more than the body lends")
            .with_help(format!(
                "`lends` makes callers put what they give on the heap, so it says exactly what a \
                 block may change; {needs} (spec §22.12)"
            ));
            diags.push(with_fix(d));
        }
    }
}

/// The function a call calls, as the program names it: `physics`, `world.step`.
/// Two calls of a `parallel` block that reach an `Rc` of one type, one of them writing
/// through it: two that may come from one `Rc<T>(…)` hold one value (spec §14.5, §22.4).
fn parallel_handle_conflict(
    file: dz_span::FileId,
    res: &Resolution,
    c: &super::body::ParallelConflict,
    rc: &Ty,
    writer: &str,
    other: &str,
    itself: bool,
) -> Diagnostic {
    let rc = dz_check::type_name_in_file(res, file, rc);
    let (message, label) = if c.other_writes {
        (
            format!("`{writer}` and `{other}` both write through an `{rc}`, and they run at the same time"),
            format!("`{other}` writes through an `{rc}`"),
        )
    } else {
        (
            format!("`{writer}` writes through an `{rc}`, which `{other}` reads at the same time"),
            format!("`{other}` reads through an `{rc}`"),
        )
    };
    let (wrote, help) = if itself {
        (
            format!("`{writer}` writes the value of an `{rc}`"),
            "the calls in `parallel` run at the same time, so a value one of them writes is \
             touched by no other. This call writes through an `Rc`, one it is given or one it \
             reaches itself, which may hold the same value: call these two one after the other, \
             keep what they write out of `Rc`s, reached by an index into a list each holds, or \
             put it behind a `Mutex` in the value (spec §22.3, §22.4)",
        )
    } else {
        (
            format!("`{writer}` writes through an `{rc}`"),
            "the calls in `parallel` run at the same time, so a value one of them writes is \
             touched by no other: lend the one that writes its `Rc` as `&`, or call these two \
             one after the other (spec §22.3, §22.4)",
        )
    };
    let mut d = Diagnostic::error(codes::PARALLEL_CONFLICT, message)
        .at(file, c.other_at, label)
        .with_secondary(file, c.writer_at, wrote)
        .with_help(help);
    d.notes.push(format!("note: {}", shared_note(&rc)));
    d
}

/// Why two `Rc`s of one type are taken as one value: they may come from one `Rc<T>(…)`,
/// which the check follows through locals, fields and calls by name, and not through a
/// container, a tuple, a type parameter or a function value (spec §14.5, D-0164). One
/// `Rc<T>(…)` that runs for two values, as a constructor's does for two worlds, is one
/// birthplace, and the note says so, since that is the case a program meets (T-0633).
fn shared_note(rc: &str) -> String {
    format!(
        "two `{rc}`s hold one value only if they may come from one `{rc}(…)`, and these may: \
         one may be a clone of the other, both may be made by one `{rc}(…)` that runs for each, \
         as one constructor's does for two values, or both kept where every handle is taken as \
         any other kept there, one field of a struct, a container, a tuple or a type parameter \
         (spec §14.5)"
    )
}

fn call_name(body: &Body, res: &Resolution, call: dz_hir::ExprId) -> String {
    let dz_hir::ExprKind::Call { callee, .. } = &body.expr(call).kind else {
        return "the call".to_owned();
    };
    match callee {
        dz_hir::Callee::Fn { sym, .. } | dz_hir::Callee::Ctor { owner: sym, .. } => {
            res.symbol(*sym).name.clone()
        }
        dz_hir::Callee::Assoc { owner, name, .. } => format!("{}::{name}", res.symbol(*owner).name),
        dz_hir::Callee::TraitFn { self_ty, name, .. } => {
            format!("{}::{name}", dz_check::type_name(res, self_ty))
        }
        dz_hir::Callee::Method { recv, name, .. }
        | dz_hir::Callee::BaseMethod { recv, name, .. } => match body.expr(*recv).kind {
            dz_hir::ExprKind::Local(l) => format!("{}.{name}", body.local(l).name),
            _ => name.clone(),
        },
        dz_hir::Callee::Value(f) => match body.expr(*f).kind {
            dz_hir::ExprKind::Local(l) => body.local(l).name.clone(),
            _ => "the function value".to_owned(),
        },
    }
}

/// Whether `call` calls a function value, which a closure is.
fn is_closure(body: &Body, call: dz_hir::ExprId) -> bool {
    matches!(&body.expr(call).kind, dz_hir::ExprKind::Call { callee: dz_hir::Callee::Value(_), .. })
}

/// Said where two closures that run at the same time write one value (T-1446).
pub(crate) const CLOSURES_TOGETHER: &str = "a closure is given to its call with all that it captured, so two that write two fields \
     of one value both write it: call what writes each field, `parallel { add(&mut p.a)  add(&mut p.b) }` \
     (spec §22.7)";

/// The `in` a function could write, for [`narrower_in`].
struct NarrowerIn {
    /// The function, as the call names it.
    name: String,
    /// `in self.actors@items`.
    clause: String,
    /// The clause written after the result's type; `None` where a macro wrote the function.
    edit: Option<Edit>,
    /// The uses in the calling body that are still after a kill with the clause written:
    /// every other use it is offered for, it mends.
    still: Vec<Span>,
}

/// The `in` that `unsaid` could say, and what it would mend in `body`. A function that says
/// no `in` has its result tied to its whole input, and its body may return a view of less:
/// `hero_mut(&mut self) -> &mut Actor` ties the hero to the whole world, so a line added to
/// the world's log ends it, and `in self.actors@items` is what `hero_mut` returns (T-0308).
///
/// What the clause would mend is found by walking `body` again as if it were written, not
/// by reasoning about the kill, so a help never sends anyone to write a clause that changes
/// nothing. `None` where the function returns its input whole or the clause is not one it
/// may write. This reads another function's body, which no finding does: it is only what a
/// help says.
fn narrower_in(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    map: &SourceMap,
    body: &Body,
    unsaid: &Called,
) -> Option<NarrowerIn> {
    let callee = hir.bodies().map(|(_, b)| b).find(|b| match &b.owner {
        BodyOwner::Fn(sym) => *sym == unsaid.home,
        BodyOwner::Method { owner, name } => *owner == unsaid.home && *name == unsaid.name,
        _ => false,
    })?;
    // `std`'s signatures are not the reader's to change.
    if map.try_get(callee.file).is_some_and(|f| f.path().starts_with("<std>")) {
        return None;
    }
    let signature = body_signature(callee, table, res)?;
    let sig = &signature.sig;
    if !sig.ret_ties.is_empty() || !sig.ret_home.is_empty() {
        return None;
    }
    let found = super::analyse_body(callee, table, res);
    // Every return followed, and each a view of some part of the one input.
    if !found.unchecked.is_empty() || !found.invalid_returns.is_empty() {
        return None;
    }
    let returned = minimal(&found.returned);
    let input = returned.first()?.local;
    if !callee.params.contains(&input)
        || returned.iter().any(|p| p.local != input || p.steps.is_empty())
    {
        return None;
    }
    let scope = signature.scope(table, res);
    let mut paths: Vec<TiePath> = Vec::new();
    let mut shown: Vec<String> = Vec::new();
    for p in &returned {
        let path = tie_path(table, res, callee, p);
        // Through a field its callers cannot see, the type would have to declare a tie
        // first: more than a help line should start.
        dz_check::ties::resolve(&scope, &path).ok()?;
        let text = dz_ast::dump::tie_path_str(&path);
        if !shown.contains(&text) {
            shown.push(text);
            paths.push(path);
        }
    }
    let clause = match shown.as_slice() {
        [one] => format!("in {one}"),
        many => format!("in ({})", many.join(", ")),
    };
    let still = analyse_body_assuming(body, table, res, unsaid, &paths)
        .invalid_uses
        .iter()
        .map(|u| u.span)
        .collect();
    let written_by_macro = callee.block(callee.root).span.start <= callee.span.end;
    let edit = sig.ret_span.filter(|_| !written_by_macro).map(|ret| {
        let at = ret.end as usize;
        Edit { file: callee.file, span: Span::new(at, at), text: format!(" {clause}") }
    });
    Some(NarrowerIn { name: signature.name.clone(), clause, edit, still })
}

/// `place` as a tie path, shown.
pub(super) fn render(table: &TypeTable, res: &Resolution, body: &Body, place: &Place) -> String {
    dz_ast::dump::tie_path_str(&tie_path(table, res, body, place))
}

/// `place` as a tie path: its local, then each type's declared ties where the steps are
/// what a tie stands for, and fields, `[*]` otherwise.
pub(super) fn tie_path(table: &TypeTable, res: &Resolution, body: &Body, place: &Place) -> TiePath {
    tie_path_held(table, res, body, place).0
}

/// [`tie_path`], with the type holding each of its steps: what `.field` is a field of.
fn tie_path_held(
    table: &TypeTable,
    res: &Resolution,
    body: &Body,
    place: &Place,
) -> (TiePath, Vec<Ty>) {
    let ident = |name: &str| Ident::new(Span::DUMMY, name);
    let mut out = Vec::new();
    let mut held = Vec::new();
    let mut ty = super::root_ty(body, table, place.local).peeled().clone();
    // The steps with each element's index, beside them as `[*]`: a type's part is named by
    // its key, `@[Position]`, where the type is known (T-0285).
    let keyed: Vec<Step> =
        place.steps.iter().filter(|s| !matches!(s, Step::Part(_))).cloned().collect();
    // A place ending in a type's part is somewhere under the steps before it, in that part:
    // what a conflict between two parts' users is found as.
    let last_part = match place.steps.last() {
        Some(Step::Part(super::Index::Type(h))) => super::key_type(*h),
        _ => None,
    };
    // A clause and a message name elements as `[*]`, whatever index the caller used.
    let place = &place.unkeyed();
    let steps = &place.steps;
    let mut i = 0;
    'outer: while i < steps.len() {
        // The type's ties, through any pointer to it, as its fields are (`field_of`): after
        // a container's elements, what is there is behind the container's pointer.
        if let Ty::Named { sym, args } = ty.peeled() {
            // The tie that names the most of what is left, so `tie @stored =
            // m_storages[*]@value` is preferred to `tie @components = m_storages@items, …`
            // for a path into what the storages hold (T-0239). A tie that names memory, as
            // `@items` does, ends a path (`DZ0562`), so it is used only where it names all
            // that is left; one that names values, `Box`'s `@value` or a type's `[*]`, may
            // be followed into their fields: `m_bags[*]@value.items`, not `List`'s and
            // `Box`'s private `m_data` and `m_ptr`.
            let mut best: Option<(Option<String>, usize, Ty)> = None;
            // The type's keyed tie, `tie @[T] = m_entries[T]@value`, for the first part the
            // rest of the place is in whose type this thread hashed: one it names, which a
            // path may go on into, or one it ends in, from above the part's own steps.
            let mut part: Option<(Ty, usize, Ty)> = None;
            let named = keyed[i..].iter().find_map(|s| match s {
                Step::Element(super::Index::Type(h)) => super::key_type(*h),
                _ => None,
            });
            let key =
                named.clone().map(|k| (k, false)).or_else(|| Some((last_part.clone()?, true)));
            if let Some((key, ends_in)) = key {
                let key = dz_check::ties::Key(key);
                if let Some((rep, end)) = super::keyed_tie_steps(table, res, &ty, &key) {
                    if !rep.is_empty() && !ends_in && keyed[i..].starts_with(&rep) {
                        part = Some((key.0, rep.len(), end));
                    } else if ends_in {
                        // The part is under the container keeping it, whatever of the
                        // container's own memory the place goes on into.
                        let element = super::keyed_element(&key);
                        let holder = rep.iter().position(|s| *s == element).unwrap_or(rep.len());
                        if keyed[i..].starts_with(&rep[..holder]) {
                            part = Some((key.0, keyed.len() - i, end));
                        }
                    }
                }
            }
            for decl in dz_check::ties::tie_decls(table, *sym) {
                let name = decl.name.clone();
                let Some(first) = decl.paths.first() else { continue };
                let Some((rep, end)) = export_steps(table, res, *sym, args, first) else {
                    continue;
                };
                // A named tie's path in the form the place is in, a container's `[*]` read as
                // its own fields, so `m_storages[*]@value` meets a kill through `m_storages`'
                // storage. The `[*]` tie is the very thing that reading rewrites, so its own
                // path is compared as declared.
                let rep = if name.is_some() {
                    let holder = Ty::Named { sym: *sym, args: args.clone() };
                    super::canonicalize(table, res, &holder, &rep)
                } else {
                    rep
                };
                // `tie @value = m_ptr[*]` names the memory behind a pointer field, and so
                // does the allocation keeping it valid, `m_ptr`'s storage (`Box`).
                let storage = match rep.as_slice() {
                    [head @ .., Step::Storage, Step::Elements] => {
                        Some([head, &[Step::Storage]].concat())
                    }
                    _ => None,
                };
                let names_values = storage.is_some();
                let matched = steps[i..].starts_with(&rep)
                    || storage.as_ref().is_some_and(|s| steps[i..].starts_with(s));
                let rep = match storage {
                    Some(s) if !steps[i..].starts_with(&rep) => s,
                    _ => rep,
                };
                let ends = i + rep.len() == steps.len();
                // A value's fields follow a tie naming values: in a place, an element's
                // field comes after its pointer's storage, `m_ptr`, storage, `.items`.
                let continues = names_values
                    && matches!(steps.get(i + rep.len()), Some(Step::Field(_) | Step::Elements));
                if !rep.is_empty()
                    && matched
                    && (name.is_none() || ends || continues)
                    && best.as_ref().is_none_or(|b| rep.len() > b.1)
                {
                    best = Some((name, rep.len(), end));
                }
            }
            if let Some((key, len, end)) = part.filter(|p| best.as_ref().is_none_or(|b| p.1 >= b.1))
            {
                held.push(ty.clone());
                out.push(TieStep::Keyed(written_type(res, body, &key), Span::DUMMY, true));
                i += len;
                ty = end;
                continue 'outer;
            }
            if let Some((name, len, end)) = best {
                held.push(ty.clone());
                out.push(match name {
                    Some(name) => TieStep::Tie(ident(&name)),
                    None => TieStep::Elements(Span::DUMMY),
                });
                i += len;
                ty = end;
                continue 'outer;
            }
        }
        match &steps[i] {
            Step::Field(name) => {
                // A field the type does not have — one reached through a cast, such as a
                // `^mut void` read as a struct — cannot be written: the path stops at what
                // holds it, which names everything under it (§6.7).
                let Some(next) = super::field_of(table, &ty, name) else { break };
                held.push(ty.clone());
                out.push(TieStep::Field(ident(name)));
                ty = next;
            }
            Step::Elements | Step::Element(_) => {
                held.push(ty.clone());
                out.push(TieStep::Elements(Span::DUMMY));
                ty = match &ty {
                    Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => (**inner).clone(),
                    // A guard's place starts at the value it holds, past the handle's pointer.
                    _ if i == 1 && super::is_guard(body, place.local) => ty.clone(),
                    _ => dz_check::ties::path_element(table, &ty).unwrap_or(Ty::Error),
                };
            }
            // The memory behind a pointer no tie names: only private code reaches it. A type's
            // part is in what the path so far names.
            Step::Storage | Step::Part(_) => {}
        }
        i += 1;
    }
    // A guard has no name: it is shown as the handle it holds, `Rc<List<String>>`, which
    // for an `Rc` stands for every one of that type (D-0094 point 2).
    let mut module = Vec::new();
    let root = if let Some(sym) = super::static_of(place.local) {
        // A static, as this file names it: `SCORES`, or `world::SCORES`.
        let mut spelt: Vec<Ident> =
            res.spelling_in_file(body.file, sym).iter().map(|s| ident(s)).collect();
        let root = spelt.pop().expect("a static has a name");
        module = spelt;
        root
    } else if super::is_guard(body, place.local) {
        ident(&dz_check::type_name_in_file(res, body.file, &body.local(place.local).ty))
    } else {
        ident(&body.local(place.local).name)
    };
    (TiePath { span: Span::DUMMY, module, root, steps: out }, held)
}

/// `key` as a type in a tie path, spelled as `body`'s file names it: a message prints it and
/// nothing resolves it, so it is one name of the whole spelling.
fn written_type(res: &Resolution, body: &Body, key: &Ty) -> dz_ast::Type {
    let name = dz_check::type_name_in_file(res, body.file, key);
    let segment = dz_ast::PathSegment {
        span: Span::DUMMY,
        name: Ident::new(Span::DUMMY, &name),
        generics: Vec::new(),
    };
    let path = dz_ast::Path { span: Span::DUMMY, segments: vec![segment] };
    dz_ast::Type { span: Span::DUMMY, kind: dz_ast::TypeKind::Path(path) }
}

/// The ties a fix declares so that a clause can name memory behind a field its function's
/// callers cannot see (§6.7): one per hidden field, on the type the field belongs to, named
/// after the field without its `m_`, as `tie @things = m_things@items` names `m_things`.
#[derive(Default)]
struct NewTies {
    decls: Vec<NewTie>,
}

struct NewTie {
    owner: SymbolId,
    field: String,
    name: String,
    /// What it stands for, from the owner's own fields: every path the body needs through
    /// the field, so one tie names them all (r83).
    paths: Vec<String>,
}

impl NewTie {
    fn text(&self) -> String {
        format!("tie @{} = {}", self.name, self.paths.join(", "))
    }
}

impl NewTies {
    /// Declare a tie for the first field of `path` the function's callers cannot see, and
    /// return `path` naming that tie instead. `None` when no tie can stand for it: a step
    /// that is not a field, a field of no struct, or a name the type already declares.
    fn add(
        &mut self,
        table: &TypeTable,
        scope: &dz_check::ties::Scope<'_>,
        path: &TiePath,
        held: &[Ty],
    ) -> Option<String> {
        // The hidden step ends the shortest prefix refused for being hidden.
        let k = (0..path.steps.len()).find(|&k| {
            let prefix = TiePath { steps: path.steps[..=k].to_vec(), ..path.clone() };
            matches!(dz_check::ties::resolve(scope, &prefix),
                Err(e) if e.code == codes::TIE_PATH_NOT_VISIBLE)
        })?;
        let TieStep::Field(field) = &path.steps[k] else { return None };
        let Ty::Named { sym, .. } = held.get(k)?.peeled_refs() else { return None };
        let below = TiePath {
            span: Span::DUMMY,
            module: Vec::new(),
            root: field.clone(),
            steps: path.steps[k + 1..].to_vec(),
        };
        let below = dz_ast::dump::tie_path_str(&below);
        let name = field.name.strip_prefix("m_").unwrap_or(&field.name).to_owned();
        match self.decls.iter_mut().find(|d| d.owner == *sym && d.field == field.name) {
            Some(d) => {
                if !d.paths.contains(&below) {
                    d.paths.push(below);
                }
            }
            None => {
                // A second tie of one name is `DZ0566`, so a name taken is no fix.
                let declared = dz_check::ties::tie_decls(table, *sym);
                let taken = declared.iter().any(|t| t.name.as_deref() == Some(name.as_str()))
                    || self.decls.iter().any(|d| d.owner == *sym && d.name == name);
                if taken {
                    return None;
                }
                let decl = NewTie {
                    owner: *sym,
                    field: field.name.clone(),
                    name: name.clone(),
                    paths: vec![below],
                };
                self.decls.push(decl);
            }
        }
        let mut steps = path.steps[..k].to_vec();
        steps.push(TieStep::Tie(Ident::new(Span::DUMMY, &name)));
        Some(dz_ast::dump::tie_path_str(&TiePath { steps, ..path.clone() }))
    }

    /// One insertion per type: its new ties, each on a line of its own after the ties it
    /// declares already, or after its own fields, with a blank line, when it has none. `None`
    /// rather than an edit that is only probably right: a field it inherited, whose tie
    /// belongs on the base, or a type whose last member does not end its line.
    fn edits(&self, table: &TypeTable, res: &Resolution, map: &SourceMap) -> Option<Vec<Edit>> {
        let mut owners: Vec<SymbolId> = Vec::new();
        for d in &self.decls {
            if !owners.contains(&d.owner) {
                owners.push(d.owner);
            }
        }
        let mut out = Vec::new();
        for owner in owners {
            let sig = table.struct_sig(owner)?;
            let own = &sig.fields[sig.inherited..];
            let decls: Vec<&NewTie> = self.decls.iter().filter(|d| d.owner == owner).collect();
            for d in &decls {
                own.iter().find(|f| f.name == d.field && f.declared_in.is_none())?;
            }
            let file = res.symbol(owner).file;
            let text = map.try_get(file)?.text();
            let (last, gap) = match sig.ties.iter().map(|t| t.span.end).max() {
                Some(end) => (end, false),
                None => (own.iter().map(|f| f.span.end).max()?, true),
            };
            let last = last as usize;
            let line_start = text.get(..last)?.rfind('\n').map_or(0, |n| n + 1);
            let line_end = text[last..].find('\n').map_or(text.len(), |n| last + n);
            // `struct S { m_x: List<i32> }` on one line has nowhere to put a member.
            let rest = &text[last..line_end];
            if rest.contains('}') {
                return None;
            }
            let indent: String =
                text[line_start..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            let (at, nl) = match text[..line_end].strip_suffix('\r') {
                Some(before) => (before.len(), "\r\n"),
                None => (line_end, "\n"),
            };
            let mut insert = String::new();
            if gap {
                insert.push_str(nl);
            }
            for d in decls {
                insert.push_str(nl);
                insert.push_str(&indent);
                insert.push_str(&d.text());
            }
            out.push(Edit { file, span: Span::new(at, at), text: insert });
        }
        Some(out)
    }
}

/// A function returning a view says where it points (D-0155, T-0463): with no `in`, its
/// result would be anywhere in its one view input, so a change made through it would end it
/// and every other view there. The checker refuses none or several inputs (`DZ0570`,
/// `DZ0571`) and a method with no body (`DZ0439`, `in self@*`); here a body says the place,
/// and the fix writes the narrowest it returns into.
pub fn report_missing_in(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    a: &BodyAnalysis,
    diags: &mut Diagnostics,
) {
    if !matches!(
        body.owner,
        BodyOwner::Fn(_) | BodyOwner::Method { .. } | BodyOwner::TraitDefaults { .. }
    ) {
        return;
    }
    let Some(signature) = body_signature(body, table, res) else { return };
    let sig = &signature.sig;
    // A function with no body, an `extern fn` here with an empty stand-in, is the checker's
    // to hold to an `in`: it has no returns to suggest one from (§15).
    if !sig.has_body
        || !sig.ret_ties.is_empty()
        || !sig.ret_home.is_empty()
        || !dz_check::ties::holds_view(table, &sig.ret, false)
    {
        return;
    }
    let Some(ret) = sig.ret_span else { return };
    let bindings = super::body::body_bindings(body);
    let mut inputs: Vec<(dz_hir::LocalId, String)> = Vec::new();
    if sig.takes_self.is_some() {
        inputs.extend(bindings.receiver.as_ref().map(|r| (r.local, "self".to_owned())));
    }
    for (i, p) in sig.params.iter().enumerate() {
        if dz_check::ties::view_input(table, &p.ty) {
            if let Some(Some(b)) = bindings.params.get(i) {
                inputs.push((b.local, p.name.clone()));
            }
        }
    }
    let [(input, name)] = inputs.as_slice() else { return };
    // A default body or a `virtual` one is one of many, each overrider held to its `in`, so
    // its own returns are no measure: anywhere in the input, as a method with no body says.
    let shared = matches!(body.owner, BodyOwner::TraitDefaults { .. })
        || sig.dispatch != dz_ast::Dispatch::Static;
    let scope = signature.scope(table, res);
    let clause = if shared {
        format!("in {name}@*")
    } else {
        narrowest_in(body, table, res, &scope, &bindings, a, *input, name)
    };
    let shown = dz_check::type_name_in_file(res, body.file, &sig.ret);
    let mut d = Diagnostic::error(
        codes::RESULT_IN_MISSING,
        format!("`{}` returns `{shown}`, which holds a view, and says no `in`", signature.name),
    )
    .at(body.file, ret, "no `in` says where this points")
    .with_help(format!(
        "a caller keeps the result as long as what it points into lives, and knows where \
         that is only from the signature: write `{clause}`, {} (spec §6.7)",
        if shared {
            "anywhere in it, since what overrides this method shares its clause"
        } else {
            "where the body's result is"
        }
    ));
    // A result returned from a call whose own signature says no `in` yet is read as anywhere
    // in that call's input, so the clause here would be `@*` though the callee's fix, in the
    // same round, says where. Written now, it would stay that wide: `dz fix` writes no clause
    // over one already there. So it waits a round for the callee, unless the callee is this
    // function itself, which would wait for ever.
    let own = |c: &super::body::Called| match &body.owner {
        BodyOwner::Fn(sym) => *sym == c.home,
        BodyOwner::Method { owner, name } => *owner == c.home && *name == c.name,
        _ => false,
    };
    let waiting: Vec<&str> =
        a.returned_unsaid.iter().filter(|c| !own(c)).map(|c| c.name.as_str()).collect();
    if body.block(body.root).span.start <= body.span.end {
        // A function a macro wrote has every token at the invocation (§12): its clause
        // belongs in the macro.
        d = d.with_note("the function is written by a macro: its `in` belongs there");
    } else if !shared && !waiting.is_empty() {
        let listed = waiting.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ");
        d = d.with_note(format!(
            "it returns what {listed} returns, which says no `in` yet: once that says where its \
             result points, this can say where in `{name}` its own is, and `dz fix` writes it then"
        ));
    } else {
        let at = ret.end as usize;
        let edit = Edit { file: body.file, span: Span::new(at, at), text: format!(" {clause}") };
        d = d.with_fix(format!("write `{clause}`"), vec![edit]);
    }
    diags.push(d);
}

/// What a view struct's constructor keeps in a field from a parameter no `into @t` gives it
/// for that field (spec §6.7, D-0155): a caller ties the struct only to the arguments its
/// `into` names, so one kept without it could die while the struct lives. `DZ0414`, with
/// the `into @t` as a fix, and the `tie` too where the struct declares none over the field.
fn report_kept(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    a: &BodyAnalysis,
    diags: &mut Diagnostics,
) {
    let BodyOwner::Ctor { owner, .. } = body.owner else { return };
    for (sym, field, at) in &a.kept_statics {
        let of = &res.symbol(*sym).name;
        diags.push(
            Diagnostic::error(
                codes::RETURN_OUTSIDE_TIE,
                format!("a view of the static `{of}` is kept in `{field}`, and no signature says so"),
            )
            .at(body.file, *at, format!("`{field}` views what `{of}` holds"))
            .with_help(format!(
                "a caller ties what a constructor makes to its arguments alone, and would let `{of}` \
                 be cleared while the struct lives: take the view as a parameter with an `into`, and \
                 give it where the struct is made (spec §6.7)"
            )),
        );
    }
    if a.kept.is_empty() {
        return;
    }
    let Some(signature) = body_signature(body, table, res) else { return };
    let ties = dz_check::ties::tie_decls(table, owner);
    // The ties whose paths start at a field: `tie @list = m_list` and `tie @items =
    // m_list@items` both keep what `m_list` refers to.
    let over = |field: &str| -> Vec<String> {
        ties.iter()
            .filter(|t| t.paths.iter().any(|p| p.root.name == field))
            .filter_map(|t| t.name.clone())
            .collect()
    };
    let struct_name = &res.symbol(owner).name;
    // The tie a parameter with no `into` is to fill, and the `tie` to declare for it, if
    // any: one the struct declares over every field the parameter is kept in, or else, where
    // it declares none over any of them, one over all, after the last. `m_text = text` and
    // `m_bytes = text as &[]u8` are one tie, since a parameter fills one.
    let plan = |param: usize| -> Option<(String, Option<Edit>)> {
        let mut fields: Vec<&str> = Vec::new();
        for k in a.kept.iter().filter(|k| k.param == param) {
            if !fields.contains(&k.field.as_str()) {
                fields.push(&k.field);
            }
        }
        let covers = |t: &&&dz_check::TieSig| {
            fields.iter().all(|f| t.paths.iter().any(|p| p.root.name == *f))
        };
        // The narrowest that covers them: with `tie @both = m_a, m_b` declared before `tie
        // @a = m_a`, `a` kept in `m_a` fills `@a`, since `@both` would tie what it views to
        // `m_b` too. Fewest paths first, then a path naming the field itself over one going
        // on into it, then the first declared.
        let narrowest = ties.iter().filter(covers).min_by_key(|t| {
            let deeper = t.paths.iter().filter(|p| !p.steps.is_empty()).count();
            (t.paths.len(), deeper)
        });
        if let Some(t) = narrowest {
            return t.name.clone().map(|n| (n, None));
        }
        if fields.iter().any(|f| !over(f).is_empty()) {
            return None;
        }
        let sig = table.struct_sig(owner)?;
        // A field of the type's own is in the file its constructor is in.
        let ends: Option<Vec<u32>> = fields
            .iter()
            .map(|f| {
                sig.fields
                    .iter()
                    .find(|x| x.name == *f && x.declared_in.is_none())
                    .map(|x| x.decl.end)
            })
            .collect();
        let end = ends?.into_iter().max()?;
        let name = fields[0].strip_prefix("m_").unwrap_or(fields[0]).to_owned();
        if ties.iter().any(|t| t.name.as_deref() == Some(name.as_str())) {
            return None;
        }
        let text = format!("\n    tie @{name} = {}", fields.join(", "));
        Some((
            name,
            Some(Edit { file: body.file, span: Span::new(end as usize, end as usize), text }),
        ))
    };
    let mut fixed: Vec<usize> = Vec::new();
    let mut said: Vec<(usize, String)> = Vec::new();
    for k in &a.kept {
        let Some(param) = signature.sig.params.get(k.param) else { continue };
        let names = over(&k.field);
        let filled = param.into.as_ref().is_some_and(|t| names.contains(&t.name));
        if filled && k.owned {
            let t = param.into.as_ref().map(|t| t.name.clone()).unwrap_or_default();
            if !said.contains(&(k.param, k.field.clone())) {
                said.push((k.param, k.field.clone()));
                diags.push(
                    Diagnostic::error(
                        codes::RETURN_OUTSIDE_TIE,
                        format!(
                            "`{}` is kept in `{}` from memory `{}` owns, which `@{t}` does not \
                             reach",
                            param.name, k.field, param.name
                        ),
                    )
                    .at(body.file, k.span, "in memory the argument owns")
                    .with_help(format!(
                        "a caller ties `@{t}` to the argument's own bytes, and a change to what \
                         it owns, a push or a new string, would leave the struct alive: take what \
                         is kept as the parameter itself, `{}: &str into @{t}` for a string's \
                         text (spec §6.7)",
                        k.field.strip_prefix("m_").unwrap_or(&k.field)
                    )),
                );
            }
            continue;
        }
        if filled {
            continue;
        }
        if said.contains(&(k.param, k.field.clone())) {
            continue;
        }
        said.push((k.param, k.field.clone()));
        let planned = if param.into.is_none() { plan(k.param) } else { None };
        let tie = match &planned {
            Some((t, _)) => t.clone(),
            None => names
                .first()
                .cloned()
                .unwrap_or_else(|| k.field.strip_prefix("m_").unwrap_or(&k.field).to_owned()),
        };
        let (message, help) = match &param.into {
            Some(t) => (
                format!(
                    "`{}` is kept in `{}`, which `@{}` does not name",
                    param.name, k.field, t.name
                ),
                format!(
                    "a caller ties `@{}` to what it gives `{}`, and nothing to `{}`: keep it \
                     in a field `@{}` names, or say `into @{tie}` (spec §6.7)",
                    t.name, param.name, k.field, t.name
                ),
            ),
            None => (
                format!("`{}` is kept in `{}`, and no `into` says so", param.name, k.field),
                format!(
                    "a caller ties `{struct_name}` only to what an argument written `into @t` \
                     gives it, and would let `{}` die while the struct lives: write `{}: … \
                     into @{tie}` (spec §6.7)",
                    param.name, param.name
                ),
            ),
        };
        let mut d = Diagnostic::error(codes::RETURN_OUTSIDE_TIE, message)
            .at(body.file, k.span, format!("`{}` kept here", param.name))
            .with_help(help);
        // A parameter that says no `into` gains one, once however many fields keep it.
        if let (None, Some(ty), Some((tie, declared))) = (&param.into, param.ty_span, &planned) {
            if !fixed.contains(&k.param) {
                fixed.push(k.param);
                let mut edits = vec![Edit {
                    file: body.file,
                    span: Span::new(ty.end as usize, ty.end as usize),
                    text: format!(" into @{tie}"),
                }];
                edits.extend(declared.iter().cloned());
                d = d.with_fix(format!("write `into @{tie}`"), edits);
            }
        }
        diags.push(d);
    }
}

/// The narrowest `in` a body's returns allow, `in w.hero` for `return &mut w.hero`, written
/// as [`report`]'s `kills` are: each place as the ties that name it, and the parameter
/// itself from four places under it. Where a return could not be followed, or a place goes
/// through a field a caller cannot see, it is anywhere in the input, `in w@*`, which the
/// author may narrow by hand or by declaring a tie.
#[allow(clippy::too_many_arguments)]
fn narrowest_in(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    scope: &dz_check::ties::Scope<'_>,
    bindings: &super::Bindings,
    a: &BodyAnalysis,
    input: dz_hir::LocalId,
    name: &str,
) -> String {
    let anywhere = format!("in {name}@*");
    if !a.unchecked.is_empty() || !a.invalid_returns.is_empty() {
        return anywhere;
    }
    let returned = minimal(&a.returned);
    if returned.is_empty() {
        return format!("in {name}");
    }
    if returned.iter().any(|p| p.local != input) {
        return anywhere;
    }
    let at_element = |p: &Place| matches!(p.steps.last(), Some(Step::Element(_) | Step::Elements));
    // The array an element place is in: an element read through a call is returned at the
    // element and in its array both (T-0462), and is said once.
    let array_of = |p: &Place| -> Option<Place> {
        let k = p.steps.iter().position(|s| matches!(s, Step::Element(_) | Step::Elements))?;
        let element = Place { local: p.local, steps: p.steps[..=k].to_vec() };
        let path = tie_path(table, res, body, &element);
        super::element_arrays(scope, &path).first()?.bind(bindings)
    };
    let arrays: Vec<Option<Place>> = returned.iter().map(array_of).collect();
    let two = dz_check::ties::holds_two_views(table, &body.ret);
    let in_array = |i: usize| arrays[i].as_ref().is_some_and(|a| returned.contains(a));
    let keep: Vec<&Place> = returned
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            // An element is inline in its array, which says it.
            if at_element(p) && in_array(*i) {
                return false;
            }
            // An array returned only as what holds a part of an element, its text, is said
            // by that part, which dies with the array (T-0462). With two views in the result,
            // `(&Club, &i32)`, the array may be what the other is in (T-1384).
            let holds = |part: bool| {
                returned.iter().enumerate().any(|(j, q)| {
                    j != *i && arrays[j].as_ref() == Some(*p) && at_element(q) != part
                })
            };
            two || !(holds(true) && !holds(false))
        })
        .map(|(_, p)| p)
        .collect();
    if keep.len() >= COLLAPSE_AT {
        // Four or more under it are written as the parameter, as a `kills` is (D-0142): its
        // own bytes where they all are, anywhere in it otherwise.
        return if keep
            .iter()
            .all(|p| !p.steps.contains(&Step::Storage) && !a.returned_anywhere.contains(p))
        {
            format!("in {name}")
        } else {
            anywhere
        };
    }
    let mut shown: Vec<String> = Vec::new();
    for p in keep {
        let mut path = tie_path(table, res, body, p);
        // The clause must name the place itself. One a path cannot spell, a union's payload
        // or a short string's text, comes out as what holds it, which the body does not fit.
        let spelt = super::normalize_each(scope, &path)
            .is_ok_and(|each| each.iter().any(|q| q.bind(bindings).as_ref() == Some(p)));
        if !spelt {
            return anywhere;
        }
        // Somewhere under it, where a call put it: only `@*` says that, and not after a path
        // that names memory, `xs@items`, which ends there (`DZ0562`).
        if a.returned_anywhere.contains(p) {
            path.steps.push(TieStep::Tie(Ident::new(Span::DUMMY, "*")));
            if dz_check::ties::resolve(scope, &path).is_err() {
                return anywhere;
            }
        }
        let text = dz_ast::dump::tie_path_str(&path);
        if !shown.contains(&text) {
            shown.push(text);
        }
    }
    match shown.as_slice() {
        [one] => format!("in {one}"),
        many => format!("in ({})", many.join(", ")),
    }
}

/// Report where a body's `sends` clause, or its result's `in x@home`, differs from what
/// [`super::analyse_homes`] found it does (D-0097), both ways, with the clause it needs as a
/// fix. Nothing is said where the walk could not follow every value, as for `kills`.
pub fn report_homes(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    found: &super::HomesFound,
    view_sends: &[(dz_hir::LocalId, dz_hir::LocalId, Span)],
    diags: &mut Diagnostics,
) {
    let Some(signature) = body_signature(body, table, res) else { return };
    let sig = &signature.sig;
    if !sig.has_body || !found.incomplete.is_empty() {
        return;
    }
    let file = body.file;
    let scope = signature.scope(table, res);
    let offset = usize::from(sig.takes_self.is_some());
    let local_of = |root: ties::Root| match root {
        ties::Root::Param(i) => body.params.get(i + offset).copied(),
        ties::Root::SelfValue => body.params.first().copied(),
        ties::Root::Static(sym) => Some(super::static_local(sym)),
    };
    let name_of = |l: dz_hir::LocalId| match super::static_of(l) {
        Some(sym) => res.symbol(sym).name.clone(),
        None => body.local(l).name.clone(),
    };
    // What is sent, written as a clause names it: a by-value parameter itself, and the
    // contents of a `&mut` one or of `self` as `[*]` where the type has elements.
    let what_of = |l: dz_hir::LocalId| {
        let n = name_of(l);
        let ty = super::local_ty(body, table, l);
        let by_ref = matches!(ty, Ty::Ref { .. } | Ty::Ptr { .. }) || n == "self";
        if by_ref && ties::elements_in(table, ty.peeled()).is_some() {
            format!("{n}[*]")
        } else {
            n
        }
    };
    let mut declared: Vec<(dz_hir::LocalId, dz_hir::LocalId, Span)> = Vec::new();
    for s in &sig.sends {
        let (Ok(w), Ok(t)) = (ties::resolve(&scope, &s.what), ties::resolve(&scope, &s.to)) else {
            return;
        };
        let (Some(w), Some(t)) = (local_of(w.root), local_of(t.root)) else { return };
        declared.push((w, t, s.span));
    }
    let mut homes: Vec<(dz_hir::LocalId, Span)> = Vec::new();
    // `self@home` on a `virtual` method is a promise for its overrides as much as a clause
    // of its own body: a base that owns no memory says it for one that does (D-0170), and
    // can return nothing of its own, so its body is not held to returning there.
    let mut promised: Option<dz_hir::LocalId> = None;
    for p in &sig.ret_home {
        let Ok(tie) = ties::resolve(&scope, p) else { return };
        let Some(l) = local_of(tie.root) else { return };
        if sig.dispatch == dz_ast::Dispatch::Virtual && matches!(tie.root, ties::Root::SelfValue) {
            promised = Some(l);
        }
        homes.push((l, p.span));
    }
    let name = &signature.name;
    // So is `sends` (D-0271): the base's body is not held to sending what an override may.
    let for_overrides = sig.dispatch == dz_ast::Dispatch::Virtual;
    // The clause the body needs: every pair it does, in the order it first does them, after
    // those promised for the overrides.
    let mut needed: Vec<(dz_hir::LocalId, dz_hir::LocalId)> = Vec::new();
    let promises = declared.iter().filter(|_| for_overrides).map(|(f, t, _)| (*f, *t));
    for pair in promises.chain(found.sent.iter().map(|(f, t, _)| (*f, *t))) {
        if !needed.contains(&pair) {
            needed.push(pair);
        }
    }
    let pairs: Vec<String> =
        needed.iter().map(|(f, t)| format!("{} to {}", what_of(*f), name_of(*t))).collect();
    let clause = if pairs.is_empty() { None } else { Some(format!("sends {}", pairs.join(", "))) };
    let fix = match (&clause, sig.sends_span) {
        (Some(c), Some(at)) => {
            Some((format!("write `{c}`"), Edit { file, span: at, text: c.clone() }))
        }
        (Some(c), None) => {
            let at = clause_goes_at(body, &[sig.lends_span]);
            Some((
                format!("add `{c}`"),
                Edit { file, span: Span::new(at, at), text: format!("{c} ") },
            ))
        }
        (None, Some(at)) => {
            Some(("remove the clause".to_owned(), Edit { file, span: at, text: String::new() }))
        }
        (None, None) => None,
    };
    // A function a macro wrote has every token at the invocation (§12): no edit here can
    // write its clause.
    let written_by_macro = body.block(body.root).span.start <= body.span.end;
    let mut fixed = false;
    let mut with_fix = |d: Diagnostic| -> Diagnostic {
        match (&fix, written_by_macro, fixed) {
            (Some((title, edit)), false, false) => {
                fixed = true;
                d.with_fix(title.clone(), vec![edit.clone()])
            }
            _ => d,
        }
    };
    let needs = match &clause {
        Some(c) => format!("the body needs `{c}`"),
        None => "the body sends nothing, so it needs no `sends` clause".to_owned(),
    };
    if let Some((f, t, at)) =
        found.sent.iter().find(|(f, t, _)| !declared.iter().any(|(w, d, _)| w == f && d == t))
    {
        let (from, to) = (name_of(*f), name_of(*t));
        let d = Diagnostic::error(
            codes::SEND_NOT_DECLARED,
            format!("`{name}` sends what `{from}` owns to `{to}`, and its `sends` clause does not say so"),
        )
        .at(file, *at, format!("`{from}`'s memory goes to `{to}` here"))
        .with_help(format!(
            "a caller places what it lends by this clause, so memory is where it ends up: \
             {needs} (D-0097)"
        ));
        diags.push(with_fix(d));
    }
    // A parameter that owns nothing, `w: &str`, sends no memory: what it views, the ties walk
    // holds to the clause (`view_sends`, T-0313).
    let only_views = |l: dz_hir::LocalId| {
        let ty = super::local_ty(body, table, l);
        !dz_check::ties::owns_memory(table, &ty)
    };
    // `sends self.list to self.v`: a view of one part, kept in another, is no memory that goes anywhere,
    // and the checks of references hold the clause to the body (T-1408).
    let holds_view = |l: dz_hir::LocalId| {
        dz_check::ties::holds_view(table, super::local_ty(body, table, l).peeled(), false)
    };
    if let Some((w, t, at)) = declared.iter().find(|(w, t, _)| {
        !for_overrides
            && !only_views(*w)
            && !found.sent.iter().any(|(f, d, _)| f == w && d == t)
            && !(w == t && (found.within.contains(w) || holds_view(*w)))
            && !view_sends.iter().any(|(f, d, _)| f == w && d == t)
    }) {
        let (from, to) = (name_of(*w), name_of(*t));
        let d = Diagnostic::error(
            codes::SEND_NEVER_HAPPENS,
            format!("`{name}` never sends what `{from}` owns to `{to}`"),
        )
        .at(file, *at, "more than the body sends")
        .with_help(format!(
            "a clause says exactly what goes where, so callers do not place memory further out \
             than it goes: {needs} (D-0097)"
        ));
        diags.push(with_fix(d));
    }
    // `-> T in x` for a `view T` says where the result is for either kind of `T`: in what `x`
    // views, or, given memory, `x` itself, whose home it keeps (T-0322).
    let said_by_in = |l: dz_hir::LocalId| {
        matches!(super::local_ty(body, table, l), Ty::Param(p) if p.view)
            && sig.ret_ties.iter().any(|t| t.root.name == name_of(l))
    };
    // A number that was in what an input owns is a number: with no memory it has no home, and an
    // `@home` of it is `DZ0582` (T-1487).
    let has_home = dz_check::ties::owns_memory(table, &sig.ret);
    let missing: Vec<&(dz_hir::LocalId, Span)> = found
        .returned
        .iter()
        .filter(|(f, _)| has_home && !homes.iter().any(|(h, _)| h == f) && !said_by_in(*f))
        .collect();
    if let Some((f, at)) = missing.first() {
        let n = name_of(*f);
        // The whole `in` the result needs: what it says now, then what it leaves out.
        let all: Vec<String> = homes
            .iter()
            .map(|(h, _)| *h)
            .chain(missing.iter().map(|(f, _)| *f))
            .map(|l| format!("{}@home", name_of(l)))
            .collect();
        let clause = match all.as_slice() {
            [one] => format!("in {one}"),
            _ => format!("in ({})", all.join(", ")),
        };
        let mut d = Diagnostic::error(
            codes::SEND_NOT_DECLARED,
            format!("`{name}` returns what `{n}` owns, and its result does not say it lives there"),
        )
        .at(file, *at, format!("in `{n}`'s home"))
        .with_help(format!(
            "a caller keeps the result where its signature says it lives: write `{clause}` {} \
             (D-0097)",
            if homes.is_empty() { "after the result's type" } else { "in place of its `in`" }
        ));
        // Written after the type where nothing follows it yet, or in place of an `in` of
        // homes alone (T-0204). An `in` that also says where a view points is left to its
        // author, since the two lists share one clause.
        if let (Some(ret), true, false) = (sig.ret_span, sig.ret_ties.is_empty(), written_by_macro)
        {
            let edit = match (homes.is_empty(), sig.ret_in_span) {
                (true, _) => {
                    let at = ret.end as usize;
                    Some(Edit { file, span: Span::new(at, at), text: format!(" {clause}") })
                }
                (false, Some(written)) => Some(Edit { file, span: written, text: clause.clone() }),
                (false, None) => None,
            };
            if let Some(edit) = edit {
                d = d.with_fix(format!("write `{clause}`"), vec![edit]);
            }
        }
        diags.push(d);
    }
    if let Some((h, at)) = homes
        .iter()
        .find(|(h, _)| Some(*h) != promised && !found.returned.iter().any(|(f, _)| f == h))
    {
        diags.push(
            Diagnostic::error(
                codes::SEND_NEVER_HAPPENS,
                format!("`{name}` never returns what `{}` owns", name_of(*h)),
            )
            .at(file, *at, "more than the body returns")
            .with_help(
                "`in x@home` says the result lives in an input's home; remove it, and the result \
                 is built where the caller keeps it (D-0097)",
            ),
        );
    }
}

/// A view of the static `sym` that `signature`'s body hands to its parameter `to`: whoever clears
/// the static after the call is told by the `sends` clause alone that `to` views it (T-1366).
fn report_static_sent(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    signature: &Signature,
    (sym, to, at): (SymbolId, &str, Span),
    diags: &mut Diagnostics,
) {
    let scope = signature.scope(table, res);
    let said = signature.sig.sends.iter().any(|s| {
        s.to.root.name == to
            && ties::resolve(&scope, &s.what).is_ok_and(|w| w.root == ties::Root::Static(sym))
    });
    if said {
        return;
    }
    let of = &res.symbol(sym).name;
    let help = match &body.owner {
        BodyOwner::Closure { .. } => format!(
            "a closure cannot say what it hands on, so whoever calls it is not told that `{to}` \
             now views what `{of}` holds, and may clear `{of}`: keep a copy in `{to}`, or do this \
             where the closure is called (spec §6.7, §7.8)"
        ),
        BodyOwner::Drop(_) => "whoever drops the value is told nothing of it, and a `drop` takes \
                               no `sends`: do this in a method that the program calls, whose \
                               `sends` says so (spec §6.7)"
            .to_owned(),
        _ => format!(
            "a caller that clears `{of}` learns only from the signature that `{to}` views it: write \
             `sends {of} to {to}` (spec §6.7)"
        ),
    };
    let said = match &body.owner {
        BodyOwner::Closure { .. } => {
            format!("this closure hands a view of the static `{of}` to `{to}`, which it captured")
        }
        _ => format!(
            "`{}` hands a view of the static `{of}` to `{to}`, and its `sends` clause does not say so",
            signature.name
        ),
    };
    diags.push(
        Diagnostic::error(codes::SEND_NOT_DECLARED, said)
            .at(body.file, at, format!("`{to}` views what `{of}` holds from here"))
            .with_help(help),
    );
}

/// Whether `local` is a parameter holding a view by value, which no `kills` clause can be
/// written through (spec §6.7).
fn taken_view(body: &Body, table: &TypeTable, local: dz_hir::LocalId) -> bool {
    super::static_of(local).is_none()
        && body.params.contains(&local)
        && body.local(local).name != "self"
        && super::given_views(&body.local(local).ty, table)
        && !matches!(body.local(local).ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. })
}
