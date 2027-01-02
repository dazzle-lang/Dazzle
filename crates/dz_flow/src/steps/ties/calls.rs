//! What a call does, by its signature alone (spec §6.7): its arguments are used; what its `kills`
//! names may be reached through no other of them; that ends; what it `sends` goes where it says;
//! and what it gives is in what its `in` names. Of what a signature does not say, the widest.

use std::collections::HashSet;

use dz_check::ties;
use dz_diag::codes;
use dz_hir::ty::Ty;
use dz_span::Span;

use super::callee::Sig;
use super::clauses::{Bind, Done, Named, Own, Want};
use super::ends::{ends, meet, Kind, Lie};
use super::place::{Hop, Place, Root};
use super::program::Run;
use super::slots::{Slot, WRITTEN};
use super::state::{set, Set, State, View};
use super::{At, Told, Walk};
use crate::steps::loops::WALKS;
use crate::steps::types::lends_view;
use crate::steps::{Callee, Element, NameId, Op, Why};

/// What says that a call ends something.
#[derive(Clone, Copy)]
pub(super) enum By<'r> {
    Clause,
    /// This run does it through a handle.
    Handle(&'r Run),
    /// C's code, which may write any global of its own.
    C,
}

impl Walk<'_> {
    pub(super) fn call(
        &self,
        st: &mut State,
        at: At<'_>,
        to: Option<NameId>,
        callee: &Callee,
        args: &[NameId],
        why: Why,
    ) {
        if !matches!(callee, Callee::Written(_) | Callee::Loop(_)) {
            let given = args.iter().map(|a| self.places.name(*a)).collect();
            let bind = Bind { params: vec![given], ..Bind::default() };
            self.call_runs(st, at, callee, args, &bind, &[]);
        }
        match callee {
            Callee::Loop(WALKS) => {
                let of = args.first().map(|a| self.places.name(*a));
                let views = of.map(|of| self.walked_by_ties(st, of)).unwrap_or_default();
                if let Some(to) = to {
                    self.gives_everywhere(st, to, &views);
                }
                return;
            }
            Callee::Builtin(name) => return self.builtin(st, at, to, name, args),
            // It copies what it refers to, and each view in it as it is.
            Callee::Clone => {
                self.args_used(st, at, args);
                let from = set(args.iter().map(|a| View::of(self.places.name(*a))).collect());
                let from = self.followed(st, &from, &mut Vec::new());
                let carried = self.take_from(st, &from);
                if let Some(to) = to {
                    self.gives(st, to, &carried);
                }
                return;
            }
            // A value made with nothing given: what it views, nothing ends (D-0270).
            Callee::Constant(_)
            | Callee::ParamDefault { .. }
            | Callee::Default(_)
            | Callee::DefaultOf(_) => {
                if let Some(to) = to {
                    self.gives_everywhere(st, to, &self.forever());
                }
                return;
            }
            Callee::Written(_) | Callee::Loop(_) => {}
        }
        if self.asks_what_crosses() {
            self.given_on(st, at, callee, args);
        }
        if self.gathering.get() && self.telling.get() && !self.is_asked.get() {
            self.writes_with(st, callee, args, why);
        }
        let Some(sig) = self.sig_of(callee, args) else {
            self.args_used(st, at, args);
            self.say(
                codes::UNFOLLOWED,
                at.span,
                "a call of what has no signature".into(),
                Told::Lost,
            );
            if let Some(to) = to {
                let lost = set(vec![View::of(self.places.lost())]);
                self.gives_everywhere(st, to, &lost);
            }
            return;
        };
        let bind = self.bind(&sig, args);
        self.args_used(st, at, args);

        // What it ends, each with the parameter that names it.
        let mut kills = self.killed(st, &sig, &bind);
        for i in 0..kills.len() {
            for other in self.by_another_handle(kills[i].2) {
                kills.push((None, kills[i].1, other, Vec::new()));
            }
        }
        self.apart(st, at, &bind, &kills, By::Clause);
        // No clause says which comes first, so what it keeps may be of what it then ends.
        self.sent(st, at, &sig, &bind);
        self.lends(st, at, &sig, &bind, || {
            self.program.run_by(self.body, self.steps, callee, args)
        });
        self.walked_down(st, at, &sig, &bind);
        let at = At { in_order: self.keeps_order(&sig), ..at };
        for (_, kind, q, _) in &kills {
            self.happens(st, at, *kind, *q, "a call ends what it is in");
        }
        self.handled(st, at, &sig, &bind);
        self.call_runs(st, at, callee, args, &bind, &kills);
        self.frees(st, at, &sig, &bind);

        let Some(to) = to else { return };
        let made = self.places.name(to);
        let slots = self.slots_at(made);
        let opened = self.opened(st, &sig, &bind, &self.places.ty(made));
        if let Some(views) = opened.clone().filter(|_| !self.is_perhaps_shared(&sig)) {
            self.store(st, made, views, true);
            return;
        }
        // What it was given by value, the call has dropped by the time it returns, or it is in
        // what it gives. What was got from a view struct with a `drop` there ended with it.
        let given: Vec<Place> = (bind.all())
            .filter(|a| {
                self.types.drop_reads(&self.places.ty(*a)) || {
                    self.types.may_be_guard(&self.places.ty(*a))
                }
            })
            .collect();
        let results: Vec<Set> = (slots.iter().enumerate())
            .map(|(i, (slot, s))| {
                let views = self.result(st, at, &sig, &bind, &s.ty, (*slot, made), i as u32);
                let views = match callee {
                    Callee::Loop("get") => self.of_this_pass(at.site, to, views),
                    _ => views,
                };
                let views = match (&s.ty, s.hops.last()) {
                    (Ty::Fn { .. }, Some(&WRITTEN)) => self.may_be_written(st, &bind, views),
                    _ => views,
                };
                match why {
                    Why::Index => self.indexed(at, &sig, views),
                    _ => views,
                }
            })
            .collect();
        self.forget(st, made);
        for ((slot, _), views) in slots.iter().zip(results) {
            // A view in such a view struct of the result's own is one that moved there with it.
            let own = !self.lenders(*slot).is_empty();
            let views = views.iter().filter(|v| !own || !v.lender || !given.contains(&v.at));
            self.store(st, *slot, set(views.copied().collect()), false);
        }
        if let Some(views) = opened {
            self.store(st, made, views, false);
        }
        if matches!(callee, Callee::Loop("get")) {
            self.pass_is_given(st, at, to);
        }
        for a in given {
            self.happens(st, at, Kind::Gone, a, "it was given to a call, which dropped it");
        }
    }

    /// What a function was given only to read, no closure that it gives back writes.
    fn may_be_written(&self, st: &mut State, bind: &Bind, views: Set) -> Set {
        let mut given = Vec::new();
        for p in bind.all().chain(bind.env.iter().copied()) {
            given.extend(self.reach(st, p));
        }
        let is_read = |v: &View| {
            let (r, h) = self.places.path(v.at);
            let meets = |q: Place| {
                let (qr, qh) = self.places.path(q);
                !matches!(meet((qr, &qh), (r, &h)), Lie::Apart)
            };
            let mut its = given.iter().filter(|(q, _)| meets(*q)).peekable();
            its.peek().is_some() && its.all(|(_, writes)| !writes)
        };
        let kept: Vec<View> = views.iter().filter(|v| !is_read(v)).copied().collect();
        match kept.is_empty() {
            true => self.forever(),
            false => set(kept),
        }
    }

    /// Every slot of `to` has `views`.
    pub(super) fn gives_everywhere(&self, st: &mut State, to: NameId, views: &Set) {
        let to = self.places.name(to);
        self.forget(st, to);
        for (slot, _) in self.slots_at(to) {
            self.store(st, slot, views.clone(), false);
        }
    }

    /// The place of each argument's value, by the parameter it is for.
    pub(super) fn bind(&self, sig: &Sig, args: &[NameId]) -> Bind {
        let mut places = args.iter().map(|a| self.places.name(*a));
        let env = if sig.through_value { places.next().into_iter().collect() } else { Vec::new() };
        let this = match sig.sig.takes_self {
            Some(_) => places.next(),
            None => None,
        };
        let rest: Vec<Place> = places.collect();
        let count = sig.sig.params.len();
        let mut params = vec![Vec::new(); count];
        if rest.len() == count {
            for (i, p) in rest.into_iter().enumerate() {
                params[i].push(p);
            }
        } else if count > 0 {
            // A pack's parameter has several, or none: the one that is a tuple of them.
            let pack = (sig.sig.params.iter())
                .position(|p| {
                    dz_hir::ty::pack_entry(&p.ty).is_some() || matches!(p.ty, Ty::Tuple(_))
                })
                .unwrap_or(count - 1);
            let after = count - 1 - pack;
            for (i, p) in rest.iter().enumerate() {
                let to = if i < pack {
                    i
                } else if i + after >= rest.len() {
                    count - (rest.len() - i)
                } else {
                    pack
                };
                params[to].push(*p);
            }
        }
        Bind { this, params, env }
    }

    /// A pointer that a recipe says the call frees (`frees`, spec §15.1) is not one after it, where it
    /// was: what refers to that place would read it.
    fn frees(&self, st: &mut State, at: At<'_>, sig: &Sig, bind: &Bind) {
        let Some(i) = sig.sig.params.iter().position(|p| p.frees) else { return };
        for arg in bind.params.get(i).into_iter().flatten() {
            let Root::Name(n) = self.places.root_of(*arg) else { continue };
            let ops = self.steps.blocks.iter().flat_map(|b| &b.instrs);
            let from = ops.filter_map(|i| match &i.op {
                Op::Read { to, place, .. } if *to == n => Some(place),
                _ => None,
            });
            for place in from {
                let why = self.reason(at.site, "a call freed the pointer that was there");
                for v in self.place_of(st, at, place).iter().filter(|v| !v.lender) {
                    self.freed_at(st, v.at, place.root, why);
                }
            }
        }
    }

    /// Each argument is used, and everything it leads to: the callee may read any of it.
    pub(super) fn args_used(&self, st: &mut State, at: At<'_>, args: &[NameId]) {
        for n in args.iter().filter(|n| !self.is_literal(**n)) {
            self.uses(st, at, *n);
            for (_, held) in self.reached(st, self.places.name(*n)) {
                self.used(at, &held);
            }
        }
    }

    /// What the call's `kills` ends: the argument it is reached through, and the event, with the
    /// slots on the way to it.
    fn killed(
        &self,
        st: &mut State,
        sig: &Sig,
        bind: &Bind,
    ) -> Vec<(Option<Place>, Kind, Place, Vec<Place>)> {
        let mut out = Vec::new();
        if sig.sig.kills_unknown {
            // C says nothing: all it can reach through what it may write to. A `const` method of C++'s
            // changes nothing of its object (T-0966).
            let is_const = sig.sig.takes_self.is_some() && !sig.sig.is_mut;
            let is_read = |arg: Place| is_const && bind.this == Some(arg);
            for (arg, written) in self.args_written(sig, bind) {
                if is_read(arg) {
                    continue;
                }
                let found = self.all_beneath(st, sig, arg, written);
                out.extend(found.into_iter().map(|(k, q, via)| (Some(arg), k, q, via)));
            }
        }
        for path in &sig.sig.kills {
            let named = self.named(st, sig, bind, path);
            for n in named {
                let through = n.via.first().and_then(|slot| self.arg_of(bind, *slot));
                for (kind, q, via) in self.kills_of(st, sig, &n) {
                    out.push((through, kind, q, via));
                }
            }
        }
        out
    }

    /// What the program's handlers end of its statics, where the callee says that it calls them (spec
    /// §3.1). In a library, which does not know whose they are, that is all that any static holds.
    fn handled(&self, st: &mut State, at: At<'_>, sig: &Sig, bind: &Bind) {
        let mut todo = sig.runs.clone();
        let mut done: Vec<(dz_resolve::SymbolId, Ty)> = Vec::new();
        while let Some((event, of)) = todo.pop() {
            if done.contains(&(event, of.clone())) {
                continue;
            }
            done.push((event, of.clone()));
            let mut kills = Vec::new();
            let is_known = !of.has_params();
            if is_known {
                let methods = self.table().struct_sig(event).map(|t| t.method_keys.clone());
                for m in methods.unwrap_or_default() {
                    let Some(handler) = self.handler_sig(event, &of, &m) else { continue };
                    for path in &handler.sig.kills {
                        let of_static = (self.clause(&handler, path).ok())
                            .is_some_and(|tie| matches!(tie.root, ties::Root::Static(_)));
                        if of_static {
                            for n in self.named(st, &handler, &Bind::default(), path) {
                                let found = self.kills_of(st, &handler, &n);
                                kills
                                    .extend(found.into_iter().map(|(k, q, via)| (None, k, q, via)));
                            }
                        }
                    }
                    todo.extend(handler.runs.iter().cloned());
                }
            } else {
                for q in self.places.statics() {
                    kills.push((None, Kind::Written, q, Vec::new()));
                    let found = self.all_beneath(st, sig, q, q);
                    kills.extend(found.into_iter().map(|(k, q, via)| (None, k, q, via)));
                }
            }
            self.apart(st, at, bind, &kills, By::Clause);
            // Whoever calls a library's function that may run a handler is told so by its bound.
            let at = At { vouched: at.vouched || !is_known, ..at };
            for (_, kind, q, _) in &kills {
                self.happens(st, at, *kind, *q, "a handler of the program's ends what it is in");
            }
        }
    }

    /// The argument whose value has the slot `slot`.
    fn arg_of(&self, bind: &Bind, slot: Place) -> Option<Place> {
        let root = self.places.root_of(slot);
        bind.all().find(|a| self.places.root_of(*a) == root)
    }

    /// Memory that a clause ends may be reached through the argument it is named by and no other,
    /// at any depth (`DZ0420`): the callee takes its parameters to be apart.
    pub(super) fn apart(
        &self,
        st: &mut State,
        at: At<'_>,
        bind: &Bind,
        kills: &[(Option<Place>, Kind, Place, Vec<Place>)],
        by: By<'_>,
    ) {
        let told = |killed| match by {
            By::Handle(run) => {
                Told::AliasedByHandle { killed, by_value: matches!(run, Run::Value(_)) }
            }
            By::Clause => Told::Aliased { killed },
            By::C => Told::AliasedByC { killed },
        };
        let kills: Vec<_> = kills.iter().filter(|(_, k, q, _)| self.is_event(*k, *q)).collect();
        if kills.is_empty() || !self.telling.get() {
            return;
        }
        for arg in bind.all() {
            for (slot, held) in self.reached(st, arg) {
                for (through, kind, q, via) in &kills {
                    let (kr, kh) = self.places.path(*q);
                    let (sr, sh) = self.places.path(slot);
                    // On the way there, or got to through it.
                    let on_the_way = via.contains(&self.places.slot(slot))
                        || matches!(meet((kr, &kh), (sr, &sh)), Lie::Under(_));
                    if *through == Some(arg) && on_the_way {
                        continue;
                    }
                    let ends_it = |v: &View| {
                        let (vr, vh) = self.places.path(v.at);
                        super::ends::ends_lender((kr, &kh), (vr, &vh))
                    };
                    if *kind != Kind::Memory && held.iter().any(|v| v.lender && ends_it(v)) {
                        let what = "the call ends what lent another argument its view";
                        self.say(
                            codes::USE_AFTER_KILL,
                            at.span,
                            what.into(),
                            told(self.spelled(*q)),
                        );
                    }
                    for v in held.iter().filter(|v| !v.lender && v.dead == 0) {
                        if self.reaches_killed(*kind, *q, v.at) {
                            self.say(
                                codes::ALIASED_KILL,
                                at.span,
                                format!(
                                    "the call ends what is at {}, and another argument leads to \
                                     it at {}",
                                    self.places.show(*q),
                                    self.places.show(v.at)
                                ),
                                told(self.spelled(*q)),
                            );
                        }
                    }
                }
            }
        }
    }

    /// Whether what `kind` at `q` ends may be reached at `p`: something there, or under it, ends.
    fn reaches_killed(&self, kind: Kind, q: Place, p: Place) -> bool {
        if self.places.root_of(q) != self.places.root_of(p) {
            return false;
        }
        let ((qr, qh), (pr, ph)) = (self.places.path(q), self.places.path(p));
        if ends(kind, (qr, &qh), (pr, &ph)) {
            return true;
        }
        match meet((qr, &qh), (pr, &ph)) {
            Lie::Apart => false,
            // It leads to what holds it, or to the value itself.
            Lie::Above | Lie::Perhaps(_) => true,
            Lie::Under(_) => self.lets_go(p),
        }
    }

    /// `sends a to b`: what `a` holds and is a view of goes into each slot at `b` it may be in.
    fn sent(&self, st: &mut State, at: At<'_>, sig: &Sig, bind: &Bind) {
        for (i, send) in sig.sig.sends.iter().enumerate() {
            let from = self.sent_from(st, sig, bind, &send.what);
            let mut to = Vec::new();
            for n in self.targets(st, sig, bind, &send.to) {
                self.lent_from(st, n, &mut to);
            }
            let slots = to.iter().flat_map(|p| self.slots_at(p.0));
            for (j, (slot, s)) in slots.collect::<Vec<_>>().into_iter().enumerate() {
                let part = 1000 + 256 * i as u32 + j as u32;
                let mut views = Vec::new();
                for (place, own) in &from {
                    let mut done = Done::default();
                    let want = Want::new(&s.ty, (at.site, part));
                    self.views_from(st, *place, *own, &want, &mut done, &mut views);
                }
                // What was given by value is itself the view that is there now: it moved.
                if !self.lenders(slot).is_empty() {
                    let moved = |v: &View| v.lender && from.iter().any(|(p, _)| p.0 == v.at);
                    views.retain(|v| !moved(v));
                }
                if !views.is_empty() {
                    let views = set(views);
                    self.kept_views(st, at, slot, &views);
                    self.store(st, slot, views, false);
                }
            }
        }
    }

    /// Each place that the end of a `sends` names: what the parameter refers to, and where that
    /// is a view, what it is of as well; with each as the signature writes it.
    pub(super) fn targets(
        &self,
        st: &mut State,
        sig: &Sig,
        bind: &Bind,
        path: &dz_ast::TiePath,
    ) -> Vec<(Place, Place)> {
        let Ok(tie) = self.clause(sig, path) else { return Vec::new() };
        if let ties::Root::Static(sym) = tie.root {
            let at = self.static_place(sym);
            return vec![(at, at)];
        }
        let lost = |n: (Place, Place)| if sig.any_body { (n.0, self.places.lost()) } else { n };
        if let Some((last, first)) = path.steps.split_last() {
            let mut out = self.written_at(st, sig, bind, path);
            // A tie names what its fields view; what is sent to it goes in those fields.
            if let dz_ast::TieStep::Tie(name) = last {
                let of = dz_ast::TiePath { steps: first.to_vec(), ..path.clone() };
                for (p, written) in self.targets(st, sig, bind, &of) {
                    let fields = self.tie_fields(st, p, &name.name).into_iter();
                    let same = self.tie_fields(st, written, &name.name);
                    let same = same.into_iter().chain(std::iter::repeat(written));
                    out.extend(fields.zip(same).filter(|(f, _)| !self.slots_at(*f).is_empty()));
                }
            }
            return out.into_iter().map(lost).collect();
        }
        let args = self.args_written(sig, bind).into_iter().filter(|(a, _)| match tie.root {
            ties::Root::Param(i) => bind.params.get(i).is_some_and(|p| p.contains(a)),
            _ => bind.this == Some(*a),
        });
        let mut out = Vec::new();
        for (arg, written) in args.collect::<Vec<_>>() {
            let found = self.followed(st, &set(vec![View::of(arg)]), &mut Vec::new());
            let written = match self.places.ty(arg) {
                Ty::Ref { .. } => self.written_through(written),
                _ => written,
            };
            out.extend(found.iter().filter(|v| !v.lender).map(|v| (v.at, written)));
        }
        out
    }

    /// `p`, and each place that what is there leads to by a view that lets it be written.
    /// Each with what it is in the types as the signature writes them.
    fn lent_from(
        &self,
        st: &mut State,
        (p, written): (Place, Place),
        out: &mut Vec<(Place, Place)>,
    ) {
        if self.places.is_outside(p) || out.iter().any(|o| o.0 == p) || out.len() > 64 {
            return;
        }
        out.push((p, written));
        for (slot, s) in self.slots_at(p) {
            let here = self.written_under(p, written, slot);
            if !super::clauses::changes(&s.ty) || self.is_unwritten(here) {
                continue;
            }
            let to = self.written_through(here);
            for v in self.load(st, slot).iter().filter(|v| !v.lender) {
                self.lent_from(st, (v.at, to), out);
            }
        }
    }

    /// What a `sends` hands over: of a parameter taken by value, the views in it; of what one
    /// refers to, or of a static, it may be a view of the thing itself too.
    pub(super) fn sent_from(
        &self,
        st: &mut State,
        sig: &Sig,
        bind: &Bind,
        what: &dz_ast::TiePath,
    ) -> Vec<((Place, Place), Own)> {
        if let (true, Ok(tie)) = (what.steps.is_empty(), self.clause(sig, what)) {
            match tie.root {
                ties::Root::Param(i) => {
                    let given = bind.params.get(i).cloned().unwrap_or_default();
                    let args = self.args_written(sig, bind).into_iter();
                    return args.filter(|a| given.contains(&a.0)).map(|a| (a, Own::No)).collect();
                }
                ties::Root::SelfValue | ties::Root::Static(_) => {}
            }
        }
        let found = self.named(st, sig, bind, what).into_iter();
        let written = |n: &Named| if sig.any_body { self.places.lost() } else { n.written };
        found.map(|n| ((n.at, written(&n)), Own::Any)).collect()
    }

    /// A callee that is lent a value with views may leave each anywhere under what it, or another
    /// view it is led to by that value, was of: `cur = cur.next` in a method needs no clause.
    fn walked_down(&self, st: &mut State, at: At<'_>, sig: &Sig, bind: &Bind) {
        for (i, arg) in self.args_written(sig, bind).into_iter().enumerate() {
            let mut lent = Vec::new();
            self.lent_from(st, arg, &mut lent);
            // Its own copy of the value is the callee's, and goes with it.
            lent.retain(|p| p.0 != arg.0);
            // Those of one type may be one after another of a chain, which is one place to the
            // callee (`Walk::caller`).
            let one = |a: Place, b: Place| {
                a == b
                    || self.places.memory(a) == self.places.memory(b)
                        && self.types.alike(&self.places.ty(a), &self.places.ty(b))
            };
            for (j, (to, to_written)) in lent.iter().enumerate() {
                let from: Vec<(Place, Slot, Place)> = (lent.iter().filter(|p| one(p.0, *to)))
                    .flat_map(|(p, written)| {
                        let slots = self.slots_at(*p).into_iter();
                        slots.map(move |(s, slot)| (s, slot, self.written_under(*p, *written, s)))
                    })
                    .collect();
                // A plain struct's own methods are written for any type its parameters may be, so
                // they move the views it holds about, and look into none.
                let looks_in = match (self.places.ty(*to), sig.owner) {
                    (Ty::Named { sym, .. }, Some(owner)) => {
                        self.table().is_view_struct(sym)
                            || !self.table().with_bases(sym).contains(&owner)
                    }
                    _ => true,
                };
                for (k, (slot, s)) in self.slots_at(*to).into_iter().enumerate() {
                    let part = 100_000 + 10_000 * i as u32 + 100 * j as u32 + k as u32;
                    let mut more = Vec::new();
                    let (mut done, mut followed) = (Done::shared(), HashSet::new());
                    // One of another type is no step of a walk: a clause says that it is sent.
                    let here = self.written_under(*to, *to_written, slot);
                    for (other, _, written) in from.iter().filter(|f| {
                        self.may_go(&s, &f.1) && !self.is_out_of_reach(&sig.sig, here, f.2)
                    }) {
                        let through = self.written_through(*written);
                        for h in self.load(st, *other).iter().filter(|h| !h.lender) {
                            if *other != slot {
                                done.dead = 0;
                                done.find(*h, &mut more);
                            }
                            // The slots of a chain hold the same views, and one followed twice finds
                            // the same again.
                            if !looks_in || !followed.insert((h.at, through, h.dead)) {
                                continue;
                            }
                            done.dead = h.dead;
                            let is = (!sig.any_body).then(|| self.places.ty(here));
                            let want = Want { written: is, ..Want::new(&s.ty, (at.site, part)) };
                            let to = (h.at, through);
                            self.views_from(st, to, Own::ByType, &want, &mut done, &mut more);
                        }
                    }
                    if !more.is_empty() {
                        self.store(st, slot, set(more), false);
                    }
                }
            }
        }
    }

    /// Whether a method may leave in the slot `to` what was in `from`, saying nothing of it. One of
    /// another type is no step of a walk. A `&T` is pointed at one thing for as long as what it is
    /// in is that value, since `=` writes what it refers to; and what is one after another of a
    /// chain has it at one place in each.
    pub(super) fn may_go(&self, to: &Slot, from: &Slot) -> bool {
        self.types.may_be(&to.ty, &from.ty)
            && (!matches!(to.ty, Ty::Ref { .. }) || to.hops == from.hops)
    }

    /// What a slot of the result, a view of type `want`, may be of.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn result(
        &self,
        st: &mut State,
        at: At<'_>,
        sig: &Sig,
        bind: &Bind,
        want: &Ty,
        slot: (Place, Place),
        part: u32,
    ) -> Set {
        let mut out = Vec::new();
        let mut written =
            self.written_under(slot.1, self.places.declared(&sig.written_ret), slot.0);
        let mut whole = self.open_at(written).filter(|_| !sig.any_body && self.is_closed(written));
        let mut is_given = whole.as_ref().is_some_and(|t| self.is_only_given(sig, t));
        let spelled = self.spelled_out(sig);
        let mut sig = sig;
        for more in std::iter::once(sig).chain(spelled.as_deref()) {
            if is_given || more.any_body {
                break;
            }
            let here = self.written_under(slot.1, self.places.declared(&more.written_ret), slot.0);
            // A `&` of a view is the view (T-0449), so a `&V` where `V` is one is that `V` itself.
            let is_itself =
                lends_view(want) && matches!(self.places.ty(here), Ty::Ref { mutable: false, .. });
            let through = is_itself.then(|| self.written_through(here));
            for w in std::iter::once(here).chain(through) {
                let open = self.open_at(w).filter(|_| self.is_closed(w));
                if open.as_ref().is_some_and(|t| self.is_only_given(more, t)) {
                    (written, whole, is_given, sig) = (w, open, true, more);
                    break;
                }
            }
        }
        let written = (!sig.any_body).then(|| self.places.ty(written));
        let is_made = sig.held && !self.has_no_other(sig, want);
        let is_asked = self.is_asked(sig);
        let key = (at.site, part);
        let want = &Want { ty: want, written, whole, is_given, is_made, is_asked, key };
        let (mut says, mut found) = (false, false);
        if let Some(made) = &sig.makes {
            // A constructor's `into @t` says which argument fills which tie.
            for (n, by_param) in self.filled(st, sig, bind, slot) {
                says = true;
                self.taken_in(st, n, by_param, want, &mut out);
            }
            let into = sig.sig.params.iter().any(|p| p.into.is_some());
            // A view struct's own body keeps nothing that no `into` says (D-0155).
            let says_all = sig.held
                && matches!(made, Ty::Named { sym, .. } if self.table().is_view_struct(*sym));
            if !says && !into && !says_all {
                // A struct that says of none: any argument may be in any part of it.
                for arg in self.args_written(sig, bind) {
                    self.taken_in(st, arg, Own::No, want, &mut out);
                }
            }
            if sig.held && !super::slots::is_open(want.ty) {
                // The argument's own bytes, and not what it owns, which a caller cannot tell. A value
                // of a type parameter is moved on by its own methods alone, as a caller takes it.
                for v in &mut out {
                    if let Some((up, Hop::Under(n))) = self.places.parent(v.at) {
                        v.at = self.places.child(up, Hop::Within(n), None);
                    }
                }
            }
            return match out.is_empty() {
                // It was given no view that could be there.
                true => self.forever(),
                false => set(out),
            };
        }
        let elided = self.elided(sig, bind);
        for path in sig.sig.ret_ties.iter().chain(&sig.sig.ret_home).chain(&elided) {
            says = true;
            let named = self.named(st, sig, bind, path);
            found |= !named.is_empty();
            let before = out.len();
            let mut is_there = Vec::new();
            for n in &named {
                let (views, own) = self.views_of(st, n, want, sig, bind);
                out.extend(views);
                is_there.extend(own.then(|| n.clone()));
            }
            if out.len() == before && !want.is_given {
                out.extend(self.under_all(&is_there, want));
            }
        }
        if !says {
            // With no `in`, any of its inputs, wherever.
            let mut any = false;
            for arg in self.args_written(sig, bind) {
                any |= !self.types.slots(&self.places.ty(arg.0), false).is_empty();
                self.taken_in(st, arg, Own::No, want, &mut out);
            }
            if !any {
                // One that takes no view gives a view of what its closure captured.
                for p in self.captured(st, &bind.env) {
                    self.taken_in(st, (p, self.places.lost()), Own::ByType, want, &mut out);
                }
            }
            if !any && out.is_empty() {
                // It was given nothing that lasts less than the program.
                return self.forever();
            }
            if sig.sig.kills_unknown || sig.sig.has_body && sig.sig.text_unsafe.is_some() {
                out.push(View::of(self.places.vouched()));
            }
            if out.is_empty() {
                // A body may give a view of what it was given, or one that nothing ends, and is
                // held to that (`Walk::returns`): nothing it was given has any.
                return self.forever();
            }
        }
        if out.is_empty() && found {
            // What it names holds no such view, so the one given is one nothing ends.
            return self.forever();
        }
        if out.is_empty() {
            return set(vec![View::of(self.nothing_known(slot.0))]);
        }
        set(out)
    }

    /// The `in self` that an implementation's method may leave out where nothing else it is given
    /// has a view. A view struct is then what it views, and what is in it has to be said.
    fn elided(&self, sig: &Sig, bind: &Bind) -> Option<dz_ast::TiePath> {
        let has_views = |p: &Place| !self.types.slots(&self.places.ty(*p), false).is_empty();
        let this = self.places.ty(bind.this?);
        let is_view =
            matches!(this.peeled(), Ty::Named { sym, .. } if self.table().is_view_struct(*sym));
        let is_it = sig.sig.ret_ties.is_empty()
            && sig.sig.ret_home.is_empty()
            && !sig.sig.kills_unknown
            && is_view
            && !bind.params.iter().flatten().any(has_views);
        let name = |name: &str| dz_ast::Ident { span: Span::DUMMY, name: name.into() };
        is_it.then(|| dz_ast::TiePath {
            span: Span::DUMMY,
            module: Vec::new(),
            root: name("self"),
            steps: Vec::new(),
        })
    }

    /// `env`, and each place that a function value there, or in one of those, has a view of.
    fn captured(&self, st: &mut State, env: &[Place]) -> Vec<Place> {
        let mut out = env.to_vec();
        let mut i = 0;
        while i < out.len() && out.len() < 64 {
            for (slot, s) in self.slots_at(out[i]) {
                if !matches!(s.ty, Ty::Fn { .. }) {
                    continue;
                }
                for v in self.load(st, slot).iter() {
                    if !v.lender && !out.contains(&v.at) {
                        out.push(v.at);
                    }
                }
            }
            i += 1;
        }
        out
    }

    fn taken_in(
        &self,
        st: &mut State,
        arg: (Place, Place),
        own: Own,
        want: &Want<'_>,
        out: &mut Vec<View>,
    ) {
        self.views_from(st, arg, own, want, &mut Done::default(), out);
    }

    /// The arguments whose `into @t` fills the tie that `slot`, a place in what a constructor
    /// makes, is under.
    fn filled(
        &self,
        st: &mut State,
        sig: &Sig,
        bind: &Bind,
        (slot, whole): (Place, Place),
    ) -> Vec<((Place, Place), Own)> {
        let mut out = Vec::new();
        let (qr, qh) = self.places.path(slot);
        let args = self.args_written(sig, bind);
        for (i, p) in sig.sig.params.iter().enumerate() {
            let Some(into) = &p.into else { continue };
            let value = match self.places.ty(whole) {
                Ty::Fallible(_) => self.places.child(whole, Hop::Ok, None),
                _ => whole,
            };
            let fills = self.tie_fields(st, value, &into.name).into_iter().any(|t| {
                let (tr, th) = self.places.path(t);
                !matches!(meet((tr, &th), (qr, &qh)), Lie::Apart | Lie::Above)
            });
            if fills {
                let given = args.iter().filter(|(a, _)| bind.params[i].contains(a));
                out.extend(given.map(|a| (*a, Own::No)));
            }
        }
        out
    }

    /// The fields of the value at `p` that the tie `name` starts at.
    fn tie_fields(&self, _st: &mut State, p: Place, name: &str) -> Vec<Place> {
        let Ty::Named { sym, .. } = self.places.ty(p) else { return Vec::new() };
        let mut out = Vec::new();
        for tie in ties::tie_decls(self.table(), sym) {
            if tie.name.as_deref() == Some(name) {
                for path in &tie.paths {
                    let hop = Hop::Field(path.root.name.as_str().into());
                    out.push(self.places.child(p, hop, None));
                }
            }
        }
        out
    }

    /// `xs[i]` of one of `std`'s containers is the element `i` is, where the index is known; a
    /// type's own `index` may give one for any two (D-0272).
    fn indexed(&self, at: At<'_>, sig: &Sig, views: Set) -> Set {
        let is_std =
            sig.owner.is_some_and(|o| self.places.res.symbol(o).module == self.places.res.prelude);
        let Some(element) = at.instr.and_then(|i| i.index).filter(|_| is_std) else { return views };
        let known = views.iter().map(|v| match self.places.parent(v.at) {
            Some((up, Hop::Element(Element::Any))) if !v.lender => {
                let (ty, memory) = (self.places.ty(v.at), self.places.memory(v.at));
                let hop = Hop::Element(element);
                View { at: self.places.child(up, hop, Some((&ty, memory))), ..*v }
            }
            // A run from the first of them on counts them as what it is of does.
            Some((up, Hop::Range)) if element == Element::Literal(0) && self.places.memory(up) => {
                View { at: up, ..*v }
            }
            _ => *v,
        });
        set(known.collect())
    }

    /// What of `views` the body may keep in the slot at `slot` ([`Walk::kept`]).
    pub(super) fn kept_views(&self, st: &mut State, at: At<'_>, slot: Place, views: &Set) {
        if matches!(self.places.root_of(slot), Root::Caller(_) | Root::Static(_)) {
            self.keeps(st, at, slot, views);
        }
    }
}
