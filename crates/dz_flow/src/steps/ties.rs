//! The reference check over simple instructions (T-1394): whether each view used is still good
//! (spec §6.7).
//!
//! At each point of a body, every [`slots::Slot`], a place that keeps a view, has a set of what
//! it may view ([`state::View`]), each a path from a root with nothing on the way looked through
//! ([`place::Place`]). An instruction changes the sets by the types and the signatures it has and
//! nothing else; what any does is read off three functions:
//!
//! - [`Walk::resolve`]: where a path is, going through each reference by what it may view;
//! - [`ends::ends`]: whether an event at one path ends a view of what is at another;
//! - [`Walk::take`] and [`Walk::give`]: the views in a value go with it, slot by slot.
//!
//! Where nothing says what a view is of, it is lost, and a use of it is refused (`DZ0436`).
//!
//! The files: `place.rs` is paths, `ends.rs` the events, `slots.rs` what a type says, which
//! `known.rs` keeps for every body, `state.rs` the sets and the three functions; `calls.rs` is what a
//! call does by its signature, whose clauses `clauses.rs` turns into places, `callee.rs` finding it;
//! `own.rs` holds a body to its own; `builtins.rs` is the table of what the compiler writes itself;
//! `handles.rs` is the value of an `Rc`, `program.rs` what running something ends there, which no
//! signature says, and `births.rs` where each may have been made; `words.rs` is what each finding says.

mod births;
mod builtins;
mod callee;
mod calls;
mod clauses;
mod defaults;
mod ends;
mod given;
mod handed;
mod handles;
pub(super) mod known;
mod own;
mod place;
mod program;
mod slots;
mod state;
mod together;
mod words;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeSet, HashMap};

use dz_diag::codes;
use dz_hir::ty::Ty;
use dz_hir::{Body, BodyOwner};
use dz_span::Span;

pub use self::defaults::{check_impl, OfDefault};
use self::ends::Kind;
use self::place::{Hop, Place, Places, Root, Site};
pub use self::program::Program;
use self::slots::Types;
use self::state::{Carried, State, View};
pub use self::words::{tell, tell_impl, Told};
use super::{
    Element, Ending, Given, Instr, Made, NameId, NameKind, Old, Op, Step, Steps, Terminator,
};

/// Something the check refuses.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Finding {
    pub code: &'static str,
    pub span: Span,
    /// For whoever works on the check: the places as it numbers them.
    pub text: String,
    pub told: Told,
}

impl Finding {
    /// Of one that a closure outlives where it keeps what it captured: where that is found, and where the
    /// closure is written. What else is said of either is that mistake again.
    pub fn of_a_closure(&self) -> Option<[Span; 2]> {
        match self.told {
            Told::Closure { made, .. } => Some([self.span, made]),
            _ => None,
        }
    }
}

/// The codes that this check says, and so those whose mistakes it answers for.
pub const SAID: [&str; 15] = [
    codes::ALIASED_KILL,
    codes::CLOSURE_KILLS_CAPTURE,
    codes::FN_KILLS_TOO_MUCH,
    codes::KILL_NOT_DECLARED,
    codes::LENDS_NEVER_HAPPENS,
    codes::LENDS_NOT_DECLARED,
    codes::LENT_ARGUMENT_REACHED,
    codes::PARALLEL_CONFLICT,
    codes::PARALLEL_LOOP_READS_WRITTEN,
    codes::PARALLEL_LOOP_WRITES,
    codes::RETURN_OUTSIDE_TIE,
    codes::SEND_NOT_DECLARED,
    codes::THREAD_LOCAL_LENT,
    codes::UNFOLLOWED,
    codes::USE_AFTER_KILL,
];

/// Everything wrong in `body` and in the defaults of its parameters; a closure in it is a body of
/// its own.
///
/// A trait's default is asked of a type that has nothing to ask about; what is wrong for the types
/// that take it, [`check_impl`] says.
pub fn check(body: &Body, program: &Program<'_>) -> Vec<Finding> {
    let mut out = check_body(body, program);
    if out.is_empty() {
        return out;
    }
    if let Some(plain) = defaults::as_the_plainest(body, program) {
        let of_plain = check_body(&plain, program);
        out.retain(|f| of_plain.iter().any(|g| (g.code, g.span) == (f.code, f.span)));
    }
    out
}

/// The same of `body` as it is, where a `Self` is a type that no one knows.
fn check_body(body: &Body, program: &Program<'_>) -> Vec<Finding> {
    let mut out = Vec::new();
    for steps in program.lowered(body).iter() {
        out.extend(check_steps(steps, body, program));
    }
    out
}

/// What each slot is known to view after each instruction of `body`, for whoever works on this.
pub fn states(body: &Body, program: &Program<'_>) -> String {
    let mut out = String::new();
    for steps in super::lower_body(body, program.hir, program.table, program.res) {
        let walk = Walk::new(&steps, body, program);
        walk.shown.replace(Some(String::new()));
        walk.run();
        out += &walk.shown.take().unwrap_or_default();
    }
    out
}

fn check_steps(steps: &Steps, body: &Body, program: &Program<'_>) -> Vec<Finding> {
    let walk = Walk::new(steps, body, program);
    walk.run();
    let mut out = walk.reports.into_inner();
    out.sort_by_key(|f| (f.span.start, f.span.end, f.code));
    out.dedup();
    out
}

pub(crate) struct Walk<'a> {
    steps: &'a Steps,
    body: &'a Body,
    program: &'a Program<'a>,
    places: Places<'a>,
    types: Types<'a>,
    /// What ended a view: the instruction, and what it did.
    reasons: RefCell<Vec<(Site, &'static str)>>,
    reports: RefCell<Vec<Finding>>,
    /// Whether what is wrong is reported, once the sets are what they will be.
    telling: Cell<bool>,
    own: OnceCell<own::Own>,
    /// The states as the last walk had them, where someone asked ([`states`]).
    shown: RefCell<Option<String>>,
    /// The values of an `Rc` that the body has views of, by [`Root::Shared`]'s number.
    shared: RefCell<Vec<(program::Shared, Place)>>,
    /// Whether this walk only finds what the body itself ends there, kept in `ended`.
    gathering: Cell<bool>,
    ended: RefCell<Vec<(Kind, Place)>>,
    /// The views of it that the body uses.
    looked: RefCell<BTreeSet<Place>>,
    /// Where in it the body writes.
    wrote: RefCell<BTreeSet<Place>>,
    together: together::Together,
    /// Whether this walk only finds what the body does with its parameters, kept in `given`
    /// ([`Walk::given_by`]).
    is_asked: Cell<bool>,
    given: RefCell<Vec<(NameId, given::Goes)>>,
    /// The guards known to be the last handle or not ([`Walk::drop_runs`]).
    not_last: RefCell<HashMap<NameId, bool>>,
}

/// Where a walk is.
#[derive(Clone, Copy)]
pub(crate) struct At<'i> {
    site: Site,
    instr: Option<&'i Instr>,
    span: Span,
    is_unsafe: bool,
    /// Whether the place written was reached by a raw pointer that no tie names, in `unsafe`,
    /// which answers for what ends there (spec §1.1).
    vouched: bool,
    /// Whether it is a call that leaves each element at its number ([`Sig::keeps_order`]).
    in_order: bool,
}

impl<'a> Walk<'a> {
    fn new(steps: &'a Steps, body: &'a Body, program: &'a Program<'_>) -> Self {
        let (table, res) = (program.table, program.res);
        Walk {
            steps,
            body,
            program,
            places: Places::new(steps, table, res),
            types: Types::new(table, res),
            reasons: RefCell::new(vec![((u32::MAX, u32::MAX), "nothing")]),
            reports: RefCell::default(),
            telling: Cell::new(false),
            own: OnceCell::new(),
            shown: RefCell::new(None),
            shared: RefCell::default(),
            gathering: Cell::new(false),
            ended: RefCell::default(),
            looked: RefCell::default(),
            wrote: RefCell::default(),
            together: together::Together::default(),
            is_asked: Cell::new(false),
            given: RefCell::default(),
            not_last: RefCell::default(),
        }
    }

    fn is_literal(&self, n: NameId) -> bool {
        matches!(self.steps.names[n.index()].kind, NameKind::Literal(_) | NameKind::Const(_))
    }

    /// Runs the body: each block once all that leads to it has run, and a loop's to a fixed point
    /// and then once more. The last time a block runs, what is wrong in it is said.
    fn run(&self) {
        let parts = Parts::of(self.steps);
        let last = self.last_mentions(&parts);
        let mut before: Vec<Option<State>> = vec![None; self.steps.blocks.len()];
        before[self.steps.entry.index()] = Some(State::default());
        for (i, part) in parts.all.iter().enumerate() {
            if part.is_loop && !self.settle(part, &parts, &mut before) {
                self.reports.borrow_mut().clear();
                self.telling.set(true);
                self.say(
                    codes::UNFOLLOWED,
                    self.body.span,
                    "the views here have no end".into(),
                    Told::Lost,
                );
                return;
            }
            self.telling.set(true);
            for b in &part.blocks {
                let mut st = before[*b].take().expect("something reaches each block");
                self.block(*b, &mut st);
                self.forget_unread(&mut st, |n| last[n.index()] <= i);
                let on = self.steps.blocks[*b].end.targets();
                let mut on = on.iter().map(|to| to.index()).filter(|to| parts.of[*to] != i);
                let mut next = on.next();
                while let Some(to) = next {
                    next = on.next();
                    before[to] = Some(match (before[to].take(), next) {
                        (Some(old), _) => self.join(&old, &st),
                        (None, Some(_)) => st.clone(),
                        (None, None) => std::mem::take(&mut st),
                    });
                }
            }
        }
        self.lends_as_said();
    }

    /// Finds what holds before each block of a loop, whichever way it is come to. False where that
    /// has no end.
    fn settle(&self, part: &Part, parts: &Parts, before: &mut [Option<State>]) -> bool {
        self.telling.set(false);
        let mut todo: BTreeSet<usize> = (0..part.blocks.len()).collect();
        todo.retain(|r| before[part.blocks[*r]].is_some());
        let mut turns = vec![0u32; part.blocks.len()];
        while let Some(r) = todo.pop_first() {
            let b = part.blocks[r];
            turns[r] += 1;
            // The sets only grow, in a lattice with no end; this is far past what any body takes.
            if turns[r] > 400 {
                return false;
            }
            let mut st = before[b].clone().expect("a block is walked once something reaches it");
            self.block(b, &mut st);
            for to in self.steps.blocks[b].end.targets() {
                let to = to.index();
                if parts.of[to] != parts.of[b] {
                    continue;
                }
                let next = match &before[to] {
                    None => st.clone(),
                    Some(old) => self.join(old, &st),
                };
                if before[to].as_ref().is_none_or(|old| !same(old, &next)) {
                    before[to] = Some(next);
                    todo.insert(parts.rank[to]);
                }
            }
        }
        true
    }

    /// The last part of the body that says each name: none for one that is borrowed, which a view
    /// may lead to wherever the view is.
    fn last_mentions(&self, parts: &Parts) -> Vec<usize> {
        let mut last = vec![0; self.steps.names.len()];
        for (i, part) in parts.all.iter().enumerate() {
            for b in &part.blocks {
                let block = &self.steps.blocks[*b];
                for instr in &block.instrs {
                    instr.op.each_name(|n| last[n.index()] = i);
                }
                block.end.each_name(|n| last[n.index()] = i);
            }
        }
        for instr in self.steps.blocks.iter().flat_map(|b| &b.instrs) {
            if let Op::Borrow { place, .. } = &instr.op {
                last[place.root.index()] = usize::MAX;
            }
        }
        last
    }

    /// Lets go of what names view that nothing says again, `is_unread`, and that no view left leads
    /// to: every temporary there has been would be copied from block to block.
    fn forget_unread(&self, st: &mut State, is_unread: impl Fn(NameId) -> bool) {
        if self.shown.borrow().is_some() {
            return;
        }
        let name = |p: Place| match self.places.root_of(p) {
            Root::Name(n) if is_unread(n) => Some(n),
            _ => None,
        };
        let mut led_to: Vec<NameId> = Vec::new();
        loop {
            let before = led_to.len();
            for (slot, held) in st.slots.iter() {
                if name(*slot).is_some_and(|n| !led_to.contains(&n)) {
                    continue;
                }
                for n in held.iter().filter_map(|v| name(v.at)) {
                    if !led_to.contains(&n) {
                        led_to.push(n);
                    }
                }
            }
            if led_to.len() == before {
                break;
            }
        }
        st.slots.retain(|slot| name(slot).is_none_or(|n| led_to.contains(&n)));
    }

    fn is_constant(&self) -> bool {
        matches!(
            self.body.owner,
            BodyOwner::Const(_) | BodyOwner::Static(_) | BodyOwner::AssocConst { .. }
        )
    }

    /// What may hold where two ways meet.
    fn join(&self, a: &State, b: &State) -> State {
        let mut past = a.past.clone();
        for (kind, q, why) in &b.past {
            if !past.iter().any(|(k, p, _)| (k, p) == (kind, q)) {
                past.push((*kind, *q, *why));
            }
        }
        past.sort_unstable();
        let slots = a.slots.joined(&b.slots, |p, mine, theirs| match (mine, theirs) {
            (Some(mine), Some(theirs)) => state::union(mine, theirs),
            (Some(mine), None) => state::union(mine, &self.unread(b, p)),
            (None, Some(theirs)) => state::union(&self.unread(a, p), theirs),
            (None, None) => state::Set::default(),
        });
        State { slots, past }
    }

    fn block(&self, b: usize, st: &mut State) {
        let block = &self.steps.blocks[b];
        for (i, instr) in block.instrs.iter().enumerate() {
            let site = (b as u32, i as u32);
            let mut at = At {
                site,
                instr: Some(instr),
                span: instr.span,
                is_unsafe: instr.is_unsafe,
                vouched: false,
                in_order: false,
            };
            if let Op::Read { place, .. } | Op::Write { place, .. } | Op::End { place, .. } =
                &instr.op
            {
                at.vouched = at.is_unsafe && self.is_vouched(st, place);
            }
            // What this gave the last time it ran is not what it gives now.
            if self.places.gives(site) {
                self.rename(st, |p| self.places.is_numbered(p), &|h| match h {
                    Hop::Under(n) if *n != 0 && self.places.is_of(*n, site) => Some(Hop::Under(0)),
                    Hop::Within(n) if *n != 0 && self.places.is_of(*n, site) => {
                        Some(Hop::Within(0))
                    }
                    _ => None,
                });
            }
            if self.is_asked.get() && self.telling.get() {
                self.asked(st, &instr.op);
            }
            self.in_a_pass(st, at, &instr.op);
            self.op(st, at, &instr.op);
            if self.telling.get() && self.shown.borrow().is_some() {
                self.show(st, site, instr);
            }
        }
        let last = block.instrs.last();
        let at = At {
            site: (b as u32, block.instrs.len() as u32),
            instr: None,
            span: last.map_or(self.body.span, |i| i.span),
            is_unsafe: false,
            vouched: false,
            in_order: false,
        };
        match &block.end {
            Terminator::Jump(_) | Terminator::Stop => {}
            Terminator::Branch { on, .. } => {
                if let Some(n) = on {
                    self.uses(st, at, *n);
                }
            }
            Terminator::Switch { on, .. } => {
                self.place_of(st, at, on);
            }
            Terminator::Return(n) => {
                for (i, _) in self.steps.names.iter().enumerate().filter(|(_, n)| n.handed) {
                    let at_name = self.places.name(NameId(i as u32));
                    self.happens(st, at, Kind::Gone, at_name, "it was returned");
                }
                if let Some(n) = n {
                    self.gives_back(st, at, *n);
                }
                self.returns(st, at, *n);
            }
        }
    }

    fn show(&self, st: &State, site: Site, instr: &Instr) {
        use std::fmt::Write as _;
        let mut shown = self.shown.borrow_mut();
        let Some(out) = shown.as_mut() else { return };
        let _ = writeln!(out, "b{}.{}: {:?}", site.0, site.1, instr.op);
        for (slot, held) in &st.slots {
            let views = held.iter().map(|v| {
                let mark = if v.lender { "by " } else { "" };
                let dead = if v.dead != 0 { " DEAD" } else { "" };
                let (ty, memory) = (self.places.ty(v.at), self.places.memory(v.at));
                let ty = match std::env::var_os("DZ_STEPS_TYPES") {
                    Some(_) => format!(" : {ty:?}{}", if memory { " memory" } else { "" }),
                    None => String::new(),
                };
                format!("{mark}{}{dead}{ty}", self.places.show(v.at))
            });
            let views: Vec<String> = views.collect();
            let _ = writeln!(out, "      {} -> {}", self.places.show(*slot), views.join(", "));
        }
    }

    fn op(&self, st: &mut State, at: At<'_>, op: &Op) {
        match op {
            Op::Borrow { to, place, mutable: _ } => {
                let found = self.place_of(st, at, place);
                let to = self.places.name(*to);
                self.forget(st, to);
                for (slot, _) in self.slots_at(to) {
                    let views = self.as_kept(st, slot, found.clone());
                    self.store(st, slot, views, true);
                }
            }
            Op::Read { to, place, moved } => {
                let found = self.place_of(st, at, place);
                let carried = self.take_from(st, &found);
                // What a view struct lent is still there when it has ended, so to hand a view on
                // is no use of it: a `return` may, of one that was given (`Walk::gives_back`).
                if self.telling.get() {
                    for (_, _, views) in &carried.slots {
                        let of_places = views.iter().filter(|v| !v.lender).copied();
                        self.used(at, &of_places.collect::<Vec<_>>());
                    }
                }
                // A `defer` may still read a local that a `return` hands back, where it was
                // (T-0945): it goes as the body does.
                let is_handed =
                    place.steps.is_empty() && self.steps.names[place.root.index()].handed;
                if *moved && !is_handed {
                    for v in found.iter().filter(|v| !v.lender) {
                        self.goes(st, at, place, v.at, Some(*to), "it was moved");
                    }
                }
                self.gives(st, *to, &carried);
            }
            Op::Write { place, value, old } => {
                self.uses(st, at, *value);
                let found = self.place_of(st, at, place);
                let mut carried = self.take(st, self.places.name(*value));
                if place.steps.is_empty() && self.is_returned(place.root) {
                    self.answered_for(*value, &mut carried);
                }
                if self.gathering.get() && self.telling.get() {
                    let shared = |v: &&View| matches!(self.places.root_of(v.at), Root::Shared(_));
                    self.wrote.borrow_mut().extend(found.iter().filter(shared).map(|v| v.at));
                }
                let whole = found.iter().filter(|v| !v.lender).count() == 1;
                let through = self.led_by(place).map(|slot| (slot, self.load(st, slot)));
                for v in found.iter().filter(|v| !v.lender) {
                    match old {
                        Old::None => {}
                        Old::Value | Old::Maybe => {
                            self.dropped(st, at, v.at);
                            self.happens(st, at, Kind::Written, v.at, "it was written over");
                            self.drop_runs(st, at, place);
                            if let Some((slot, held)) = &through {
                                st.slots.insert(*slot, held.clone());
                            }
                        }
                    }
                    self.kept(st, at, v.at, &carried);
                    if whole && self.is_one_place(v.at) {
                        self.forget(st, v.at);
                    }
                    self.give(st, v.at, &carried, false);
                }
            }
            Op::Call { to, callee, args, why } => self.call(st, at, *to, callee, args, *why),
            Op::Make { to, what, parts } => self.make(st, at, *to, what, parts),
            // What a constant is made of is there as long as the program is.
            Op::End { how: Ending::Gone, .. } if self.is_constant() => {}
            Op::End { place, how, maybe: _ } => {
                let found = self.place_of(st, at, place);
                for v in found.iter().filter(|v| !v.lender) {
                    match how {
                        Ending::Drop | Ending::DropRest => {
                            self.dropped(st, at, v.at);
                            self.drop_runs(st, at, place);
                        }
                        Ending::Gone => {}
                    }
                    self.goes(st, at, place, v.at, None, "it went out of scope");
                }
                if place.steps.is_empty() {
                    let ended = place.root;
                    self.forget(st, self.places.name(ended));
                    // Its number is another's from here, on a loop's next pass.
                    if matches!(self.steps.names[ended.index()].ty, dz_hir::ty::Ty::Int(_)) {
                        self.rename(st, |p| self.places.is_by_name(p), &|h| match h {
                            Hop::Element(Element::Name { name, .. }) if *name == ended => {
                                Some(Hop::Element(Element::Any))
                            }
                            _ => None,
                        });
                    }
                }
            }
            Op::Use { name } => self.uses(st, at, *name),
            Op::Parallel { begins: true, passes: false } => self.calls_together(st, at),
            Op::Parallel { .. } => {}
        }
    }

    /// The slot whose view leads to `path`, where every step after it is in the bytes of what that
    /// view is of, or in memory those own: that is in nothing it owns, so what is written there
    /// ends nothing of the view it is written through, whichever of several that is.
    fn led_by(&self, path: &super::Path) -> Option<Place> {
        let known = |s: &Step| {
            matches!(s, Step::Field(_) | Step::Part(_) | Step::Some | Step::Ok | Step::Payload(_))
        };
        let at = path.steps.iter().position(|s| *s == Step::Deref)?;
        let (before, after) = (&path.steps[..at], &path.steps[at + 1..]);
        let is_owned = |s: &Step| known(s) || matches!(s, Step::Owned | Step::Element(_));
        if !before.iter().all(known) || after.is_empty() || !after.iter().all(is_owned) {
            return None;
        }
        let root = self.places.name(path.root);
        Some(before.iter().fold(root, |p, s| self.places.child(p, self.places.hop_of(s), None)))
    }

    /// A value put together: each part's views where the part goes, and none where nothing does.
    fn make(
        &self,
        st: &mut State,
        at: At<'_>,
        to: NameId,
        what: &Made,
        parts: &[(Option<Step>, Given)],
    ) {
        let mut taken = Vec::with_capacity(parts.len());
        for (step, given) in parts {
            match given {
                Given::Value(n) => {
                    self.uses(st, at, *n);
                    taken.push((step.clone(), Some(self.take(st, self.places.name(*n)))));
                }
                Given::Later => taken.push((step.clone(), None)),
            }
        }
        if let Made::Closure(index) = what {
            let given = parts.iter().filter_map(|part| match part {
                (None, Given::Value(n)) => Some(*n),
                _ => None,
            });
            let given: Vec<NameId> = given.collect();
            if self.telling.get() {
                self.given_as_captures(st, at, *index, &given);
            }
        }
        let place = self.places.name(to);
        self.forget(st, place);
        // A raw pointer that an `unsafe` block casts is of what that block says it is (spec §5.2).
        if let (Made::Convert, true, [(_, Given::Value(from))]) = (what, at.is_unsafe, parts) {
            let is_raw =
                |n: NameId| matches!(self.steps.names[n.index()].ty, dz_hir::ty::Ty::Ptr { .. });
            if is_raw(to) && is_raw(*from) {
                self.store(st, place, state::set(vec![View::of(self.places.vouched())]), false);
                return;
            }
        }
        let mut later = Vec::new();
        for (i, ((step, carried), (_, given))) in taken.iter().zip(parts).enumerate() {
            let part = match step {
                Some(step) => {
                    // A payload's parts are the fields of what the union holds.
                    let holder = match what {
                        Made::Variant(i) => self.places.child(place, Hop::Payload(*i), None),
                        Made::Struct
                        | Made::Tuple
                        | Made::Pack
                        | Made::Array
                        | Made::Range
                        | Made::Some
                        | Made::Ok
                        | Made::Error
                        | Made::Closure(_)
                        | Made::Convert
                        | Made::Operator
                        | Made::Len
                        | Made::Count => place,
                    };
                    match step {
                        Step::Payload(_) => {
                            self.places.child(place, self.places.hop_of(step), None)
                        }
                        _ => self.places.child(holder, self.places.hop_of(step), None),
                    }
                }
                None => match (what, given) {
                    (Made::Closure(index), Given::Value(n)) => {
                        let hop = match self.writes_captured(*index, i, *n) {
                            true => slots::WRITTEN,
                            false => slots::ONLY_READ,
                        };
                        self.places.child(place, hop, None)
                    }
                    _ => place,
                },
            };
            let Some(carried) = carried else {
                later.push(part);
                continue;
            };
            match (step, what) {
                // A constructor's base: each view of its goes to the field of the same name.
                (None, Made::Struct) => {
                    for (hops, ty, views) in &carried.slots {
                        let slot = self.child(place, hops, ty);
                        self.store(st, slot, views.clone(), false);
                    }
                }
                _ => self.give(st, part, carried, false),
            }
        }
        for (slot, _) in self.slots_at(place) {
            let kept = self.places.slot(slot);
            let is_later = later.iter().any(|l| self.places.above(slot).contains(l));
            if !is_later && !st.slots.contains_key(&kept) {
                self.store(st, slot, self.forever(), false);
            }
        }
    }

    fn forever(&self) -> state::Set {
        state::set(vec![View::of(self.places.forever())])
    }

    // --- what an instruction does, in parts --------------------------------------------

    /// [`Walk::resolve`], with every view on the way used.
    fn place_of(&self, st: &mut State, at: At<'_>, path: &super::Path) -> state::Set {
        let mut used = Vec::new();
        let found = self.resolve(st, path, &mut used);
        self.used(at, &used);
        found
    }

    /// The views of the value at any of `found`, with what lent the way there.
    fn take_from(&self, st: &mut State, found: &state::Set) -> Carried {
        let mut out: Option<Carried> = None;
        for v in found.iter().filter(|v| !v.lender) {
            let got = self.take(st, v.at);
            out = Some(match out {
                None => got,
                Some(o) => o.or(got),
            });
        }
        let mut out = out.unwrap_or_default();
        let lent = state::set(found.iter().filter(|v| v.lender).copied().collect());
        for (_, _, views) in &mut out.slots {
            *views = state::union(views, &lent);
        }
        out
    }

    /// `to` is given a value with the views `carried`.
    fn gives(&self, st: &mut State, to: NameId, carried: &Carried) {
        let to = self.places.name(to);
        self.forget(st, to);
        self.give(st, to, carried, false);
    }

    /// The value of `n` is used: each view in it has to be good.
    fn uses(&self, st: &mut State, at: At<'_>, n: NameId) {
        if self.is_literal(n) {
            return;
        }
        for (slot, _) in self.slots_at(self.places.name(n)).iter() {
            let held = self.load(st, *slot);
            if held.iter().all(|v| v.lender) {
                self.used(at, &[View::of(self.nothing_known(*slot))]);
            }
            self.used(at, &held);
        }
    }

    /// Each of `views` is used at `at`.
    fn used(&self, at: At<'_>, views: &[View]) {
        if !self.telling.get() {
            return;
        }
        if self.gathering.get() {
            let shared =
                views.iter().filter(|v| matches!(self.places.root_of(v.at), Root::Shared(_)));
            self.looked.borrow_mut().extend(shared.map(|v| v.at));
            return;
        }
        for v in views {
            if v.dead != 0 {
                let (_, why) = self.reasons.borrow()[v.dead as usize];
                self.say(
                    codes::USE_AFTER_KILL,
                    at.span,
                    format!("a view of {} is used, and {why}", self.places.show(v.at)),
                    match (self.told_used(*v), at.instr.map(|i| &i.op)) {
                        (Told::Used { of, ended, .. }, Some(Op::Use { name }))
                            if self.is_walked(*name) =>
                        {
                            Told::NextPass { of, ended }
                        }
                        (told, _) => told,
                    },
                );
            } else if self.places.root_of(v.at) == Root::Lost && !at.is_unsafe {
                self.say(
                    codes::UNFOLLOWED,
                    at.span,
                    "nothing says what this views".into(),
                    Told::Lost,
                );
            }
        }
    }

    /// Whether `n` is the view a loop has of the memory it walks.
    fn is_walked(&self, n: NameId) -> bool {
        matches!(&self.steps.names[n.index()].ty, Ty::Ref { inner, .. } if **inner == Ty::Void)
    }

    fn say(&self, code: &'static str, span: Span, text: String, told: Told) {
        if self.telling.get() {
            self.reports.borrow_mut().push(Finding { code, span, text, told });
        }
    }

    /// What is at `p` is dropped: a `drop` in it may read the views it has.
    fn dropped(&self, st: &mut State, at: At<'_>, p: Place) {
        if self.places.is_outside(p) || !self.types.drop_reads_of(&self.places.known_ty(p)) {
            return;
        }
        for (slot, _) in self.slots_at(p) {
            let held = self.load(st, slot);
            self.used(at, &held);
        }
    }

    /// The number of what the instruction at `site` did to a view.
    fn reason(&self, site: Site, what: &'static str) -> u32 {
        let mut reasons = self.reasons.borrow_mut();
        let key = (site, what);
        reasons.iter().position(|r| *r == key).unwrap_or_else(|| {
            reasons.push(key);
            reasons.len() - 1
        }) as u32
    }

    /// Whether `path` goes through a raw pointer that is no parameter, which a clause names what it
    /// points at of, and no field that a tie names.
    fn is_vouched(&self, st: &mut State, path: &super::Path) -> bool {
        let raw = path.steps.iter().enumerate().filter(|(_, s)| matches!(s, Step::Raw));
        raw.map(|(i, _)| super::Path { root: path.root, steps: path.steps[..i].to_vec() })
            .collect::<Vec<_>>()
            .iter()
            .any(|to| {
                let found = self.resolve(st, to, &mut Vec::new());
                found.iter().any(|v| {
                    let field = self.places.parent(self.places.slot(v.at));
                    let is_followed = match field {
                        Some((_, Hop::Field(_) | Hop::Overlaid(_))) => {
                            let at = self.places.slot(v.at);
                            self.is_tied_pointer(at) || self.is_owning_pointer(at)
                        }
                        Some(_) => false,
                        None => matches!(self.places.root_of(v.at),
                            Root::Name(n) if self.steps.params.contains(&n)),
                    };
                    !v.lender && !is_followed
                })
            })
    }

    /// The value at `path`, which is `q`, goes. Behind a reference its bytes stay, whoever's they
    /// are, for the next one: `destroy(p)`, `move_out(p)`. So `p` may be written through again, and
    /// any other view of the value is of one that went: what is still a local's under its own name
    /// has no `p` that may.
    ///
    /// One moved to `to` and from there to another place of the same memory, as a `swap` does, has
    /// its bytes moved, as growing does: what it owns stays that container's.
    fn goes(
        &self,
        st: &mut State,
        at: At<'_>,
        path: &super::Path,
        q: Place,
        to: Option<NameId>,
        what: &'static str,
    ) {
        // Memory the value has itself, by an `own` pointer or by one that a tie names.
        let is_its_own: Vec<bool> = (0..path.steps.len())
            .map(|i| match path.steps[i] {
                Step::Owned => true,
                Step::Raw => {
                    let to = super::Path { root: path.root, steps: path.steps[..i].to_vec() };
                    let found = self.resolve(st, &to, &mut Vec::new());
                    !found.is_empty()
                        && found.iter().all(|v| !v.lender && self.is_owning_pointer(v.at))
                }
                _ => false,
            })
            .collect();
        let last = (0..path.steps.len())
            .rev()
            .find(|&i| matches!(path.steps[i], Step::Deref | Step::Raw) && !is_its_own[i]);
        let Some(last) = last else { return self.happens(st, at, Kind::Gone, q, what) };
        let is_local = matches!(self.places.root_of(q), Root::Name(_))
            && !self.places.path(q).1.iter().any(|h| matches!(h, Hop::Owned));
        let through = super::Path { root: path.root, steps: path.steps[..last].to_vec() };
        let found = self.resolve(st, &through, &mut Vec::new());
        let slots = found.iter().filter(|v| !v.lender).map(|v| self.places.slot(v.at));
        let kept: Vec<_> = slots.filter_map(|s| Some((s, st.slots.get(&s)?.clone()))).collect();
        let owned = is_its_own.iter().rposition(|&o| o);
        let stays = owned.zip(to).is_some_and(|(i, to)| {
            self.goes_back(
                to,
                &super::Path { root: path.root, steps: path.steps[..=i].to_vec() },
                0,
            )
        });
        self.allowed(at, if stays { Kind::Memory } else { Kind::Written }, q);
        self.event(st, Kind::Gone, q, self.reason(at.site, what));
        if !is_local {
            st.slots.extend(kept);
        }
    }

    /// Whether all that is done with the value of `n` is to put it, whole, somewhere in `memory`.
    fn is_returned(&self, n: NameId) -> bool {
        self.steps.blocks.iter().any(|b| matches!(b.end, Terminator::Return(Some(r)) if r == n))
    }

    /// Whether what the raw pointer `p` points at becomes that memory: it is written where the
    /// pointer to that is kept, as a container that grows does, and no value is taken out of it.
    fn becomes(&self, p: NameId, memory: &super::Path) -> bool {
        let p = self.origin(p);
        let Some((Step::Owned | Step::Raw, kept)) = memory.steps.split_last() else {
            return false;
        };
        let instrs = || self.steps.blocks.iter().flat_map(|b| &b.instrs);
        let is_kept = instrs().any(|i| match &i.op {
            Op::Write { place, value, .. } => {
                place.root == memory.root && place.steps == kept && self.origin(*value) == p
            }
            _ => false,
        });
        let is_taken = instrs().any(|i| match &i.op {
            Op::Read { place, moved: true, .. } | Op::End { place, .. } => {
                place.steps.first() == Some(&Step::Raw) && self.origin(place.root) == p
            }
            _ => false,
        });
        is_kept && !is_taken
    }

    /// The name that `n` is a copy of, or the same pointer as another type.
    fn origin(&self, n: NameId) -> NameId {
        let mut at = n;
        for _ in 0..8 {
            let mut from = Vec::new();
            for i in self.steps.blocks.iter().flat_map(|b| &b.instrs) {
                match &i.op {
                    Op::Read { to, place, .. } if *to == at => {
                        from.push(place.steps.is_empty().then_some(place.root));
                    }
                    Op::Write { place, value, .. }
                        if place.root == at && place.steps.is_empty() =>
                    {
                        from.push(Some(*value));
                    }
                    Op::Make { to, what: Made::Convert, parts } if *to == at => match parts[..] {
                        [(_, Given::Value(n))] => from.push(Some(n)),
                        _ => from.push(None),
                    },
                    Op::Make { to, .. } | Op::Borrow { to, .. } | Op::Call { to: Some(to), .. }
                        if *to == at =>
                    {
                        from.push(None);
                    }
                    _ => {}
                }
            }
            match from[..] {
                [Some(n)] => at = n,
                _ => break,
            }
        }
        at
    }

    fn goes_back(&self, n: NameId, memory: &super::Path, depth: usize) -> bool {
        let mut puts = 0;
        for i in self.steps.blocks.iter().flat_map(|b| &b.instrs) {
            let is_back = match &i.op {
                Op::Write { place, value, .. } if *value == n => {
                    if place.steps.is_empty() && depth < 4 {
                        self.goes_back(place.root, memory, depth + 1)
                    } else {
                        place.root == memory.root && place.steps.starts_with(&memory.steps)
                            || place.steps.first() == Some(&Step::Raw)
                                && self.becomes(place.root, memory)
                    }
                }
                Op::Read { to, place, moved: true } if place.root == n => {
                    place.steps.is_empty() && depth < 4 && self.goes_back(*to, memory, depth + 1)
                }
                Op::Read { place, .. } | Op::Borrow { place, .. } if place.root == n => continue,
                Op::End { place, how: Ending::Gone, .. } if place.root == n => continue,
                Op::End { place, .. } if place.root == n => false,
                Op::Make { parts, .. }
                    if parts.iter().any(|(_, g)| matches!(g, Given::Value(v) if *v == n)) =>
                {
                    false
                }
                Op::Call { args, .. } if args.contains(&n) => false,
                _ => continue,
            };
            if !is_back {
                return false;
            }
            puts += 1;
        }
        puts > 0
    }

    /// `kind` happens at `q` ([`Walk::event`]), which the body's own `kills` has to allow.
    fn happens(&self, st: &mut State, at: At<'_>, kind: Kind, q: Place, what: &'static str) {
        if !self.is_event(kind, q) {
            return;
        }
        self.allowed(at, kind, q);
        let why = self.reason(at.site, what);
        self.event(st, kind, q, why);
        if kind == Kind::Memory {
            let beside = self.beside(q);
            for other in &beside {
                self.event(st, kind, *other, why);
            }
            if !at.in_order {
                for moved in beside.into_iter().chain([q]).chain(self.by_another_handle(q)) {
                    self.moved_about(st, moved);
                }
            }
        }
    }
}

/// The blocks of a body that run once, each alone, and those of each loop together, in an order in
/// which nothing leads back.
struct Parts {
    all: Vec<Part>,
    /// Which each block is of, and its place there.
    of: Vec<usize>,
    rank: Vec<usize>,
}

struct Part {
    /// Each after those that lead to it but for a loop's way back.
    blocks: Vec<usize>,
    is_loop: bool,
}

impl Parts {
    /// Tarjan's: a block is of a loop with those that it leads to and that lead back to it.
    fn of(steps: &Steps) -> Parts {
        const NONE: usize = usize::MAX;
        let count = steps.blocks.len();
        let targets: Vec<Vec<usize>> = (steps.blocks.iter())
            .map(|b| b.end.targets().iter().map(|t| t.index()).collect())
            .collect();
        let (mut met, mut low) = (vec![NONE; count], vec![NONE; count]);
        let (mut of, mut left) = (vec![NONE; count], vec![NONE; count]);
        let (mut open, mut stack) = (Vec::new(), vec![(steps.entry.index(), 0)]);
        let (mut now, mut done) = (0, 0);
        let mut all: Vec<Part> = Vec::new();
        while let Some((b, i)) = stack.pop() {
            if i == 0 {
                (met[b], low[b]) = (now, now);
                now += 1;
                open.push(b);
            }
            if let Some(&to) = targets[b].get(i) {
                stack.push((b, i + 1));
                if met[to] == NONE {
                    stack.push((to, 0));
                } else if of[to] == NONE {
                    low[b] = low[b].min(met[to]);
                }
                continue;
            }
            left[b] = done;
            done += 1;
            if low[b] == met[b] {
                let from = open.iter().rposition(|o| *o == b).expect("it is open");
                let blocks = open.split_off(from);
                blocks.iter().for_each(|b| of[*b] = all.len());
                all.push(Part { is_loop: blocks.len() > 1 || targets[b].contains(&b), blocks });
            }
            if let Some((up, _)) = stack.last() {
                low[*up] = low[*up].min(low[b]);
            }
        }
        all.reverse();
        let mut rank = vec![0; count];
        for (i, part) in all.iter_mut().enumerate() {
            part.blocks.sort_unstable_by_key(|b| std::cmp::Reverse(left[*b]));
            for (r, b) in part.blocks.iter().enumerate() {
                (of[*b], rank[*b]) = (i, r);
            }
        }
        Parts { all, of, rank }
    }
}

fn same(a: &State, b: &State) -> bool {
    a.past.len() == b.past.len() && a.slots == b.slots
}
