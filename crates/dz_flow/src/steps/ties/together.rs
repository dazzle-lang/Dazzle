//! What runs at the same time (spec §22.3, §22.4): the calls of a `parallel` block, and the passes of
//! a `parallel for`. What one of them writes no other touches, so of each what it reaches is taken,
//! with whether it may write there, and two that meet are told of. A call reaches what it is given
//! leads to, and what it runs reaches through handles of its own ([`super::program::Program`]); a
//! pass reaches what each of its instructions does, and writes only the element that is its own.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use dz_diag::codes;
use dz_hir::ty::Ty;
use dz_hir::{Callee as Hir, ExprKind};
use dz_span::Span;

use super::callee::Sig;
use super::clauses::Bind;
use super::ends::{meet, Lie};
use super::given::is_into_memory;
use super::place::{Hop, Place, Root, Site};
use super::program::Run;
use super::slots::WRITTEN;
use super::state::{Set, State, View};
use super::words::{Clause, Told};
use super::{At, Walk};
use crate::steps::{Callee, Element, Ending, Instr, Made, NameId, NameKind, Old, Op, Why};

/// A place that is reached, and whether it may be written.
type Reached = Vec<(Place, bool)>;

/// What is between the two [`Op::Parallel`]s of one loop.
pub(super) struct Passes {
    begins: Site,
    /// The loop itself, for a message.
    span: Span,
    sites: HashSet<Site>,
    /// The names that are made in a pass, and so are its own.
    inside: HashSet<NameId>,
    /// Each names the element of a pass by a number no other pass has.
    counts: HashSet<NameId>,
    /// The calls that give a pass its element.
    gets: HashSet<Site>,
}

#[derive(Default)]
pub(super) struct Together {
    passes: OnceCell<Vec<Passes>>,
    /// The elements that passes are given to write, each with its loop.
    written: std::cell::RefCell<Vec<(Site, Place)>>,
    /// The parameters that another thread is given to write, and where.
    lent: std::cell::RefCell<HashMap<NameId, Span>>,
}

fn made(op: &Op) -> Option<NameId> {
    match op {
        Op::Borrow { to, .. } | Op::Read { to, .. } | Op::Make { to, .. } => Some(*to),
        Op::Call { to, .. } => *to,
        Op::Write { place, .. } if place.steps.is_empty() => Some(place.root),
        Op::Write { .. } | Op::End { .. } | Op::Use { .. } | Op::Parallel { .. } => None,
    }
}

/// Whether what a view of type `t` is of may be written through it.
pub(super) fn is_to_write(t: &Ty) -> Option<bool> {
    match t {
        Ty::Ref { mutable, .. } | Ty::Slice { mutable, .. } | Ty::Ptr { mutable, .. } => {
            Some(*mutable)
        }
        Ty::Str | Ty::CStr | Ty::RawCStr => Some(false),
        // A closure: its type does not say.
        Ty::Fn { .. } => None,
        _ => Some(true),
    }
}

/// The type of the value that a handle of this type keeps.
fn value_of(handle: &Ty) -> Ty {
    match handle {
        Ty::Named { args, .. } => args.first().cloned().unwrap_or(Ty::Error),
        t => t.clone(),
    }
}

impl Walk<'_> {
    fn passes(&self) -> &[Passes] {
        self.together.passes.get_or_init(|| {
            let mut out = Vec::new();
            for (b, block) in self.steps.blocks.iter().enumerate() {
                for (i, instr) in block.instrs.iter().enumerate() {
                    if matches!(instr.op, Op::Parallel { begins: true, passes: true }) {
                        out.push(self.passes_from((b as u32, i as u32), instr.span));
                    }
                }
            }
            out
        })
    }

    fn passes_from(&self, begins: Site, span: Span) -> Passes {
        let mut sites = HashSet::new();
        let mut seen = HashSet::from([begins.0]);
        let mut todo = vec![(begins.0, begins.1 as usize + 1, 0u32)];
        // Of the loop itself, and of one in it that walks a range (`into`).
        let mut parts = HashSet::new();
        let (mut counts, mut gets) = (HashSet::new(), HashSet::new());
        while let Some((b, from, mut depth)) = todo.pop() {
            let block = &self.steps.blocks[b as usize];
            let mut goes_on = true;
            for (i, instr) in block.instrs.iter().enumerate().skip(from) {
                match &instr.op {
                    Op::Parallel { begins: true, .. } => depth += 1,
                    Op::Parallel { begins: false, .. } if depth == 0 => {
                        goes_on = false;
                        break;
                    }
                    Op::Parallel { begins: false, .. } => depth -= 1,
                    Op::Call { to: Some(to), callee: Callee::Loop("part"), .. } if depth == 0 => {
                        parts.insert(*to);
                    }
                    _ => {}
                }
                sites.insert((b, i as u32));
            }
            if goes_on {
                for t in block.end.targets() {
                    if seen.insert(t.0) {
                        todo.push((t.0, 0, depth));
                    }
                }
            }
        }
        let at = |s: &Site| &self.steps.blocks[s.0 as usize].instrs[s.1 as usize];
        let mut inside: HashSet<NameId> = sites.iter().filter_map(|s| made(&at(s).op)).collect();
        for (b, block) in self.steps.blocks.iter().enumerate() {
            for (i, instr) in block.instrs.iter().enumerate() {
                if !sites.contains(&(b as u32, i as u32)) {
                    if let Some(n) = made(&instr.op) {
                        inside.remove(&n);
                    }
                }
            }
        }
        for p in &self.steps.params {
            inside.remove(p);
        }
        let of_part: HashSet<NameId> = (sites.iter())
            .filter_map(|s| match &at(s).op {
                Op::Borrow { to, place, .. } if parts.contains(&place.root) => Some(*to),
                _ => None,
            })
            .collect();
        for s in &sites {
            match &at(s).op {
                Op::Call { to: Some(to), callee: Callee::Loop("get"), args, .. }
                    if args.first().is_some_and(|a| of_part.contains(a)) =>
                {
                    counts.insert(*to);
                    gets.insert(*s);
                }
                Op::Make { to, what: Made::Count, .. }
                    if self.steps.names[to.index()].kind == NameKind::Temp =>
                {
                    counts.insert(*to);
                }
                _ => {}
            }
        }
        Passes { begins, span, sites, inside, counts, gets }
    }

    /// What a pass is given, each view of an element that no step numbers under a number of its own.
    pub(super) fn of_this_pass(&self, site: Site, to: NameId, views: Set) -> Set {
        if !self.passes().iter().any(|p| p.gets.contains(&site)) {
            return views;
        }
        let of = |v: &View| {
            let hops = self.places.path(v.at).1;
            if v.lender || hops.iter().any(|h| self.is_numbered(h, |s| s == site)) {
                return *v;
            }
            let Some(last) = hops.iter().rposition(|h| *h == Hop::Element(Element::Any)) else {
                return *v;
            };
            let above = self.places.above(v.at);
            let own = Hop::Element(Element::Name { name: to, plus: 0 });
            let first = (self.places.ty(above[last + 1]), self.places.memory(above[last + 1]));
            let start = self.places.child(above[last], own, Some((&first.0, first.1)));
            let at = (last + 1..hops.len()).fold(start, |p, i| {
                let (ty, memory) = (self.places.ty(above[i + 1]), self.places.memory(above[i + 1]));
                self.places.child(p, hops[i].clone(), Some((&ty, memory)))
            });
            View { at, ..*v }
        };
        super::state::set(views.iter().map(of).collect())
    }

    fn is_numbered(&self, h: &Hop, is_it: impl Fn(Site) -> bool) -> bool {
        match h {
            Hop::Under(n) | Hop::Within(n) if *n != 0 => is_it(self.places.site_of(*n)),
            _ => false,
        }
    }

    /// Whether `q` is in the element that a pass of `of` was given, which no other pass has.
    fn is_the_passes(&self, of: &Passes, q: Place) -> bool {
        self.places.path(q).1.iter().any(|h| match h {
            Hop::Element(Element::Name { name, plus: 0 }) => of.counts.contains(name),
            h => self.is_numbered(h, |s| of.gets.contains(&s)),
        })
    }

    // --- what is reached ----------------------------------------------------------------

    /// Everything the value at `p` leads to, and whether it may be written that way: only
    /// where every view on the way there is one to write through.
    pub(super) fn reach(&self, st: &mut State, p: Place) -> Reached {
        self.reach_as(st, p, true)
    }

    /// The same, of an argument whose parameter is a `&` where `writes` is not.
    fn reach_as(&self, st: &mut State, p: Place, writes: bool) -> Reached {
        let mut out: HashMap<Place, bool> = HashMap::new();
        let mut todo = vec![(p, writes)];
        while let Some((at, writes)) = todo.pop() {
            for (slot, s) in self.slots_at(at) {
                for v in self.load(st, slot).iter() {
                    if v.lender || self.places.is_outside(v.at) {
                        continue;
                    }
                    // A closure is called through a `&` too, and writes what it was made to.
                    let writes = match is_to_write(&s.ty) {
                        Some(w) => w && writes,
                        None => s.hops.last() == Some(&WRITTEN),
                    };
                    if out.get(&v.at).is_some_and(|known| *known || !writes) {
                        continue;
                    }
                    out.insert(v.at, writes);
                    todo.push((v.at, writes));
                }
            }
        }
        let mut out: Reached = out.into_iter().collect();
        out.sort_unstable();
        out
    }

    /// What each argument of a call reaches, as its parameter takes it.
    fn reach_of_args(
        &self,
        st: &mut State,
        callee: &Callee,
        args: &[NameId],
    ) -> Vec<(NameId, Reached)> {
        let sig = self.sig_of(callee, args).map(|s| (self.bind(&s, args), s));
        let is_read = |p: Place| {
            let Some((bind, sig)) = &sig else { return false };
            if bind.this == Some(p) {
                return sig.sig.takes_self.is_some() && !sig.sig.is_mut && {
                    matches!(&sig.self_ty, Some(t) if !crate::steps::types::is_view(t))
                };
            }
            let at = bind.params.iter().position(|given| given.contains(&p));
            let ty = at.and_then(|i| sig.sig.params.get(i)).map(|p| is_to_write(&p.ty));
            ty == Some(Some(false))
        };
        let given = args.iter().filter(|a| !self.is_literal(**a));
        let given = given.map(|a| {
            let p = self.places.name(*a);
            (*a, self.reach_as(st, p, !is_read(p)))
        });
        given.collect()
    }

    /// The values of the handles that whoever is given what is `reached`, and `a`, may open.
    fn handles_reached(&self, st: &mut State, a: NameId, reached: &Reached) -> Reached {
        let mut out: Reached = Vec::new();
        let own = self.places.name(a);
        for p in std::iter::once(own).chain(reached.iter().map(|(q, _)| *q)) {
            let ty = self.places.ty(p);
            let ty = match &ty {
                Ty::Slice { elem, .. } if self.places.memory(p) => (**elem).clone(),
                _ => ty,
            };
            for s in self.program.handles_in(&ty).iter() {
                let mut s = s.clone();
                if self.program.counted.is_handle(&ty) && s.births.is_none() {
                    s.births = self.births_at(p);
                }
                let value = value_of(&s.handle);
                let q = (self.shared_place(s, &value), false);
                if !out.contains(&q) {
                    out.push(q);
                }
            }
        }
        let _ = st;
        out
    }

    /// The birthplaces of the handle at `p`.
    fn births_at(&self, p: Place) -> super::births::Births {
        let hops = self.places.path(p).1;
        match (self.places.root_of(p), hops.last()) {
            (Root::Name(n), None) => self.program.births_of(&self.body.owner, n),
            // What a parameter refers to.
            (Root::Caller(slot), None) => {
                match (self.places.root_of(slot), self.places.parent(slot)) {
                    (Root::Name(n), None) => self.program.births_of(&self.body.owner, n),
                    _ => None,
                }
            }
            (_, Some(Hop::Field(name))) => {
                let above = self.places.above(p);
                let ty = self.places.ty(above[above.len() - 2]);
                self.program.births_kept(ty.named().map(|s| (s, &**name)))
            }
            _ => self.program.births_kept(None),
        }
    }

    /// The values of handles that `run` reaches with handles of its own.
    fn reach_of_run(&self, run: &Run) -> Reached {
        let does = self.program.does(run);
        let ends = does.ends.iter().map(|(_, s, hops)| (s, hops, true));
        let writes = does.writes.iter().map(|(s, hops)| (s, hops, true));
        let reads = does.reads.iter().map(|(s, hops)| (s, hops, false));
        let mut out: Reached = Vec::new();
        for (s, hops, is_write) in ends.chain(writes).chain(reads) {
            let value = value_of(&s.handle);
            let root = self.shared_place(s.clone(), &value);
            let q = hops.iter().fold(root, |p, h| self.places.child(p, h.clone(), None));
            if !out.contains(&(q, is_write)) {
                out.push((q, is_write));
            }
        }
        out
    }

    /// Whether something may be in both, or one hold the other.
    fn meets(&self, a: Place, b: Place) -> bool {
        // Each thread has its own of a `#[thread_local]`, and only one touches any other static
        // (spec §22.5).
        if matches!(self.places.root_of(a), Root::Static(_)) {
            return false;
        }
        let meet_at = |b: Place| {
            let ((ar, ah), (br, bh)) = (self.places.path(a), self.places.path(b));
            !matches!(meet((ar, &ah), (br, &bh)), Lie::Apart)
        };
        meet_at(b) || self.by_another_handle(b).into_iter().any(meet_at)
    }

    fn is_lent(&self, q: Place, at: Span) {
        if let Some(n) = self.param_of(q) {
            self.together.lent.borrow_mut().entry(n).or_insert(at);
        }
    }

    /// A call may write each value of a handle's that it is lent to write.
    pub(super) fn writes_with(&self, st: &mut State, callee: &Callee, args: &[NameId], why: Why) {
        if why == Why::Index && !self.index_does(callee, args).0 {
            return;
        }
        for (_, reached) in self.reach_of_args(st, callee, args) {
            let reached = reached.into_iter();
            let shared = |q: &Place| matches!(self.places.root_of(*q), Root::Shared(_));
            let written = reached.filter(|(q, writes)| *writes && shared(q)).map(|(q, _)| q);
            self.wrote.borrow_mut().extend(written);
        }
    }

    // --- the calls of a block -----------------------------------------------------------

    /// The calls from `at` on, up to the end of the block, run at the same time.
    pub(super) fn calls_together(&self, st: &mut State, at: At<'_>) {
        if !self.telling.get() {
            return;
        }
        let block = &self.steps.blocks[at.site.0 as usize].instrs;
        let from = at.site.1 as usize;
        let calls = block[from + 1..].iter().take_while(|i| !matches!(i.op, Op::Parallel { .. }));
        let mut before: Vec<(&Instr, Reached)> = Vec::new();
        for instr in calls {
            let Op::Call { callee, args, .. } = &instr.op else { continue };
            let mut reached: Reached = Vec::new();
            for a in args.iter().filter(|a| !self.is_literal(**a)) {
                self.crosses(st, At { span: instr.span, ..at }, self.places.name(*a));
            }
            if self.gathering.get() {
                continue;
            }
            for (a, its) in self.reach_of_args(st, callee, args) {
                reached.extend(self.handles_reached(st, a, &its));
                reached.extend(its);
                // It is gone from where it was before any of them starts.
                for i in &block[..from] {
                    let Op::Read { to, place, moved: true } = &i.op else { continue };
                    if *to == a {
                        let found = self.resolve(st, place, &mut Vec::new());
                        reached.extend(found.iter().filter(|v| !v.lender).map(|v| (v.at, true)));
                    }
                }
            }
            for (q, _) in reached.iter().filter(|(_, writes)| *writes) {
                self.is_lent(*q, instr.span);
            }
            for run in self.program.run_by(self.body, self.steps, callee, args) {
                reached.extend(self.reach_of_run(&run));
            }
            for (other, its) in &before {
                let both = its.iter().flat_map(|a| reached.iter().map(move |b| (a, b)));
                let mut met: Vec<_> =
                    both.filter(|(a, b)| (a.1 || b.1) && self.meets(a.0, b.0)).collect();
                met.sort_by_key(|(a, b)| !(a.1 && b.1));
                if let Some((a, b)) = met.first() {
                    let place = if a.1 { a.0 } else { b.0 };
                    let text =
                        format!("two calls that run together reach {}", self.places.show(place));
                    let (writer, reader) = if a.1 { (*other, instr) } else { (instr, *other) };
                    self.say(
                        codes::PARALLEL_CONFLICT,
                        reader.span,
                        text,
                        Told::Together {
                            of: self.spelled(place),
                            writer: self.called(writer),
                            reader: self.called(reader),
                            writes: writer.span,
                            both: a.1 && b.1,
                            rc: self.rc_of(place),
                            by_value: self.by_a_closure(instr, other, place),
                        },
                    );
                }
            }
            before.push((instr, reached));
        }
    }

    fn rc_of(&self, q: Place) -> Option<String> {
        let Root::Shared(n) = self.places.root_of(q) else { return None };
        self.handle_named(&self.shared.borrow()[n as usize].0.handle)
    }

    /// Whether `a` or `b` calls a closure, which is given the whole of a value that it writes a field of.
    fn by_a_closure(&self, a: &Instr, b: &Instr, of: Place) -> bool {
        let is_one =
            |i: &Instr| matches!(&i.op, Op::Call { callee, .. } if self.is_of_a_value(callee));
        (is_one(a) || is_one(b)) && matches!(self.places.ty(of).peeled_refs(), Ty::Named { .. })
    }

    /// What a call calls, by the name it has there.
    fn called(&self, i: &Instr) -> String {
        let Op::Call { callee: Callee::Written(e), .. } = &i.op else { return "the call".into() };
        let ExprKind::Call { callee, .. } = &self.body.expr(*e).kind else {
            return "the call".into();
        };
        match callee {
            Hir::Fn { sym, .. } | Hir::Ctor { owner: sym, .. } => {
                self.places.res.symbol(*sym).name.clone()
            }
            Hir::Method { name, .. }
            | Hir::BaseMethod { name, .. }
            | Hir::Assoc { name, .. }
            | Hir::TraitFn { name, .. } => name.clone(),
            Hir::Value(f) => match &self.body.expr(*f).kind {
                ExprKind::Local(l) => self.body.local(*l).name.clone(),
                _ => "the call".into(),
            },
        }
    }

    // --- the passes of a loop -----------------------------------------------------------

    /// What `op` does, where it is in a pass of a loop whose passes run together.
    pub(super) fn in_a_pass(&self, st: &mut State, at: At<'_>, op: &Op) {
        if !self.telling.get() || self.passes().is_empty() {
            return;
        }
        for of in self.passes().iter().filter(|p| p.sites.contains(&at.site)) {
            self.pass_uses(st, at, of, op);
            if self.gathering.get() {
                continue;
            }
            let mut reached: Reached = Vec::new();
            let mut runs: Vec<Run> = Vec::new();
            match op {
                Op::Write { place, old, .. } => {
                    let found = self.resolve(st, place, &mut Vec::new());
                    reached.extend(found.iter().filter(|v| !v.lender).map(|v| (v.at, true)));
                    if *old != Old::None {
                        runs.push(Run::Drop(self.program.type_at(self.steps, place)));
                    }
                }
                Op::Read { place, moved, .. } => {
                    let found = self.resolve(st, place, &mut Vec::new());
                    reached.extend(found.iter().filter(|v| !v.lender).map(|v| (v.at, *moved)));
                }
                Op::Borrow { place, mutable: true, .. } => {
                    let found = self.resolve(st, place, &mut Vec::new());
                    for v in found.iter().filter(|v| self.is_the_passes(of, v.at)) {
                        self.is_written(of, v.at, at.span);
                    }
                }
                Op::Call { args, callee, why, .. } => {
                    if of.gets.contains(&at.site) {
                        continue;
                    }
                    let (writes, reads) = match why {
                        Why::Index => self.index_does(callee, args),
                        _ => (true, true),
                    };
                    if !reads {
                        // The bytes of the list itself: only a pass that may write those is in the
                        // way.
                        for v in self.load(st, self.places.name(args[0])).iter() {
                            self.pass_reads_bytes(of, at, v.at);
                        }
                    }
                    // What the loop asks its iterator for, `ParallelIterate` answers for.
                    if !matches!(callee, Callee::Loop(_)) {
                        for (i, (_, its)) in
                            self.reach_of_args(st, callee, args).into_iter().enumerate()
                        {
                            if i > 0 || reads || writes {
                                reached.extend(its.into_iter().map(|(q, w)| (q, w && writes)));
                            }
                        }
                    }
                    runs = self.program.run_by(self.body, self.steps, callee, args);
                }
                Op::End { place, how: Ending::Drop | Ending::DropRest, .. } => {
                    runs.push(Run::Drop(self.program.type_at(self.steps, place)));
                }
                Op::Borrow { mutable: false, .. }
                | Op::End { how: Ending::Gone, .. }
                | Op::Make { .. }
                | Op::Use { .. }
                | Op::Parallel { .. } => {}
            }
            for run in &runs {
                reached.extend(self.reach_of_run(run));
            }
            for (q, writes) in reached {
                self.pass_reaches(of, at, q, writes);
            }
        }
    }

    /// The element that a pass was just given, by a call: what it may write there.
    pub(super) fn pass_is_given(&self, st: &mut State, at: At<'_>, to: NameId) {
        if !self.telling.get() || self.gathering.get() {
            return;
        }
        for of in self.passes().iter().filter(|p| p.gets.contains(&at.site)) {
            for (slot, s) in self.slots_at(self.places.name(to)) {
                if is_to_write(&s.ty) == Some(false) {
                    continue;
                }
                for v in self.load(st, slot).iter().filter(|v| self.is_the_passes(of, v.at)) {
                    self.is_written(of, v.at, at.span);
                }
            }
        }
    }

    fn is_written(&self, of: &Passes, q: Place, at: Span) {
        self.is_lent(q, at);
        let mut written = self.together.written.borrow_mut();
        if !written.contains(&(of.begins, q)) {
            written.push((of.begins, q));
        }
    }

    fn pass_reads_bytes(&self, of: &Passes, at: At<'_>, q: Place) {
        let is_in_memory = |w: Place| {
            let above = self.places.above(w);
            let hops = self.places.path(w).1;
            above.iter().position(|p| *p == q).is_some_and(|i| hops[i..].iter().any(is_into_memory))
        };
        let written = self.together.written.borrow().clone();
        let all = written.iter().filter(|(b, _)| *b == of.begins).map(|(_, w)| *w);
        if all.clone().any(|w| self.meets(w, q) && !is_in_memory(w)) {
            self.pass_reaches(of, at, q, false);
        }
    }

    fn pass_reaches(&self, of: &Passes, at: At<'_>, q: Place, writes: bool) {
        match self.places.root_of(q) {
            Root::Name(n) if of.inside.contains(&n) => return,
            // Its thread has its own, or only one thread names it (spec §22.5).
            Root::Static(_) => return,
            _ => {}
        }
        if self.is_the_passes(of, q) {
            if writes {
                self.is_written(of, q, at.span);
            }
            return;
        }
        if writes {
            let text = format!("every pass may write {}", self.places.show(q));
            let told = Told::PassWrites { of: self.spelled(q), rc: self.rc_of(q), passes: of.span };
            self.say(codes::PARALLEL_LOOP_WRITES, at.span, text, told);
            return;
        }
        let written = self.together.written.borrow();
        let its = written.iter().filter(|(b, _)| *b == of.begins);
        if its.clone().any(|(_, w)| self.meets(*w, q)) {
            let text = format!("a pass may write what this reads, {}", self.places.show(q));
            let told = Told::PassReads { of: self.spelled(q), rc: self.rc_of(q), passes: of.span };
            self.say(codes::PARALLEL_LOOP_READS_WRITTEN, at.span, text, told);
        }
    }

    /// What a pass uses of a name from outside the loop is given to every pass's thread.
    fn pass_uses(&self, st: &mut State, at: At<'_>, of: &Passes, op: &Op) {
        let names: Vec<NameId> = match op {
            Op::Borrow { place, .. } | Op::Read { place, .. } | Op::Write { place, .. } => {
                vec![place.root]
            }
            Op::Call { args, .. } => args.clone(),
            Op::Make { parts, .. } => (parts.iter())
                .filter_map(|(_, g)| match g {
                    crate::steps::Given::Value(n) => Some(*n),
                    crate::steps::Given::Later => None,
                })
                .collect(),
            Op::End { .. } | Op::Use { .. } | Op::Parallel { .. } => Vec::new(),
        };
        for n in names {
            // A static that a pass names is its own thread's.
            if !of.inside.contains(&n) && !self.is_a_static(n) && !self.is_literal(n) {
                self.crosses(st, at, self.places.name(n));
            }
        }
    }

    // --- `lends` ------------------------------------------------------------------------

    /// The callee gives another thread what its `lends` names, so nothing else it is given, and no
    /// handle it opens, may lead there (`DZ0434`); and what is the caller's own caller's is lent on.
    pub(super) fn lends(
        &self,
        st: &mut State,
        at: At<'_>,
        sig: &Sig,
        bind: &Bind,
        runs: impl Fn() -> Vec<Run>,
    ) {
        if sig.sig.lends.is_empty() || !self.telling.get() {
            return;
        }
        for path in &sig.sig.lends {
            let name = path.root.name.as_str();
            let lent: Vec<Place> = match sig.sig.params.iter().position(|p| *p.name == *name) {
                Some(i) => bind.params.get(i).cloned().unwrap_or_default(),
                None => bind.this.into_iter().collect(),
            };
            let mut others: Reached = Vec::new();
            for p in bind.all().chain(bind.env.iter().copied()).filter(|p| !lent.contains(p)) {
                others.extend(self.reach(st, p));
            }
            for run in runs() {
                others.extend(self.reach_of_run(&run));
            }
            for p in lent {
                self.crosses(st, at, p);
                if self.gathering.get() {
                    continue;
                }
                let its = self.reach(st, p);
                for (q, _) in its.iter().filter(|(_, writes)| *writes) {
                    self.is_lent(*q, at.span);
                    if let Some((other, _)) = others.iter().find(|(o, _)| self.meets(*q, *o)) {
                        let text = format!(
                            "another thread is given {}, and another argument leads to it at {}",
                            self.places.show(*q),
                            self.places.show(*other)
                        );
                        let told = Told::LentTwice {
                            of: self.spelled(*q),
                            callee: sig.name.clone(),
                            lent: name.to_owned(),
                            rc: self.rc_of(*other),
                        };
                        self.say(codes::LENT_ARGUMENT_REACHED, at.span, text, told);
                    }
                }
            }
        }
    }

    /// The body's own `lends` names what it gives to another thread to write, and nothing else.
    pub(super) fn lends_as_said(&self) {
        if self.gathering.get() {
            return;
        }
        let Some(sig) = self.own_signature() else { return };
        let said: Vec<&str> = sig.sig.lends.iter().map(|p| p.root.name.as_str()).collect();
        let name_of = |n: &NameId| match self.steps.names[n.index()].kind {
            NameKind::Local(l) | NameKind::Param(l) => self.body.local(l).name.clone(),
            _ => String::new(),
        };
        let lent = self.together.lent.borrow();
        let captures = &self.steps.params[..self.body.captures];
        let mut given: Vec<(String, Span)> = (lent.iter())
            .filter(|(n, _)| !captures.contains(n))
            .map(|(n, at)| (name_of(n), *at))
            .collect();
        given.sort_by_key(|(n, at)| (at.start, n.clone()));
        let needs: Vec<String> = (self.steps.params.iter().map(name_of))
            .filter(|n| given.iter().any(|(g, _)| g == n))
            .collect();
        let text = match needs.is_empty() {
            true => String::new(),
            false => format!("lends {}", needs.join(", ")),
        };
        let clause = Clause { text, at: sig.sig.lends_span };
        for (name, at) in &given {
            if !said.contains(&name.as_str()) {
                let text = format!("no `lends` says that another thread is given `{name}`");
                self.say(
                    codes::LENDS_NOT_DECLARED,
                    *at,
                    text,
                    Told::Lends { lent: name.clone(), clause: clause.clone() },
                );
            }
        }
        // What a part left out by an `#if` lends is not to be seen here (T-1568).
        for path in sig.sig.lends.iter().filter(|_| !sig.sig.part_left_out) {
            let name = &path.root.name;
            if !given.iter().any(|(n, _)| n == name) {
                let text = format!("`lends {name}`, and nothing gives it to another thread");
                self.say(
                    codes::LENDS_NEVER_HAPPENS,
                    path.span,
                    text,
                    Told::LendsNever { lent: name.clone(), clause: clause.clone() },
                );
            }
        }
    }
}
