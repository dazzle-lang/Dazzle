//! What a body does with what it is given, that its signature does not say: which of its parameters
//! it writes through, reads past their own bytes, or gives a part of to another thread, itself or in
//! a body it gives them to. Each body is walked once and alone ([`Walk::given_by`]), and a question
//! about one of its parameters follows it from body to body ([`Program::does_with`]).

use std::collections::HashSet;
use std::sync::Arc;

use dz_diag::codes;
use dz_hir::ty::Ty;
use dz_hir::{Body, BodyOwner};

use super::place::{Hop, Place, Root};
use super::program::{asks_others, locked, Program};
use super::state::State;
use super::together::is_to_write;
use super::words::Told;
use super::{At, Walk};
use crate::steps::{Callee, NameId, NameKind, Op, Steps};
use crate::thread_reads::Lending;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Does {
    Writes,
    /// Past the bytes of the thing itself: a list's elements, and not its length.
    Reads,
    /// Another thread reads or writes it, or a part of it.
    Crosses,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Goes {
    Does(Does),
    /// To the parameter `at` of `to`, which may write through it if `writes`.
    On {
        to: BodyOwner,
        at: usize,
        writes: bool,
    },
}

/// What becomes of each parameter, by its number.
pub type Given = Vec<(usize, Goes)>;

impl Program<'_> {
    fn given(&self, owner: &BodyOwner) -> Option<Arc<Given>> {
        if let Some(known) = locked(&self.given).get(owner) {
            return known.clone();
        }
        let found = self.body(owner).map(|body| {
            let mut out = Given::new();
            for steps in self.keep_lowered(body).iter() {
                for one in Walk::given_by(steps, body, self) {
                    if !out.contains(&one) {
                        out.push(one);
                    }
                }
            }
            Arc::new(out)
        });
        locked(&self.given).insert(owner.clone(), found.clone());
        found
    }

    /// Whether what the parameter `i` of `owner` is given is written, read or given to another
    /// thread there, or in what `owner` gives it to.
    pub fn does_with(&self, owner: &BodyOwner, i: usize, what: Does) -> bool {
        asks_others();
        // Asked of every call in a program with threads, and nearly none gives one anything.
        if what == Does::Crosses && !self.may_cross(owner) {
            debug_assert!(!self.found_with(owner, i, what), "{owner:?} gives {i} to a thread");
            return false;
        }
        self.found_with(owner, i, what)
    }

    /// Whether anything may be given to another thread where `owner` runs, by what it runs and with no
    /// walk of it: in a `parallel`, a `parallel for`, or by a call whose signature has a `lends`.
    fn may_cross(&self, owner: &BodyOwner) -> bool {
        if let Some(known) = locked(&self.may_cross).get(owner) {
            return *known;
        }
        let lending = self.lending.get_or_init(|| Lending::of(self.table));
        let mut seen = HashSet::from([owner.clone()]);
        let mut todo = vec![owner.clone()];
        let mut may = false;
        while let Some(at) = todo.pop() {
            match locked(&self.may_cross).get(&at) {
                Some(false) => continue,
                Some(true) => may = true,
                None => {}
            }
            may = may || self.body(&at).is_some_and(|b| lending.may_give(self.table, b));
            if may {
                break;
            }
            todo.extend(self.runs(&at).iter().filter(|o| seen.insert((*o).clone())).cloned());
        }
        let mut known = locked(&self.may_cross);
        match may {
            true => _ = known.insert(owner.clone(), true),
            false => known.extend(seen.into_iter().map(|o| (o, false))),
        }
        may
    }

    /// The bodies that the calls of `owner` run, and the closures it makes.
    fn runs(&self, owner: &BodyOwner) -> Arc<Vec<BodyOwner>> {
        if let Some(known) = locked(&self.runs).get(owner) {
            return known.clone();
        }
        let mut out = Vec::new();
        if let Some(body) = self.body(owner) {
            let closure = |index| BodyOwner::Closure { parent: Box::new(owner.clone()), index };
            out.extend((0..body.closures.len()).map(closure));
            for steps in self.keep_lowered(body).iter() {
                for i in steps.blocks.iter().flat_map(|b| &b.instrs) {
                    let Op::Call { callee, args, .. } = &i.op else { continue };
                    for run in self.run_by(body, steps, callee, args) {
                        out.extend(self.bodies_of(&run).into_iter().map(|(o, _)| o));
                    }
                }
            }
        }
        let out = Arc::new(out);
        locked(&self.runs).insert(owner.clone(), out.clone());
        out
    }

    fn found_with(&self, owner: &BodyOwner, i: usize, what: Does) -> bool {
        let mut seen = HashSet::new();
        let mut todo = vec![(owner.clone(), i)];
        while let Some(at) = todo.pop() {
            if !seen.insert(at.clone()) {
                continue;
            }
            let Some(given) = self.given(&at.0) else {
                // One that has no body here may do anything on its own thread.
                if what != Does::Crosses {
                    return true;
                }
                continue;
            };
            for (_, goes) in given.iter().filter(|(n, _)| *n == at.1) {
                match goes {
                    Goes::Does(d) if *d == what => return true,
                    Goes::Does(_) => {}
                    Goes::On { writes: false, .. } if what == Does::Writes => {}
                    Goes::On { to, at, .. } => todo.push((to.clone(), *at)),
                }
            }
        }
        false
    }
}

impl Walk<'_> {
    /// What the body does with each of its parameters, itself.
    pub fn given_by(steps: &Steps, body: &Body, program: &Program<'_>) -> Given {
        let walk = Walk::new(steps, body, program);
        // What it ends through handles is asked of it elsewhere, and what it says is not this
        // walk's to tell.
        walk.gathering.set(true);
        walk.is_asked.set(true);
        walk.run();
        let given = walk.given.borrow();
        let number = |n: &NameId| steps.params.iter().position(|p| p == n);
        given.iter().filter_map(|(n, goes)| Some((number(n)?, goes.clone()))).collect()
    }

    fn note(&self, n: NameId, goes: Goes) {
        let mut given = self.given.borrow_mut();
        let one = (n, goes);
        if !given.contains(&one) {
            given.push(one);
        }
    }

    /// Whether `q` is past the bytes of the thing that the caller gave a view of.
    fn is_past_its_bytes(&self, q: Place) -> bool {
        let is_first = matches!(self.places.root_of(q), Root::Caller(slot)
            if matches!(self.places.root_of(slot), Root::Name(_)));
        !is_first || self.places.memory(q) || self.places.path(q).1.iter().any(is_into_memory)
    }

    /// Notes what `op` does with what the body was given.
    pub(super) fn asked(&self, st: &mut State, op: &Op) {
        match op {
            Op::Write { place, .. } | Op::Read { place, moved: true, .. } => {
                for v in self.resolve(st, place, &mut Vec::new()).iter().filter(|v| !v.lender) {
                    if let Some(n) = self.param_of(v.at) {
                        self.note(n, Goes::Does(Does::Writes));
                    }
                }
            }
            Op::Read { place, .. } => {
                for v in self.resolve(st, place, &mut Vec::new()).iter().filter(|v| !v.lender) {
                    if let Some(n) = self.param_of(v.at).filter(|_| self.is_past_its_bytes(v.at)) {
                        self.note(n, Goes::Does(Does::Reads));
                    }
                }
            }
            Op::Call { callee, args, .. } => {
                let runs = self.program.run_by(self.body, self.steps, callee, args);
                let is_value = self.is_of_a_value(callee);
                let to: Vec<_> = runs.iter().flat_map(|r| self.program.bodies_of(r)).collect();
                for (i, a) in args.iter().enumerate().filter(|(_, a)| !self.is_literal(**a)) {
                    for (q, writes) in self.reach(st, self.places.name(*a)) {
                        let Some(n) = self.param_of(q) else { continue };
                        if to.is_empty() || is_value && i == 0 {
                            self.note(n, Goes::Does(Does::Reads));
                            if writes {
                                self.note(n, Goes::Does(Does::Writes));
                            }
                        }
                        for (owner, captures) in &to {
                            if let Some(i) = i.checked_sub(is_value as usize) {
                                let at = i + captures;
                                self.note(n, Goes::On { to: owner.clone(), at, writes });
                            }
                        }
                    }
                }
            }
            Op::Make { .. } | Op::Borrow { .. } | Op::End { .. } => {}
            Op::Use { .. } | Op::Parallel { .. } => {}
        }
    }

    pub(super) fn is_of_a_value(&self, callee: &Callee) -> bool {
        use dz_hir::{Callee as Hir, ExprKind};
        matches!(callee, Callee::Written(e)
            if matches!(&self.body.expr(*e).kind, ExprKind::Call { callee: Hir::Value(_), .. }))
    }

    // --- a thread's own static ----------------------------------------------------------

    /// Code on another thread is given what `p` leads to: what is in a `#[thread_local]` static is
    /// this thread's own, which it goes on writing by name (`DZ0441`, spec §7.7).
    pub(super) fn crosses(&self, st: &mut State, at: At<'_>, p: Place) {
        for (q, _) in self.reach(st, p) {
            match self.places.root_of(q) {
                Root::Static(s) if self.places.table.is_thread_local(s) => {
                    let name = self.places.res.symbol(s).name.clone();
                    let text = format!("another thread is given what is in `{name}`");
                    self.say(codes::THREAD_LOCAL_LENT, at.span, text, Told::ThreadLocal { name });
                }
                _ => {
                    if let (true, Some(n)) = (self.is_asked.get(), self.param_of(q)) {
                        self.note(n, Goes::Does(Does::Crosses));
                    }
                }
            }
        }
    }

    /// Whether another thread may be given what a `#[thread_local]` static has, here.
    pub(super) fn asks_what_crosses(&self) -> bool {
        self.telling.get() && !self.gathering.get() && self.program.has_threads()
    }

    /// Each of `args` goes to the body that `callee` runs, which may give it to another thread: no
    /// signature says so of what is only read there.
    pub(super) fn given_on(&self, st: &mut State, at: At<'_>, callee: &Callee, args: &[NameId]) {
        let first = self.is_of_a_value(callee) as usize;
        for run in self.program.run_by(self.body, self.steps, callee, args) {
            for (owner, captures) in self.program.bodies_of(&run) {
                self.given_to(st, at, &owner, captures, args.get(first..).unwrap_or_default());
            }
        }
    }

    /// What a closure made here captures: whoever calls it runs its body.
    pub(super) fn given_as_captures(
        &self,
        st: &mut State,
        at: At<'_>,
        index: usize,
        args: &[NameId],
    ) {
        let owner = BodyOwner::Closure { parent: Box::new(self.body.owner.clone()), index };
        if self.is_asked.get() {
            for (i, a) in args.iter().enumerate() {
                let may = self.writes_captured(index, i, *a);
                for (q, writes) in self.reach(st, self.places.name(*a)) {
                    if let Some(n) = self.param_of(q) {
                        self.note(n, Goes::On { to: owner.clone(), at: i, writes: writes || may });
                    }
                }
            }
        } else if self.asks_what_crosses() {
            self.given_to(st, at, &owner, 0, args);
        }
    }

    /// Whether the closure numbered `index` may write what its capture `i`, the value `n`, leads to: a
    /// closure writes what its body writes. The type does not say, for a `&mut` is captured by a `&`
    /// to it, and written through that. While it is asked what each body does, that is not known yet,
    /// and what may be written that way is taken to be.
    pub(super) fn writes_captured(&self, index: usize, i: usize, n: NameId) -> bool {
        let ty = &self.steps.names[n.index()].ty;
        let inner = match ty {
            Ty::Ref { mutable: false, inner } => inner,
            _ => return is_to_write(ty) == Some(true),
        };
        let seen = self.types.slots(inner, false);
        if !seen.iter().any(|s| s.rest || is_to_write(&s.ty) == Some(true)) {
            return false;
        }
        let owner = BodyOwner::Closure { parent: Box::new(self.body.owner.clone()), index };
        self.is_asked.get() || self.program.does_with(&owner, i, Does::Writes)
    }

    fn given_to(
        &self,
        st: &mut State,
        at: At<'_>,
        owner: &BodyOwner,
        first: usize,
        args: &[NameId],
    ) {
        for (i, a) in args.iter().enumerate().filter(|(_, a)| !self.is_literal(**a)) {
            if self.program.does_with(owner, first + i, Does::Crosses) {
                self.crosses(st, at, self.places.name(*a));
            }
        }
    }

    /// Whether `n` names a static, of which each thread that names a `#[thread_local]` one has its
    /// own.
    pub(super) fn is_a_static(&self, n: NameId) -> bool {
        matches!(self.steps.names[n.index()].kind, NameKind::Static(_))
    }

    // --- an index -----------------------------------------------------------------------

    /// What an index does with what it looks in: `xs[i]` finds an element, and what is done with that
    /// is done where it is used, so of the list it does what the body of its `index` or `index_mut`
    /// does and no more. Whether that writes, and whether it reads past the list's own bytes.
    pub(super) fn index_does(&self, callee: &Callee, args: &[NameId]) -> (bool, bool) {
        let runs = self.program.run_by(self.body, self.steps, callee, args);
        let to: Vec<_> = runs.iter().flat_map(|r| self.program.bodies_of(r)).collect();
        let does = |what| {
            to.is_empty() || to.iter().any(|(o, first)| self.program.does_with(o, *first, what))
        };
        (does(Does::Writes), does(Does::Reads))
    }
}

/// Whether a step is out of the bytes of what it is a step of.
pub(super) fn is_into_memory(h: &Hop) -> bool {
    matches!(
        h,
        Hop::Owned | Hop::Inline | Hop::Object | Hop::Key(..) | Hop::Under(_) | Hop::Within(_)
    )
}
