//! What must hold of every [`Steps`], checked by running it.
//!
//! `settle.rs` works out what each end does with one state for each block, joined from every way
//! into it; this keeps the ways apart, by each state a name may be in where a block starts, there
//! or not and with what moved out of it, so a mistake in the one is not made again in the other.
//! What one name holds never says which way another's went, so each has its own states.
//!
//! What it holds a lowering to:
//!
//! - every block is reached, and every name and block an instruction has exists;
//! - an operand, and the root of every place, is there on every way to where it is read, and no
//!   part that was moved out is read, borrowed or taken again;
//! - a name that owns, or that something borrows, is not there where it is made;
//! - it ends, or is moved, on every way out, exactly once; its `maybe` is said where it is there
//!   on some ways and not on others, and only there; and so is what a write finds;
//! - what ends with nothing to drop has nothing to drop;
//! - a value that owns is never copied, and one that is a temporary is taken whole, by one
//!   instruction; a local is only ever moved by a move;
//! - every step of every path is one the type it is taken from has;
//! - [`super::Step::Unknown`] is only where [`Steps::unknown`] says why.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use dz_check::TypeTable;
use dz_hir::ty::Ty;
use dz_span::Span;

use super::types::{self, drop_order, part_of};
use super::{
    BlockId, Case, Element, Ending, Given, Instr, NameId, NameKind, Old, Op, Path, Step, Steps,
    Terminator,
};

/// Something a [`Steps`] says that cannot be.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Fault {
    pub what: &'static str,
    /// The name or the place it is about, by its number, for one that reads the print.
    pub about: String,
    pub block: BlockId,
    pub span: Span,
}

pub fn check(steps: &Steps, table: &TypeTable) -> Vec<Fault> {
    let mut c = Checker {
        steps,
        table,
        faults: Vec::new(),
        said: HashSet::new(),
        seen: HashMap::new(),
        at: BlockId(0),
    };
    c.shape();
    if !c.faults.is_empty() {
        return c.faults;
    }
    c.types();
    c.walk();
    c.flags();
    c.faults
}

struct Checker<'a> {
    steps: &'a Steps,
    table: &'a TypeTable,
    faults: Vec<Fault>,
    said: HashSet<Fault>,
    /// For each instruction that asks whether something is there, the answers it got: there,
    /// and gone.
    seen: HashMap<(BlockId, usize), (bool, bool)>,
    at: BlockId,
}

/// What one way to here left of a name.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
struct One {
    /// Whether it holds a value.
    there: bool,
    /// The parts moved out of it, when it does.
    holes: BTreeSet<Vec<StepKey>>,
    /// Whether it is an optional known to hold nothing.
    empty: bool,
}

/// What each name may be, by every way to here; one with no entry was never made.
type Now = BTreeMap<NameId, BTreeSet<One>>;

/// A part's step, with an order.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum StepKey {
    Field(String),
    Part(usize),
}

fn keys(steps: &[Step]) -> Vec<StepKey> {
    let each = steps.iter().map_while(|s| match s {
        Step::Field(n) => Some(StepKey::Field(n.to_string())),
        Step::Part(i) => Some(StepKey::Part(*i)),
        _ => None,
    });
    each.collect()
}

impl One {
    fn there() -> One {
        One { there: true, ..One::default() }
    }

    /// Whether a part at or above `part` was moved out.
    fn above(&self, part: &[StepKey]) -> bool {
        self.holes.iter().any(|h| part.starts_with(h))
    }

    /// Whether one within it was.
    fn below(&self, part: &[StepKey]) -> bool {
        self.holes.iter().any(|h| h.len() > part.len() && h.starts_with(part))
    }

    /// Whether `part` is there, whatever was moved out of it.
    fn has(&self, part: &[StepKey]) -> bool {
        self.there && !self.above(part)
    }
}

impl Checker<'_> {
    fn fault(&mut self, what: &'static str, about: String, span: Span) {
        let f = Fault { what, about, block: self.at, span };
        if self.said.insert(f.clone()) {
            self.faults.push(f);
        }
    }

    fn name(&self, n: NameId) -> String {
        format!("name {} ({:?})", n.0, self.steps.names[n.index()].kind)
    }

    /// Whether the end of `n` is told.
    fn told(&self, n: NameId) -> bool {
        let n = &self.steps.names[n.index()];
        n.owns || n.kept
    }

    /// Whether a name is there from the start of the program to its end.
    fn lasts(&self, n: NameId) -> bool {
        matches!(
            self.steps.names[n.index()].kind,
            NameKind::Static(_) | NameKind::Const(_) | NameKind::Literal(_)
        )
    }

    fn any_span(&self) -> Span {
        self.steps.names.first().map_or(Span::new(0, 0), |n| n.span)
    }

    // --- what needs no way through -----------------------------------------------------

    fn shape(&mut self) {
        let (names, blocks) = (self.steps.names.len(), self.steps.blocks.len());
        let span = self.any_span();
        let mut reached = vec![false; blocks];
        let mut work = vec![self.steps.entry];
        while let Some(b) = work.pop() {
            if b.index() >= blocks {
                self.fault("a block that is not there", format!("b{}", b.0), span);
                continue;
            }
            if !std::mem::replace(&mut reached[b.index()], true) {
                work.extend(self.steps.blocks[b.index()].end.targets());
            }
        }
        for (i, r) in reached.iter().enumerate() {
            if !r {
                self.at = BlockId(i as u32);
                self.fault("a block nothing reaches", format!("b{i}"), span);
            }
        }
        let steps = self.steps;
        let mut unknown = 0;
        for (i, b) in steps.blocks.iter().enumerate() {
            self.at = BlockId(i as u32);
            let mut all: Vec<(NameId, Span)> = Vec::new();
            for i in &b.instrs {
                all.extend(i.op.operands().into_iter().chain(i.op.to()).map(|n| (n, i.span)));
                if let Some(p) = i.op.place() {
                    all.extend(names_in(p).map(|n| (n, i.span)));
                    unknown += p.steps.iter().filter(|s| **s == Step::Unknown).count();
                }
            }
            all.extend(asked_by(&b.end).into_iter().map(|n| (n, span)));
            for (n, at) in all {
                if n.index() >= names {
                    self.fault("a name that is not there", format!("name {}", n.0), at);
                }
            }
        }
        if unknown > 0 && steps.unknown.is_empty() {
            self.fault("an unknown step with no reason", String::new(), span);
        }
    }

    fn types(&mut self) {
        let steps = self.steps;
        for (i, b) in steps.blocks.iter().enumerate() {
            self.at = BlockId(i as u32);
            for i in &b.instrs {
                let Some(p) = i.op.place() else { continue };
                let Some(ty) = self.walk_path(p, i.span) else { continue };
                if let Op::Read { moved: false, to, .. } = i.op {
                    let keeps = steps.names.get(to.index()).is_none_or(|n| n.owns);
                    if keeps && types::owns(self.table, &ty) {
                        self.fault("a value that owns is copied", self.path(p), i.span);
                    }
                }
            }
            if let Terminator::Switch { on, .. } = &b.end {
                let span = b.instrs.last().map_or(steps.names[on.root.index()].span, |i| i.span);
                self.walk_path(on, span);
            }
        }
    }

    fn walk_path(&mut self, p: &Path, span: Span) -> Option<Ty> {
        let mut t = (self.steps.names[p.root.index()].ty.clone(), false);
        for s in &p.steps {
            match types::step_type(self.table, &t.0, t.1, s) {
                Ok(next) => t = next,
                Err(why) => {
                    let about = format!("{} at {s:?} of {:?}", self.path(p), t.0);
                    self.fault(why, about, span);
                    return None;
                }
            }
        }
        Some(t.0)
    }

    fn path(&self, p: &Path) -> String {
        format!("{}{:?}", self.name(p.root), p.steps)
    }

    // --- each way through --------------------------------------------------------------

    /// Finds what each name may be where each block starts, then says what is wrong.
    fn walk(&mut self) {
        let steps = self.steps;
        let mut start = Now::new();
        for (i, n) in steps.names.iter().enumerate() {
            let id = NameId(i as u32);
            if self.lasts(id) || matches!(n.kind, NameKind::Param(_)) {
                start.insert(id, BTreeSet::from([One::there()]));
            }
        }
        let kept = self.faults.len();
        let mut before: Vec<Option<Now>> = vec![None; steps.blocks.len()];
        before[steps.entry.index()] = Some(start);
        let mut work = BTreeSet::from([steps.entry]);
        while let Some(b) = work.pop_first() {
            for (to, now) in self.through(b, &before) {
                let changed = match &mut before[to.index()] {
                    Some(was) => join(was, now),
                    none => {
                        *none = Some(now);
                        true
                    }
                };
                if changed {
                    work.insert(to);
                }
            }
        }
        // What was said on the way was of states not all found yet, and is said again.
        self.faults.truncate(kept);
        self.said.clear();
        self.seen.clear();
        for b in 0..steps.blocks.len() as u32 {
            self.through(BlockId(b), &before);
        }
    }

    /// The states each block after `b` is reached in from it.
    fn through(&mut self, b: BlockId, before: &[Option<Now>]) -> Vec<(BlockId, Now)> {
        let Some(mut now) = before[b.index()].clone() else { return Vec::new() };
        let steps = self.steps;
        self.at = b;
        let block = &steps.blocks[b.index()];
        for (at, i) in block.instrs.iter().enumerate() {
            self.step(at, i, &mut now);
        }
        let span = block.instrs.last().map_or(self.any_span(), |i| i.span);
        match &block.end {
            Terminator::Return(n) => {
                if let Some(n) = n {
                    self.taken(*n, &mut now, span);
                }
                self.nothing_left(&now, span);
                Vec::new()
            }
            Terminator::Stop => Vec::new(),
            Terminator::Jump(to) => vec![(*to, now)],
            Terminator::Branch { on, yes, no } => {
                if let Some(on) = on {
                    self.read(*on, &now, span);
                }
                vec![(*yes, now.clone()), (*no, now)]
            }
            Terminator::Switch { on, cases } => {
                self.place(on, &now, span);
                let each = cases.iter().map(|(case, to)| {
                    let mut now = now.clone();
                    if *case == Case::Empty && on.steps.is_empty() {
                        change(&mut now, on.root, |one| one.empty = one.there);
                    }
                    (*to, now)
                });
                each.collect()
            }
        }
    }

    fn nothing_left(&mut self, now: &Now, span: Span) {
        for (n, states) in now {
            if !self.lasts(*n) && self.told(*n) && states.iter().any(|s| s.there) {
                self.fault("left without ending", self.name(*n), span);
            }
        }
    }

    fn read(&mut self, n: NameId, now: &Now, span: Span) {
        if any(now, n, |s| !s.there) {
            self.fault("read before it is there, or after it ended", self.name(n), span);
        }
        if any(now, n, |s| s.there && !s.holes.is_empty()) {
            self.fault("read with a part of it gone", self.name(n), span);
        }
    }

    /// `n` is an operand: what owns is its taker's from here.
    fn taken(&mut self, n: NameId, now: &mut Now, span: Span) {
        self.read(n, now, span);
        let name = &self.steps.names[n.index()];
        if name.owns {
            if name.kind != NameKind::Temp {
                self.fault("a name of the program's taken with no move", self.name(n), span);
            }
            now.insert(n, BTreeSet::from([One::default()]));
        }
    }

    /// `p` is read: its root is there, and so is every part on the way, and in it.
    fn place(&mut self, p: &Path, now: &Now, span: Span) {
        self.reached(p, now, span);
        let at = keys(&p.steps);
        if p.steps.len() == at.len() && any(now, p.root, |s| s.there && s.below(&at)) {
            self.fault("a place with a part of it gone", self.path(p), span);
        }
    }

    fn reached(&mut self, p: &Path, now: &Now, span: Span) {
        for n in names_in(p).skip(1) {
            self.read(n, now, span);
        }
        // A `defer` may read what a `return` took, where it was.
        if self.steps.names[p.root.index()].handed {
            return;
        }
        let at = keys(&p.steps);
        if any(now, p.root, |s| !s.there) {
            self.fault("a place in what is not there", self.path(p), span);
        }
        if any(now, p.root, |s| s.there && s.above(&at)) {
            self.fault("a place that was moved out", self.path(p), span);
        }
    }

    /// The part of `p`'s root that ends on its own and is what `p` names, or is all there is
    /// at `p`; none where `p` is within one, or in another's memory.
    fn part(&self, p: &Path) -> Option<Vec<StepKey>> {
        let ty = &self.steps.names[p.root.index()].ty;
        let (len, whole) = part_of(self.table, ty, &p.steps);
        whole.then(|| keys(&p.steps[..len]))
    }

    fn made(&mut self, n: NameId, now: &mut Now, span: Span) {
        if self.told(n) && any(now, n, |s| s.there) {
            self.fault("made where it still is", self.name(n), span);
        }
        now.insert(n, BTreeSet::from([One::there()]));
    }

    /// Notes whether what the instruction at `at` asks about was there.
    fn asked(&mut self, at: usize, there: bool) {
        let seen = self.seen.entry((self.at, at)).or_default();
        if there {
            seen.0 = true;
        } else {
            seen.1 = true;
        }
    }

    fn step(&mut self, at: usize, i: &Instr, now: &mut Now) {
        let span = i.span;
        if let Op::Use { name } = &i.op {
            self.read(*name, now, span);
            return;
        }
        for n in i.op.operands() {
            self.taken(n, now, span);
        }
        match &i.op {
            Op::Borrow { to, place, .. } => {
                self.place(place, now, span);
                self.made(*to, now, span);
            }
            Op::Read { to, place, moved } => {
                self.place(place, now, span);
                if *moved {
                    self.moved(place, now);
                }
                self.made(*to, now, span);
            }
            Op::Write { place, old, .. } => self.written(at, place, *old, now, span),
            Op::Call { to, .. } => {
                if let Some(to) = to {
                    self.made(*to, now, span);
                }
            }
            Op::Make { to, parts, .. } => {
                self.made(*to, now, span);
                for (step, given) in parts {
                    if let (Some(step), Given::Later) = (step, given) {
                        self.moved(&Path::of(*to).then(step.clone()), now);
                    }
                }
            }
            Op::End { place, how, maybe } => {
                self.ended(at, place, (*how, *maybe), now, span);
            }
            Op::Use { .. } | Op::Parallel { .. } => {}
        }
    }

    fn moved(&mut self, p: &Path, now: &mut Now) {
        if self.lasts(p.root) {
            return;
        }
        // From within a part it leaves an empty value of its type there (spec §6.4).
        let Some(part) = self.part(p) else { return };
        change(now, p.root, |s| {
            if part.is_empty() {
                *s = One::default();
            } else if s.there {
                s.holes.insert(part.clone());
            }
        });
    }

    fn written(&mut self, at: usize, p: &Path, old: Old, now: &mut Now, span: Span) {
        let part = self.part(p).filter(|k| k.len() == p.steps.len());
        let Some(part) = part.filter(|_| !self.lasts(p.root)) else {
            self.reached(p, now, span);
            return;
        };
        for n in names_in(p).skip(1) {
            self.read(n, now, span);
        }
        let handed = self.steps.names[p.root.index()].handed;
        let into = |s: &One| part.is_empty() || s.has(&part[..part.len() - 1]);
        if !handed && any(now, p.root, |s| !into(s)) {
            self.fault("a write into what is not there", self.path(p), span);
        }
        if any(now, p.root, |s| s.has(&part) && s.below(&part)) {
            self.fault("a write over a value with a part of it gone", self.path(p), span);
        }
        let there = any(now, p.root, |s| s.has(&part));
        let gone = any(now, p.root, |s| into(s) && !s.has(&part));
        let told = self.told(p.root);
        match old {
            Old::None if there && told => {
                self.fault("a write that forgets what was there", self.path(p), span);
            }
            Old::Value if gone && told => {
                self.fault("a write that ends what is not there", self.path(p), span);
            }
            Old::Maybe => {
                for there in [there.then_some(true), gone.then_some(false)].into_iter().flatten() {
                    self.asked(at, there);
                }
            }
            Old::None | Old::Value => {}
        }
        change(now, p.root, |s| {
            if part.is_empty() {
                *s = One::there();
            } else {
                s.holes.retain(|h| !h.starts_with(&part));
            }
        });
    }

    /// Whether nothing that owns is left of the part at `part`, a `t`.
    fn all_gone(&self, part: &[StepKey], t: &Ty, s: &One) -> bool {
        if !types::owns(self.table, t) || s.holes.contains(part) {
            return true;
        }
        let Some(order) = drop_order(self.table, t).filter(|_| s.below(part)) else {
            return false;
        };
        order.into_iter().all(|(step, t)| {
            let mut at = part.to_vec();
            at.extend(keys(&[step]));
            self.all_gone(&at, &t, s)
        })
    }

    fn ended(
        &mut self,
        at: usize,
        p: &Path,
        (how, maybe): (Ending, bool),
        now: &mut Now,
        span: Span,
    ) {
        if self.lasts(p.root) {
            self.fault("the end of what never ends", self.path(p), span);
            return;
        }
        let Some(part) = self.part(p).filter(|k| k.len() == p.steps.len()) else {
            // Storage the program itself looks after.
            self.reached(p, now, span);
            return;
        };
        let t = self.walk_path(p, span).unwrap_or(Ty::Error);
        let owns = self.steps.names[p.root.index()].owns;
        let states: Vec<One> = states(now, p.root).into_iter().collect();
        for s in &states {
            let there = s.has(&part);
            self.asked(at, there);
            if !there {
                if !maybe {
                    self.fault("an end of what is not there", self.path(p), span);
                }
                continue;
            }
            match how {
                Ending::Drop | Ending::DropRest if s.below(&part) => {
                    self.fault("a drop of a value with a part of it gone", self.path(p), span);
                }
                Ending::Gone if owns && !s.empty && !self.all_gone(&part, &t, s) => {
                    self.fault("storage gone with a value in it", self.path(p), span);
                }
                Ending::Drop | Ending::DropRest | Ending::Gone => {}
            }
        }
        change(now, p.root, |s| {
            if part.is_empty() {
                *s = One::default();
            } else if s.has(&part) {
                s.holes.retain(|h| !h.starts_with(&part));
                s.holes.insert(part.clone());
            }
        });
    }

    // --- what every way together says ---------------------------------------------------

    fn flags(&mut self) {
        let steps = self.steps;
        let mut asked: Vec<_> = self.seen.iter().map(|(k, v)| (*k, *v)).collect();
        asked.sort();
        for ((b, at), seen) in asked {
            self.at = b;
            let i = &steps.blocks[b.index()].instrs[at];
            let says = match &i.op {
                Op::End { maybe, .. } => *maybe,
                Op::Write { old, .. } => *old == Old::Maybe,
                _ => continue,
            };
            if says && seen != (true, true) {
                let about = i.op.place().map_or(String::new(), |p| self.path(p));
                self.fault("a `maybe` that is certain", about, i.span);
            }
        }
    }
}

/// What `n` may be.
fn states(now: &Now, n: NameId) -> BTreeSet<One> {
    now.get(&n).cloned().unwrap_or_else(|| BTreeSet::from([One::default()]))
}

/// Whether some way to here leaves `n` as `is` asks.
fn any(now: &Now, n: NameId, is: impl Fn(&One) -> bool) -> bool {
    match now.get(&n) {
        Some(states) => states.iter().any(is),
        None => is(&One::default()),
    }
}

fn change(now: &mut Now, n: NameId, f: impl Fn(&mut One)) {
    let each = states(now, n).into_iter().map(|mut s| {
        f(&mut s);
        s
    });
    now.insert(n, each.collect());
}

/// Whether `other` adds a way `now` had not.
fn join(now: &mut Now, other: Now) -> bool {
    let mut changed = false;
    for n in now.keys().copied().collect::<Vec<_>>() {
        if !other.contains_key(&n) {
            changed |= now.get_mut(&n).is_some_and(|s| s.insert(One::default()));
        }
    }
    for (n, states) in other {
        let mine = now.entry(n).or_insert_with(|| {
            changed = true;
            BTreeSet::from([One::default()])
        });
        for s in states {
            changed |= mine.insert(s);
        }
    }
    changed
}

/// The names a path is by: its root first, and what its elements are.
fn names_in(p: &Path) -> impl Iterator<Item = NameId> + '_ {
    std::iter::once(p.root).chain(p.steps.iter().filter_map(|s| match s {
        Step::Element(Element::Name { name, .. }) => Some(*name),
        _ => None,
    }))
}

/// The names a block's end is by.
fn asked_by(end: &Terminator) -> Vec<NameId> {
    match end {
        Terminator::Branch { on: Some(n), .. } | Terminator::Return(Some(n)) => vec![*n],
        Terminator::Switch { on, .. } => names_in(on).collect(),
        Terminator::Jump(_)
        | Terminator::Branch { on: None, .. }
        | Terminator::Return(None)
        | Terminator::Stop => Vec::new(),
    }
}
