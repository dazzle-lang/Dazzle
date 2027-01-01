//! What each slot views at one point of a body, and the three things asked of it: where a place
//! is ([`Walk::resolve`]), what an event does ([`Walk::event`]), and how the views in a value go
//! with it ([`Walk::flow`]).

use std::rc::Rc;

use dz_check::ItemSig;
use dz_check::TypeTable;
use dz_hir::ty::Ty;

use super::ends::{ends, ends_lender, Kind};
use super::known::{Shared, Type};
use super::place::{Hop, Place, Places, Root};
use super::slots::{Seen, Slot};
use super::Walk;
use crate::steps::{NameId, NameKind, Path, Step};

/// One thing a slot may view.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct View {
    pub at: Place,
    /// It is no place that is viewed, but the view struct with a `drop` that the view was got
    /// from, which ends it as it ends (D-0226).
    pub lender: bool,
    /// What ended it: one of [`Walk::reasons`], and 0 where nothing has.
    pub dead: u32,
}

/// The views of a value on its way from one place to another: the steps to each slot, the view's
/// type, and what it is of.
#[derive(Clone)]
pub struct Carried {
    pub ty: Ty,
    pub slots: Vec<(Shared<Hop>, Ty, Set)>,
}

impl Default for Carried {
    fn default() -> Self {
        Carried { ty: Ty::Error, slots: Vec::new() }
    }
}

impl Carried {
    pub fn all(&self) -> Set {
        self.slots.iter().fold(Set::default(), |a, (_, _, b)| union(&a, b))
    }

    /// A value that is this one or `other`.
    pub fn or(mut self, other: Carried) -> Carried {
        if self.slots.is_empty() {
            return other;
        }
        if self.slots.len() == other.slots.len() {
            for (mine, theirs) in self.slots.iter_mut().zip(&other.slots) {
                mine.2 = union(&mine.2, &theirs.2);
            }
            return self;
        }
        let all = union(&self.all(), &other.all());
        Carried { ty: Ty::Error, slots: vec![(Vec::new().into(), Ty::Error, all)] }
    }
}

impl View {
    pub fn of(at: Place) -> View {
        View { at, lender: false, dead: 0 }
    }
}

/// In order, with no two the same.
pub type Set = Rc<Vec<View>>;

/// More views than this in one slot are said by fewer, wider ones.
const MOST: usize = 48;

/// What each slot views, by its place. A body has some tens of them at once, so they are a list in
/// order: to copy one is what the check does most.
#[derive(Clone, Default, PartialEq)]
pub struct Slots(Vec<(Place, Set)>);

impl Slots {
    fn find(&self, p: Place) -> Result<usize, usize> {
        // Names are numbered as they are met, so the last is often the one that is asked for.
        match self.0.last() {
            Some((last, _)) if *last < p => Err(self.0.len()),
            _ => self.0.binary_search_by_key(&p, |(at, _)| *at),
        }
    }

    pub fn get(&self, p: &Place) -> Option<&Set> {
        self.find(*p).ok().map(|i| &self.0[i].1)
    }

    pub fn contains_key(&self, p: &Place) -> bool {
        self.find(*p).is_ok()
    }

    pub fn insert(&mut self, p: Place, views: Set) {
        match self.find(p) {
            Ok(i) => self.0[i].1 = views,
            Err(i) => self.0.insert(i, (p, views)),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Place, &Set)> {
        self.0.iter().map(|(p, views)| (p, views))
    }

    pub fn keys(&self) -> impl Iterator<Item = &Place> {
        self.0.iter().map(|(p, _)| p)
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut Set> {
        self.0.iter_mut().map(|(_, views)| views)
    }

    pub fn retain(&mut self, mut is_kept: impl FnMut(Place) -> bool) {
        self.0.retain(|(p, _)| is_kept(*p));
    }

    /// Both, with `join` of what the two have of one slot: `None` is of one that has none.
    pub fn joined(
        &self,
        other: &Slots,
        mut join: impl FnMut(Place, Option<&Set>, Option<&Set>) -> Set,
    ) -> Slots {
        let (mut a, mut b) = (self.0.iter().peekable(), other.0.iter().peekable());
        let mut out = Vec::with_capacity(self.0.len().max(other.0.len()));
        loop {
            let (mine, theirs) = match (a.peek(), b.peek()) {
                (Some((p, _)), Some((q, _))) => (p <= q, q <= p),
                (mine, theirs) => (mine.is_some(), theirs.is_some()),
            };
            let mine = if mine { a.next() } else { None };
            let theirs = if theirs { b.next() } else { None };
            let Some((p, _)) = mine.or(theirs) else { return Slots(out) };
            out.push((*p, join(*p, mine.map(|m| &m.1), theirs.map(|t| &t.1))));
        }
    }
}

impl Extend<(Place, Set)> for Slots {
    fn extend<I: IntoIterator<Item = (Place, Set)>>(&mut self, more: I) {
        for (p, views) in more {
            self.insert(p, views);
        }
    }
}

impl<'s> IntoIterator for &'s Slots {
    type Item = (&'s Place, &'s Set);
    type IntoIter = Box<dyn Iterator<Item = Self::Item> + 's>;

    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}

#[derive(Clone, Default)]
pub struct State {
    pub slots: Slots,
    /// Events at roots that a slot nothing has read yet may turn out to view.
    pub past: Vec<(Kind, Place, u32)>,
}

/// Whether what a view is of is a place that keeps one.
pub fn is_kept_view(seen: &Seen) -> bool {
    !seen.1 && matches!(seen.0, Ty::Ref { .. } | Ty::Slice { .. } | Ty::Str | Ty::CStr)
}

/// One set of both.
pub fn union(a: &Set, b: &Set) -> Set {
    if Rc::ptr_eq(a, b) || b.is_empty() {
        return a.clone();
    }
    if a.is_empty() || a == b {
        return b.clone();
    }
    // Both are in order.
    let mut out: Vec<View> = Vec::with_capacity(a.len() + b.len());
    let (mut a, mut b) = (a.iter().peekable(), b.iter().peekable());
    loop {
        let next = match (a.peek(), b.peek()) {
            (Some(x), Some(y)) if y < x => b.next(),
            (Some(_), _) => a.next(),
            (None, _) => b.next(),
        };
        let Some(v) = next else { return Rc::new(out) };
        if !out.last().is_some_and(|last| is_one(last, v)) {
            out.push(*v);
        }
    }
}

/// Whether the two are of one place, and both ended or neither: ended two ways is ended.
fn is_one(a: &View, b: &View) -> bool {
    a.at == b.at && a.lender == b.lender && (a.dead == b.dead || (a.dead != 0 && b.dead != 0))
}

/// `views` in order, one of each.
pub fn set(mut views: Vec<View>) -> Set {
    if views.len() > 1 {
        views.sort_unstable();
        views.dedup_by(|b, a| is_one(a, b));
    }
    Rc::new(views)
}

impl Walk<'_> {
    pub fn table(&self) -> &TypeTable {
        self.types.table
    }

    /// The place `hops` from `p`, and the slot there.
    pub fn child(&self, p: Place, hops: &[Hop], ty: &Ty) -> Place {
        let mut at = p;
        for (i, h) in hops.iter().enumerate() {
            let hint = (i + 1 == hops.len()).then_some((ty, false));
            at = self.places.child(at, h.clone(), hint);
        }
        at
    }

    /// The slots there are at `p` and under it, by its type.
    pub fn slots_at(&self, p: Place) -> Shared<(Place, Slot)> {
        self.places.slots_once(p, || {
            let slots = self.types.slots_of(&self.places.known_ty(p), self.places.memory(p));
            let at = |s: &Slot| {
                let at = self.child(p, &s.hops, &s.ty);
                let at = match s.rest {
                    true => self.places.child(at, Hop::Under(0), Some((&Ty::Error, false))),
                    false => at,
                };
                (at, s.clone())
            };
            slots.iter().map(at).collect::<Vec<_>>().into()
        })
    }

    /// Whether what is kept at `p` is a view that never ends, `const &str`.
    pub fn is_const(&self, p: Place) -> bool {
        matches!(self.places.known_ty(p).ty, Ty::ConstStr | Ty::ConstSlice(_) | Ty::ConstCStr)
            && !self.places.memory(p)
    }

    // --- what a slot holds -------------------------------------------------------------

    /// What the slot at `q` views.
    pub fn load(&self, st: &mut State, q: Place) -> Set {
        if self.places.is_outside(q) {
            return set(vec![View::of(q)]);
        }
        if self.is_const(q) {
            return self.forever();
        }
        let s = self.places.slot(q);
        let Some(base) = self.places.unknown_under(s) else { return self.load_one(st, s) };
        // Any slot under the base that may be of the type, and what was put somewhere there.
        let want = self.places.known_ty(s);
        let mut out = st.slots.get(&s).cloned().unwrap_or_default();
        for at in self.under(st, base) {
            if at != s && self.types.known_may_be(&self.places.known_ty(at), &want) {
                let held = self.load_one(st, at);
                out = union(&out, &held);
            }
        }
        if out.is_empty() {
            if let Some(v) = self.given(s) {
                out = set(vec![self.after_the_past(st, v)]);
            }
        }
        st.slots.insert(s, out.clone());
        out
    }

    /// Each slot at `base` or under it: by its type, and those something was put in.
    fn under(&self, st: &State, base: Place) -> Vec<Place> {
        let slots = self.slots_at(base);
        let mut out: Vec<Place> = (slots.iter())
            .filter(|(p, s)| !s.rest && *p != base)
            .map(|(p, _)| self.places.slot(*p))
            .collect();
        for k in st.slots.keys() {
            if *k != base && self.places.is_at_or_in(*k, base) && !out.contains(k) {
                out.push(*k);
            }
        }
        if slots.iter().any(|(_, s)| !s.rest && s.hops.is_empty()) {
            out.push(self.places.slot(base));
        }
        out
    }

    fn load_one(&self, st: &mut State, s: Place) -> Set {
        if let Some(found) = st.slots.get(&s) {
            return found.clone();
        }
        let out = self.unread(st, s);
        st.slots.insert(s, out.clone());
        out
    }

    /// What a slot nothing was put in, and nothing has read, holds: what was put somewhere above
    /// it, and what the caller left.
    pub fn unread(&self, st: &State, s: Place) -> Set {
        let mut out = Vec::new();
        let above = self.places.above(s);
        for above in &above[..above.len() - 1] {
            for any in self.places.slots_somewhere(*above) {
                out.extend(st.slots.get(&any).into_iter().flat_map(|held| held.iter().copied()));
            }
        }
        if let Some(v) = self.given(s) {
            out.push(self.after_the_past(st, v));
        }
        set(out)
    }

    fn after_the_past(&self, st: &State, v: View) -> View {
        let hit = st.past.iter().find(|(kind, q, _)| self.is_ended(*kind, *q, v));
        hit.map_or(v, |(_, _, why)| View { dead: *why, ..v })
    }

    /// What was in the slot `s` before the body began.
    pub fn given(&self, s: Place) -> Option<View> {
        self.places.given_once(s, || self.given_at(s))
    }

    fn given_at(&self, s: Place) -> Option<View> {
        if self.is_raw(s) {
            return Some(View::of(self.places.vouched()));
        }
        match self.places.root_of(s) {
            Root::Name(n) => {
                let is_param = self.places.steps.params.contains(&n);
                match self.places.steps.names[n.index()].kind {
                    _ if is_param => Some(View::of(self.caller(s))),
                    NameKind::Const(_) | NameKind::Literal(_) => {
                        Some(View::of(self.places.forever()))
                    }
                    NameKind::Static(_) => Some(View::of(self.caller(s))),
                    NameKind::Local(_)
                    | NameKind::Param(_)
                    | NameKind::Temp
                    | NameKind::Captures => None,
                }
            }
            Root::Static(_) | Root::Caller(_) | Root::Declared(_) => Some(View::of(self.caller(s))),
            // What an `Rc` keeps has no view in it (spec §14.5, `DZ0517`).
            Root::Shared(_) => Some(View::of(self.places.forever())),
            Root::Forever | Root::Vouched | Root::Lost => Some(View::of(s)),
        }
    }

    /// Whether `s` keeps a raw pointer that the check does not follow.
    pub(super) fn is_raw(&self, s: Place) -> bool {
        matches!(self.places.ty(s), Ty::Ptr { .. } | Ty::RawCStr) && !self.is_tied_pointer(s)
    }

    /// Whether a raw pointer at `s` is one the check follows: what no tie of its struct names
    /// says nothing of where it points (D-0240).
    pub(super) fn is_tied_pointer(&self, s: Place) -> bool {
        let above = self.places.above(s);
        above.iter().enumerate().skip(1).fold(true, |tied, (i, p)| {
            match self.places.parent(*p).expect("only the first is a root").1 {
                Hop::Field(name) | Hop::Overlaid(name) => {
                    let Ty::Named { sym, .. } = self.places.ty(above[i - 1]) else { return false };
                    self.types.is_tied(sym, &name)
                }
                Hop::Owned | Hop::Payload(_) => false,
                _ => tied,
            }
        })
    }

    /// Whether `p` is a field with a plain pointer that a tie of its struct names: the memory there is
    /// the struct's, as an `own` pointer's is (spec §6.7, T-1589). In a view struct it is what the
    /// struct views (T-1137).
    pub(super) fn is_owning_pointer(&self, p: Place) -> bool {
        matches!(self.places.ty(p), Ty::Ptr { .. })
            && matches!(self.places.parent(p), Some((_, Hop::Field(_))))
            && self.is_tied_field(p)
            && self.is_raw(p)
    }

    /// The root for what the caller put in the slot `s`. One of a type that leads to another of
    /// its own is one root for them all.
    pub(super) fn caller(&self, s: Place) -> Place {
        let ty = self.places.ty(s);
        let (seen, memory) = self.types.seen(&ty);
        let mut at = s;
        for _ in 0..12 {
            let Root::Caller(up) = self.places.root_of(at) else {
                return self.places.root(Root::Caller(s), &seen, memory);
            };
            let root = self.places.above(at)[0];
            let of = self.places.ty(root);
            // What functions captured is one place, of whatever types they are: one that captured
            // others would have a place for each order of them (T-1631).
            let is_one = of == seen || matches!((&of, &seen), (Ty::Fn { .. }, Ty::Fn { .. }));
            if is_one && self.places.memory(root) == memory {
                return root;
            }
            at = up;
        }
        self.places.lost()
    }

    /// Whether a caller's root stands for one thing, or for each of a chain of them.
    fn is_one_root(&self, root: Root) -> bool {
        let s = match root {
            Root::Caller(s) => s,
            Root::Shared(_) => return false,
            _ => return true,
        };
        if !self.places.is_one(s) || !self.is_one_root(self.places.root_of(s)) {
            return false;
        }
        let seen = self.types.seen(&self.places.ty(s));
        !self.leads_to(&seen, &seen, &mut Vec::new())
    }

    fn leads_to(&self, from: &Seen, to: &Seen, inside: &mut Vec<Seen>) -> bool {
        if inside.contains(from) || inside.len() > 12 {
            return inside.len() > 12;
        }
        inside.push(from.clone());
        self.types.slots(&from.0, from.1).iter().any(|s| {
            let seen = self.types.seen(&s.ty);
            seen == *to || self.leads_to(&seen, to, inside)
        })
    }

    /// Whether a write at `p` leaves nothing of what its slots held.
    pub fn is_one_place(&self, p: Place) -> bool {
        self.places.is_one(p) && self.is_one_root(self.places.root_of(p))
    }

    /// Puts `views` in the slot at `q`: in place of what is there, or beside it.
    pub fn store(&self, st: &mut State, q: Place, views: Set, replaces: bool) {
        if self.places.is_outside(q) {
            return;
        }
        // Nothing where a view goes is the check's loss, and is said to be.
        let views = if views.iter().all(|v| v.lender) {
            union(&views, &set(vec![View::of(self.nothing_known(q))]))
        } else {
            views
        };
        let s = self.places.slot(q);
        if replaces {
            st.slots.insert(s, self.narrowed(views));
            return;
        }
        if let Some(base) = self.places.unknown_under(s) {
            let ty = self.places.known_ty(s);
            for at in self.under(st, base) {
                if at != s && self.types.known_may_be(&self.places.known_ty(at), &ty) {
                    let held = self.load_one(st, at);
                    st.slots.insert(at, self.narrowed(union(&held, &views)));
                }
            }
        }
        let held = self.load_one(st, s);
        st.slots.insert(s, self.narrowed(union(&held, &views)));
    }

    /// What a view no one said anything of is of: a raw pointer is its writer's to answer for.
    pub fn nothing_known(&self, q: Place) -> Place {
        match self.places.ty(q) {
            Ty::Ptr { .. } | Ty::RawCStr => self.places.vouched(),
            _ => self.places.lost(),
        }
    }

    /// `views`, or fewer that stand for as many: those under one root are said by what holds
    /// them all.
    fn narrowed(&self, views: Set) -> Set {
        // Anywhere under a place is every one of those somewhere under it.
        let is_said = |v: &View| {
            let Some(base) = self.places.numbered_under(v.at) else { return false };
            // One of its own type, or of none, which may be any.
            let says = |at: &Place| {
                let ty = self.places.known_ty(*at);
                (ty.ty == Ty::Error || ty.ty == self.places.known_ty(v.at).ty)
                    && views.binary_search(&View { at: *at, ..*v }).is_ok()
            };
            self.places.slots_somewhere(base).iter().any(says)
        };
        let views = match views.iter().any(is_said) {
            true => set(views.iter().filter(|v| !is_said(v)).copied().collect()),
            false => views,
        };
        if views.len() <= MOST {
            return views;
        }
        let mut out: Vec<View> = Vec::new();
        let mut roots: Vec<(Root, bool, bool, Vec<Place>)> = Vec::new();
        for v in views.iter() {
            let key = (self.places.root_of(v.at), v.lender, v.dead != 0);
            match roots.iter_mut().find(|(r, l, d, _)| (*r, *l, *d) == key) {
                Some((.., places)) => places.push(v.at),
                None => roots.push((key.0, key.1, key.2, vec![v.at])),
            }
        }
        for (_, lender, dead, places) in roots {
            let whys = views.iter().filter(|v| v.dead != 0 && places.contains(&v.at));
            let dead = if dead { whys.map(|v| v.dead).min().unwrap_or(0) } else { 0 };
            if places.len() < 8 {
                out.extend(places.into_iter().map(|at| View { at, lender, dead }));
                continue;
            }
            let mut common = self.places.above(places[0]).to_vec();
            for p in &places[1..] {
                let above = self.places.above(*p);
                let same = common.iter().zip(&above).take_while(|(a, b)| a == b).count();
                common.truncate(same);
            }
            let base = *common.last().expect("they have a root in common");
            let ty = self.places.ty(places[0]);
            let hint = if places.iter().all(|p| self.places.ty(*p) == ty) {
                (ty, self.places.memory(places[0]))
            } else {
                (Ty::Error, false)
            };
            let at = self.places.child(base, Hop::Under(0), Some((&hint.0, hint.1)));
            out.push(View { at, lender, dead });
        }
        set(out)
    }

    /// Nothing is known of `n`'s slots any more: it holds nothing.
    pub fn forget(&self, st: &mut State, p: Place) {
        st.slots.retain(|k| !self.places.is_at_or_in(k, p));
    }

    // --- resolve -----------------------------------------------------------------------

    /// Where `path` is: each place it may be, with no reference on the way; and with each, what
    /// lent the way there. Every view gone through is given to `used`.
    pub fn resolve(&self, st: &mut State, path: &Path, used: &mut Vec<View>) -> Set {
        let root = self.places.name(path.root);
        let mut at = set(vec![View::of(if self.is_literal(path.root) {
            self.places.forever()
        } else {
            root
        })]);
        for step in &path.steps {
            at = match step {
                Step::Raw if at.iter().any(|v| !v.lender && self.is_owning_pointer(v.at)) => {
                    let mut out = Vec::new();
                    for v in at.iter() {
                        if !v.lender && self.is_owning_pointer(v.at) {
                            out.push(View { at: self.places.child(v.at, Hop::Owned, None), ..*v });
                        } else {
                            out.extend(self.followed(st, &set(vec![*v]), used).iter().copied());
                        }
                    }
                    set(out)
                }
                Step::Deref | Step::Raw => self.followed(st, &at, used),
                Step::Unknown => set(vec![View::of(self.places.lost())]),
                Step::Field(_)
                | Step::Overlaid(_)
                | Step::AnyField(_)
                | Step::Part(_)
                | Step::Parts(..)
                | Step::AnyPart
                | Step::Element(_)
                | Step::Range
                | Step::Payload(_)
                | Step::Some
                | Step::Ok
                | Step::Error
                | Step::Owned => {
                    let hop = self.places.hop_of(step);
                    let hint = match step {
                        Step::AnyField(t) => Some((&*t.0, false)),
                        _ => None,
                    };
                    set(at
                        .iter()
                        .map(|v| match v.lender {
                            true => *v,
                            false => View { at: self.places.child(v.at, hop.clone(), hint), ..*v },
                        })
                        .collect())
                }
            };
        }
        // `p^` of what `p` owns is the first there.
        let first = |v: &View| match self.places.parent(v.at) {
            Some((_, Hop::Owned)) => {
                let one = Hop::Element(crate::steps::Element::Literal(0));
                View { at: self.places.child(v.at, one, None), ..*v }
            }
            _ => *v,
        };
        match path.steps.last() {
            Some(Step::Owned) => set(at.iter().map(first).collect()),
            _ => at,
        }
    }

    /// What the views kept at each of `at` are of.
    pub fn followed(&self, st: &mut State, at: &Set, used: &mut Vec<View>) -> Set {
        let mut out: Vec<View> = at.iter().filter(|v| v.lender).copied().collect();
        for v in at.iter().filter(|v| !v.lender) {
            let seen = self.types.seen_of(&self.places.known_ty(v.at));
            let mut held = self.load(st, v.at);
            // A `&` of a view is the view, so there may be another place on the way.
            for _ in 0..4 {
                if held.iter().all(|h| h.lender || !self.is_on_the_way(h.at, &seen)) {
                    break;
                }
                let mut next = Vec::new();
                for h in held.iter() {
                    if h.lender || !self.is_on_the_way(h.at, &seen) {
                        next.push(*h);
                    } else {
                        used.push(*h);
                        let more = self.load(st, h.at);
                        next.extend(more.iter().map(|m| View { dead: m.dead.max(h.dead), ..*m }));
                    }
                }
                held = set(next);
            }
            if held.iter().all(|h| h.lender) {
                let lost = View::of(self.nothing_known(v.at));
                used.push(lost);
                out.push(lost);
            }
            used.extend(held.iter().copied());
            out.extend(held.iter().copied());
            out.extend(self.lenders(v.at));
        }
        set(out)
    }

    /// Whether what a reference should lead to, `seen`, is what the view kept at `at` is of.
    fn is_on_the_way(&self, at: Place, (seen, memory): &(Rc<Type>, bool)) -> bool {
        if self.places.is_outside(at)
            || matches!(
                seen.ty,
                Ty::Error | Ty::Fn { .. } | Ty::Param(_) | Ty::Assoc(_) | Ty::SelfTy
            )
            || self.places.memory(at)
        {
            return false;
        }
        let of = self.places.known_ty(at);
        if !matches!(
            of.ty,
            Ty::Ref { .. } | Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr
        ) {
            return false;
        }
        // An object is of the place a text is kept at, and not of the text (spec §7.6, r507).
        let is_object = matches!(&seen.ty, Ty::Named { sym, .. }
            if matches!(self.places.table.get(*sym), Some(ItemSig::Trait(_))));
        if is_object && !matches!(of.ty, Ty::Ref { .. }) {
            return false;
        }
        *memory || !self.types.known_alike(&of, seen)
    }

    /// Each view struct with a `drop` that `p` is in: what is got from one of its parts ends
    /// with it.
    pub fn lenders(&self, p: Place) -> Vec<View> {
        let found = self.places.lenders_once(p, || {
            let above = self.places.above(p).into_iter();
            let guards = above.filter(|a| {
                !self.places.memory(*a) && self.may_be_guard(&self.places.known_ty(*a))
            });
            guards.map(|at| View { at, lender: true, dead: 0 }).collect::<Vec<_>>().into()
        });
        found.to_vec()
    }

    /// [`super::slots::Types::may_be_guard`], of a type that is known.
    fn may_be_guard(&self, t: &Type) -> bool {
        match t.ty {
            Ty::Named { .. } => self.types.is_guard_of(t),
            _ => self.types.may_be_guard(&t.ty),
        }
    }

    // --- events ------------------------------------------------------------------------

    pub fn is_ended(&self, kind: Kind, q: Place, v: View) -> bool {
        if self.places.root_of(q) != self.places.root_of(v.at) {
            return false;
        }
        let ((qr, qh), (pr, ph)) = (self.places.path(q), self.places.path(v.at));
        if v.lender {
            return ends_lender((qr, &qh), (pr, &ph));
        }
        ends(kind, (qr, &qh), (pr, &ph))
    }

    /// Whether writing over what is at `p` ends anything at all.
    pub fn lets_go(&self, p: Place) -> bool {
        let ty = self.places.known_ty(p);
        match self.places.memory(p) {
            true => self.types.lets_go_at((ty.ty.clone(), true)),
            false => self.types.lets_go_of(&ty, false),
        }
    }

    /// Whether `kind` at `q` can end anything, by the type of what is there.
    pub fn is_event(&self, kind: Kind, q: Place) -> bool {
        if self.places.is_outside(q) {
            return false;
        }
        !matches!(kind, Kind::Written | Kind::Changed)
            || self.lets_go(q)
            || kind == Kind::Changed && self.places.is_a_class(q)
            || self.types.is_guard_of(&self.places.known_ty(q))
    }

    /// `kind` happens at `q`: every view it ends is ended, for the reason `why`.
    pub fn event(&self, st: &mut State, kind: Kind, q: Place, why: u32) {
        self.event_at(st, kind, q, why);
        for other in self.by_another_handle(q) {
            self.event_at(st, kind, other, why);
        }
    }

    fn event_at(&self, st: &mut State, kind: Kind, q: Place, why: u32) {
        if !self.is_event(kind, q) {
            return;
        }
        let q_root = self.places.root_of(q);
        if self.gathering.get() && self.telling.get() && matches!(q_root, Root::Shared(_)) {
            self.ended.borrow_mut().push((kind, q));
        }
        // What a parameter leads to may be in a static, which the caller cannot keep apart from
        // it: no signature says which statics a body reads (D-0094).
        let through = matches!(q_root, Root::Caller(_))
            .then(|| self.places.above(q)[0])
            .map(|r| (self.places.ty(r), self.places.memory(r)));
        let q_hops = self.places.path(q).1;
        for held in st.slots.values_mut() {
            let hit = |v: &View| {
                if v.dead != 0 {
                    return false;
                }
                let root = self.places.root_of(v.at);
                if root != q_root {
                    return through.is_some() && self.in_static(&through, kind, v);
                }
                let (q, p) = ((q_root, &*q_hops), (root, &*self.places.path(v.at).1));
                if v.lender {
                    ends_lender(q, p)
                } else {
                    ends(kind, q, p)
                }
            };
            if held.iter().any(&hit) {
                let next = held.iter().map(|v| if hit(v) { View { dead: why, ..*v } } else { *v });
                *held = set(next.collect());
            }
        }
        if !matches!(q_root, Root::Name(_))
            && !st.past.iter().any(|(k, p, _)| (*k, *p) == (kind, q))
        {
            st.past.push((kind, q, why));
            st.past.sort_unstable();
        }
    }

    /// The pointer kept at `q` was freed: what each other name of the body refers to there, or to a
    /// value it is in, would read it (T-1145). The place itself stays, so no clause says it, and
    /// nothing that a loop goes by ends; and `root`, the name that the pointer was read under, is
    /// followed part by part elsewhere, till it is given another ([`mod@crate::freed`]).
    pub fn freed_at(&self, st: &mut State, q: Place, root: NameId, why: u32) {
        if self.places.is_outside(q) {
            return;
        }
        let ((qr, qh), above) = (self.places.path(q), self.places.above(q));
        let param = self.param_of(q);
        let is_other = |slot: Place| match self.places.root_of(slot) {
            // The parameter that the place is reached through stands for what it refers to.
            Root::Name(n) if Some(n) != param => {
                let kind = &self.steps.names[n.index()].kind;
                n != root && matches!(kind, NameKind::Local(_) | NameKind::Param(_))
            }
            _ => false,
        };
        let hit = |v: &View| {
            let (vr, vh) = self.places.path(v.at);
            v.dead == 0
                && !v.lender
                && (above.contains(&v.at) || ends(Kind::Gone, (qr, &qh), (vr, &vh)))
        };
        let mut found = Vec::new();
        for (slot, held) in st.slots.iter().filter(|(slot, _)| is_other(**slot)) {
            if held.iter().any(hit) {
                let next = held.iter().map(|v| if hit(v) { View { dead: why, ..*v } } else { *v });
                found.push((*slot, set(next.collect())));
            }
        }
        for (slot, held) in found {
            st.slots.insert(slot, held);
        }
    }

    fn in_static(&self, through: &Option<Seen>, kind: Kind, v: &View) -> bool {
        let (Some(seen), Root::Static(sym)) = (through, self.places.root_of(v.at)) else {
            return false;
        };
        let Some(dz_check::ItemSig::Static(ty)) = self.table().get(sym) else { return true };
        let held = self.places.path(v.at).1.iter().any(Hop::is_let_go);
        (held || kind == Kind::Gone) && self.types.holds(&(ty.clone(), false), seen)
    }

    /// The elements of the memory `q` may have changed places (T-1138): a view of one known by
    /// its number is of any.
    pub fn moved_about(&self, st: &mut State, q: Place) {
        use crate::steps::Element;
        let ((qr, qh), places) = (self.places.path(q), &self.places);
        for held in st.slots.values_mut() {
            if held.iter().all(|v| places.root_of(v.at) != qr) {
                continue;
            }
            let next: Vec<View> = held
                .iter()
                .map(|v| {
                    let (root, hops) = places.path(v.at);
                    let is_known = |h: &Hop| {
                        matches!(h, Hop::Element(Element::Literal(_) | Element::Name { .. }))
                    };
                    if root != qr || hops.len() <= qh.len() || !hops.iter().any(is_known) {
                        return *v;
                    }
                    match super::ends::meet((qr, &qh), (root, &hops)) {
                        super::ends::Lie::Under(_) | super::ends::Lie::Perhaps(_) => {}
                        super::ends::Lie::Apart | super::ends::Lie::Above => return *v,
                    }
                    let at = places.above(v.at)[qh.len()];
                    View {
                        at: places.map_past(v.at, at, &|h| {
                            is_known(h).then_some(Hop::Element(Element::Any))
                        }),
                        ..*v
                    }
                })
                .collect();
            if next != **held {
                *held = set(next);
            }
        }
    }

    /// Each view with a step `f` maps has it mapped: a number ended, or is given again. Only
    /// places that are `among` those may have one.
    pub fn rename(
        &self,
        st: &mut State,
        among: impl Fn(Place) -> bool,
        f: &dyn Fn(&Hop) -> Option<Hop>,
    ) {
        for held in st.slots.values_mut() {
            if held.iter().any(|v| among(v.at) && self.places.map(v.at, f) != v.at) {
                let next = held.iter().map(|v| View { at: self.places.map(v.at, f), ..*v });
                *held = set(next.collect());
            }
        }
        let mut changed = false;
        for (_, q, _) in st.past.iter_mut().filter(|(_, q, _)| among(*q)) {
            let to = self.places.map(*q, f);
            changed |= to != *q;
            *q = to;
        }
        if changed {
            st.past.sort_unstable();
            st.past.dedup();
        }
    }

    // --- flow --------------------------------------------------------------------------

    /// The views in the value at `from`, slot by slot.
    pub fn take(&self, st: &mut State, from: Place) -> Carried {
        let ty = self.places.ty(from);
        if self.places.is_outside(from) {
            return Carried {
                ty,
                slots: vec![(Vec::new().into(), Ty::Error, set(vec![View::of(from)]))],
            };
        }
        // What is got from a part of a view struct with a `drop` ends with it; one that goes
        // itself takes its views along.
        let mut lent = self.lenders(from);
        lent.retain(|v| v.at != from);
        let lent = set(lent);
        let of = self.slots_at(from);
        let slots = of.iter().map(|(p, s)| {
            let held = self.load(st, *p);
            (s.hops.clone(), s.ty.clone(), union(&held, &lent))
        });
        Carried { ty, slots: slots.collect() }
    }

    /// Puts what was taken in the value at `to`, slot by slot.
    pub fn give(&self, st: &mut State, to: Place, carried: &Carried, replaces: bool) {
        for (slot, views) in self.paired(to, carried) {
            let views = self.as_kept(st, slot, views);
            self.store(st, slot, views, replaces);
        }
    }

    /// What of `carried` each slot of the value at `to` gets. Where the slots of the two types do
    /// not match one to one, each gets all.
    pub fn paired(&self, to: Place, carried: &Carried) -> Vec<(Place, Set)> {
        let slots = self.slots_at(to);
        let one_to_one = carried.slots.len() == slots.len()
            && (self.types.alike(&carried.ty, &self.places.ty(to))
                || (carried.slots.iter().zip(&slots))
                    .all(|((_, a, _), (_, b))| self.types.may_be(a, &b.ty)));
        let of = |(i, (at, _)): (usize, &(Place, Slot))| {
            let views = match (carried.slots.is_empty(), one_to_one) {
                (true, _) => self.of_no_view(&carried.ty, *at),
                (false, true) => carried.slots[i].2.clone(),
                (false, false) => carried.all(),
            };
            (*at, views)
        };
        slots.iter().enumerate().map(of).collect()
    }

    /// `views` as a slot of its type keeps them. A `&` of a view is the view, so where a `&&str`
    /// becomes a `&str`, what is kept is what the view was of, and not the place it was read from.
    pub(super) fn as_kept(&self, st: &mut State, slot: Place, views: Set) -> Set {
        let of = self.places.known_ty(slot);
        let refers = matches!(&of.ty, Ty::Ref { mutable: false, inner }
            if matches!(**inner, Ty::Ref { .. } | Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr));
        if refers || matches!(of.ty, Ty::Error | Ty::Ptr { .. } | Ty::Fn { .. }) {
            return views;
        }
        let seen = self.types.seen_of(&of);
        let mut held = views;
        for _ in 0..4 {
            if held.iter().all(|h| h.lender || !self.is_on_the_way(h.at, &seen)) {
                break;
            }
            let mut next = Vec::new();
            for h in held.iter() {
                if h.lender || !self.is_on_the_way(h.at, &seen) {
                    next.push(*h);
                } else {
                    let more = self.load(st, h.at);
                    next.extend(more.iter().map(|m| View { dead: m.dead.max(h.dead), ..*m }));
                }
            }
            held = set(next);
        }
        held
    }

    /// What a view made of a value that holds none is of: nothing, or, of a number, what
    /// `unsafe` says.
    fn of_no_view(&self, from: &Ty, to: Place) -> Set {
        let at = match from {
            Ty::Error => self.nothing_known(to),
            Ty::Int(_) | Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::RawCStr => self.places.vouched(),
            _ => self.places.forever(),
        };
        set(vec![View::of(at)])
    }

    /// Everything a value at `p` leads to: each slot it reaches, through what those view too.
    pub fn reached(&self, st: &mut State, p: Place) -> Vec<(Place, Set)> {
        let mut out: Vec<(Place, Set)> = Vec::new();
        let mut seen = vec![p];
        let mut next = vec![p];
        while let Some(at) = next.pop() {
            if out.len() > 512 {
                out.push((p, set(vec![View::of(self.places.lost())])));
                break;
            }
            for (slot, _) in self.slots_at(at) {
                if out.iter().any(|(s, _)| *s == slot) {
                    continue;
                }
                let held = self.load(st, slot);
                for v in held.iter().filter(|v| !v.lender && !self.places.is_outside(v.at)) {
                    if !seen.contains(&v.at) {
                        seen.push(v.at);
                        next.push(v.at);
                    }
                }
                out.push((slot, held));
            }
        }
        out
    }
}

impl Places<'_> {
    /// `p` with the steps past `from` mapped by `f`.
    pub fn map_past(&self, p: Place, from: Place, f: &dyn Fn(&Hop) -> Option<Hop>) -> Place {
        if p == from {
            return p;
        }
        let Some((up, hop)) = self.parent(p) else { return p };
        let new_up = self.map_past(up, from, f);
        let new_hop = f(&hop);
        if new_up == up && new_hop.is_none() {
            return p;
        }
        let (ty, memory) = (self.ty(p), self.memory(p));
        self.child(new_up, new_hop.unwrap_or(hop), Some((&ty, memory)))
    }
}
