//! The value an `Rc` keeps (spec §14.5). It is reached through a guard, a strong handle that keeps it
//! there and that every view got so ends with; and it is one place, whichever handle leads to it, so
//! what ends through one is ended for a view got through another. What a call, a drop or a copy ends
//! there no signature says: [`super::program::Program`] works it out.

use dz_diag::codes;
use dz_hir::ty::Ty;
use dz_hir::Body;

use super::callee::Sig;
use super::calls::By;
use super::clauses::Bind;
use super::ends::Kind;
use super::place::{Place, Root};
use super::program::{as_anywhere, Does, Program, Run, Shared};
use super::state::{set, Set, State, View};
use super::{At, Told, Walk};
use crate::steps::{Callee, Ending, NameId, Old, Op, Steps};

impl Walk<'_> {
    /// What the body itself does to the values handles keep.
    pub fn gathered(steps: &Steps, body: &Body, program: &Program<'_>) -> Does {
        let walk = Walk::new(steps, body, program);
        walk.gathering.set(true);
        walk.run();
        let shared = walk.shared.borrow();
        let of = |q: Place| {
            let (root, hops) = walk.places.path(q);
            let Root::Shared(n) = root else { unreachable!("only those are kept") };
            (shared[n as usize].0.clone(), as_anywhere(&hops))
        };
        let mut out = Does::default();
        for (kind, q) in walk.ended.borrow().iter() {
            let (of, hops) = of(*q);
            out.ends.push((*kind, of, hops));
        }
        out.looks.extend(walk.looked.borrow().iter().map(|p| of(*p)));
        out.writes.extend(walk.wrote.borrow().iter().map(|p| of(*p)));
        let mut one_of_each = Does::default();
        one_of_each.add(&out);
        one_of_each
    }

    /// The place that the values `of` are, each a `value`.
    pub(super) fn shared_place(&self, of: Shared, value: &Ty) -> Place {
        let mut shared = self.shared.borrow_mut();
        let n = shared.iter().position(|(s, _)| *s == of).unwrap_or(shared.len());
        let at = self.places.root(Root::Shared(n as u32), value, false);
        if n == shared.len() {
            shared.push((of, at));
        }
        at
    }

    /// What the pointer that a handle gives to its value is of, where this is that call: the value,
    /// for as long as the handle asked is there, and that is the guard. None where it is none.
    pub(super) fn opened(&self, st: &mut State, sig: &Sig, bind: &Bind, given: &Ty) -> Option<Set> {
        let counted = &self.program.counted;
        let owner = sig.owner?;
        let is_asked = [counted.rc, counted.weak, counted.nullable].contains(&Some(owner));
        if sig.name != "ptr" || !is_asked {
            return None;
        }
        let mut of = counted.handle(sig.self_ty.as_ref()?)?;
        if let (Root::Name(n), false) =
            (self.places.root_of(bind.this?), self.is_perhaps_shared(sig))
        {
            of.births = self.program.births_of(&self.body.owner, n);
        }
        let value = match (&of.handle, given) {
            (Ty::Named { args, .. }, _) => args.first()?.clone(),
            (_, Ty::Ptr { inner, .. }) => (**inner).clone(),
            _ => Ty::Error,
        };
        let at = self.shared_place(of, &value);
        let asked = set(vec![View::of(bind.this?)]);
        let by = self.followed(st, &asked, &mut Vec::new());
        let lent = by.iter().map(|v| View { lender: true, ..*v });
        Some(set(lent.chain([View::of(at)]).collect()))
    }

    /// The same place in each other root of a handle's value that may be of the value `q` is in.
    pub(super) fn by_another_handle(&self, q: Place) -> Vec<Place> {
        let Root::Shared(n) = self.places.root_of(q) else { return Vec::new() };
        let hops = self.places.path(q).1;
        let shared = self.shared.borrow();
        let of = &shared[n as usize].0;
        let others = shared.iter().enumerate().filter(|(i, _)| *i != n as usize);
        let met = others.filter(|(_, (s, _))| self.program.may_meet(of, s));
        met.map(|(_, (_, root))| {
            hops.iter().fold(*root, |p, h| self.places.child(p, h.clone(), None))
        })
        .collect()
    }

    /// Whether the values of the root `n` are of a type not known here, which may be no handle's.
    pub(super) fn is_perhaps_shared(&self, sig: &Sig) -> bool {
        sig.self_ty.as_ref().is_some_and(super::slots::is_open)
    }

    /// `run` runs, given `bind`: what it ends in the values handles keep may be reached through
    /// nothing it is given (`DZ0420`), and ends.
    pub(super) fn runs(&self, st: &mut State, at: At<'_>, run: &Run, bind: &Bind) {
        if self.is_past_all_runs() {
            return;
        }
        if self.program.does(run).into_c {
            self.runs_c(st, at, bind, self.program.is_c(run));
        }
        let shared = self.shared.borrow().clone();
        let mut ends: Vec<(Option<Place>, Kind, Place, Vec<Place>)> = Vec::new();
        for (kind, of, hops) in self.program.does(run).ends.iter() {
            for (_, root) in shared.iter().filter(|(s, _)| self.program.may_meet(s, of)) {
                let q = hops.iter().fold(*root, |p, h| self.places.child(p, h.clone(), None));
                if self.is_event(*kind, q) && !ends.iter().any(|e| (e.1, e.2) == (*kind, q)) {
                    ends.push((None, *kind, q, Vec::new()));
                }
            }
        }
        self.apart(st, at, bind, &ends, By::Handle(run));
        for (_, kind, q, _) in ends {
            self.event(
                st,
                kind,
                q,
                self.reason(at.site, "what this runs ends it, through an `Rc`"),
            );
            if kind == Kind::Memory {
                self.moved_about(st, q);
            }
        }
    }

    /// Whether nothing here can end by what no signature says: no view is of what a handle keeps, and
    /// the program has no global of C's that matters.
    fn is_past_all_runs(&self) -> bool {
        self.gathering.get()
            || self.shared.borrow().is_empty() && self.program.c_globals().is_empty()
    }

    /// C's code runs, given `bind`, and may write any global of C's: what is in one ends, and so does
    /// what is in memory of the caller's that may be one. What C itself is given, `is_c`, it answers for.
    fn runs_c(&self, st: &mut State, at: At<'_>, bind: &Bind, is_c: bool) {
        let globals = self.program.c_globals();
        if globals.is_empty() {
            return;
        }
        for arg in bind.all() {
            self.reached(st, arg);
        }
        let types: Vec<Ty> =
            globals.iter().map(|g| crate::ties::static_ty(self.table(), *g)).collect();
        let mut roots: Vec<Place> = globals.iter().map(|g| self.static_place(*g)).collect();
        for v in st.slots.iter().flat_map(|(_, held)| held.iter()) {
            let root = self.places.above(v.at)[0];
            if !matches!(self.places.root_of(root), Root::Caller(_)) || roots.contains(&root) {
                continue;
            }
            let seen = (self.places.ty(root), self.places.memory(root));
            // An object of a trait is one of C's only where a type of C's has an `impl` of it.
            if !self.program.may_be_c_s(&seen.0) {
                continue;
            }
            if types.iter().any(|t| self.types.holds(&(t.clone(), false), &seen)) {
                roots.push(root);
            }
        }
        roots.sort_unstable();
        let ends: Vec<_> = roots.iter().map(|q| (None, Kind::Changed, *q, Vec::new())).collect();
        if !is_c {
            self.apart(st, at, bind, &ends, By::C);
        }
        for q in roots {
            let why = self.reason(at.site, "what this runs goes into C, which may write it");
            self.event(st, Kind::Changed, q, why);
        }
    }

    /// The same of a call, of all it runs.
    pub(super) fn call_runs(
        &self,
        st: &mut State,
        at: At<'_>,
        callee: &Callee,
        args: &[NameId],
        bind: &Bind,
        kills: &[(Option<Place>, Kind, Place, Vec<Place>)],
    ) {
        if self.is_past_all_runs() {
            return;
        }
        // What a closure captured it reads as it reads what it is given.
        let mut bind = bind.clone();
        bind.params.push(std::mem::take(&mut bind.env));
        for run in self.program.run_by(self.body, self.steps, callee, args) {
            self.looks(at, &run, kills);
            self.runs(st, at, &run, &bind);
        }
    }

    /// The callee may have, through a handle of its own, a view of what its `kills` ends by
    /// another way (`DZ0420`): in it, the two are taken to be apart.
    fn looks(&self, at: At<'_>, run: &Run, kills: &[(Option<Place>, Kind, Place, Vec<Place>)]) {
        for (_, kind, q, _) in kills {
            let Root::Shared(n) = self.places.root_of(*q) else { continue };
            let (of, root) = self.shared.borrow()[n as usize].clone();
            for (s, hops) in &self.program.does(run).looks {
                if !self.program.may_meet(&of, s) {
                    continue;
                }
                let p = hops.iter().fold(root, |p, h| self.places.child(p, h.clone(), None));
                if self.is_event(*kind, *q) && self.is_ended(*kind, *q, View::of(p)) {
                    let text = format!(
                        "the call ends what is at {}, and looks at it through a handle too",
                        self.places.show(*q)
                    );
                    self.say(
                        codes::ALIASED_KILL,
                        at.span,
                        text,
                        Told::Opened { killed: self.spelled(*q) },
                    );
                }
            }
        }
    }

    /// Whether `n` is a guard whose value has another handle when it is dropped, so that nothing goes
    /// with it: it was got from one, and nothing that ran while it was there let one go.
    fn is_not_last(&self, n: NameId) -> bool {
        if let Some(known) = self.not_last.borrow().get(&n) {
            return *known;
        }
        // Until it is known, a guard met inside itself is taken to be the last.
        self.not_last.borrow_mut().insert(n, false);
        let found = self.is_never_last(n);
        self.not_last.borrow_mut().insert(n, found);
        found
    }

    fn is_never_last(&self, n: NameId) -> bool {
        let Some(of) = self.program.counted.handle(&self.steps.names[n.index()].ty) else {
            return false;
        };
        let instrs = |b: usize| self.steps.blocks[b].instrs.iter().enumerate();
        let mut made = (0..self.steps.blocks.len()).flat_map(|b| {
            let found = instrs(b).filter(|(_, i)| match &i.op {
                Op::Call { to: Some(to), callee: Callee::Written(e), args, .. } => {
                    *to == n && self.program.is_guard_of(self.body, *e, args)
                }
                _ => false,
            });
            found.map(move |(i, _)| (b, i + 1)).collect::<Vec<_>>()
        });
        let (Some(start), None) = (made.next(), made.next()) else { return false };
        let lets_go = |run: Run| {
            let does = self.program.does(&run);
            does.lets_go.iter().any(|s| self.program.may_meet(s, &of))
        };
        let mut seen = vec![false; self.steps.blocks.len()];
        let mut todo = vec![start];
        while let Some((b, from)) = todo.pop() {
            let mut is_there = true;
            for (_, i) in instrs(b).skip(from) {
                let is_let_go = match &i.op {
                    Op::End { place, .. } if place.root == n && place.steps.is_empty() => {
                        is_there = false;
                        break;
                    }
                    Op::End { place, how: Ending::Drop | Ending::DropRest, .. } => {
                        !(place.steps.is_empty() && self.is_not_last(place.root))
                            && lets_go(Run::Drop(self.program.type_at(self.steps, place)))
                    }
                    Op::Write { place, old: Old::Value | Old::Maybe, .. } => {
                        lets_go(Run::Drop(self.program.type_at(self.steps, place)))
                    }
                    Op::Call { callee, args, .. } => {
                        let runs = self.program.run_by(self.body, self.steps, callee, args);
                        runs.into_iter().any(&lets_go)
                    }
                    _ => false,
                };
                if is_let_go {
                    return false;
                }
            }
            if is_there {
                for to in self.steps.blocks[b].end.targets() {
                    if !std::mem::replace(&mut seen[to.index()], true) {
                        todo.push((to.index(), 0));
                    }
                }
            }
        }
        true
    }

    /// The same of what drops the value at `path`.
    pub(super) fn drop_runs(&self, st: &mut State, at: At<'_>, path: &crate::steps::Path) {
        if self.is_past_all_runs() {
            return;
        }
        if path.steps.is_empty() && self.is_not_last(path.root) {
            return;
        }
        let ty = self.program.type_at(self.steps, path);
        self.runs(st, at, &Run::Drop(ty), &Bind::default());
    }
}
