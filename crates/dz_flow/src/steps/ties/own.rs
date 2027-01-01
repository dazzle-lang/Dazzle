//! A body held to its own signature (spec §6.7): what it returns is in its `in` (`DZ0414`), what
//! it ends of its caller's is in its `kills` (`DZ0415`), and what it leaves in what it was lent is
//! in its `sends` (`DZ0421`). What the clauses say is read by the same functions a call reads them
//! by, with the body's own parameters for arguments, as the caller left them.

use std::cell::RefCell;

use dz_check::FnSig;
use dz_diag::codes;
use dz_hir::ty::Ty;
use dz_hir::BodyOwner;

use super::callee::Sig;
use super::clauses::{Bind, Done, Own as Much, Want};
use super::ends::{meet, Kind, Lie};
use super::place::{Hop, Place, Root};
use super::slots::Slot;
use super::state::{set, Carried, Set, State, View};
use super::{At, Told, Walk};
use crate::steps::{Element, Given, Made, NameId, Op, Part, Step};

/// The body's own signature, as places.
pub(crate) struct Own {
    /// None where nothing is written: a default, a constant.
    sig: Option<Sig>,
    bind: Bind,
    /// The slots as the caller left them, whatever the body has done since.
    first: RefCell<State>,
    /// What it may end.
    kills: Vec<(Kind, Place)>,
    /// Whether the caller has no view of what it lends: an event, a test, a bench.
    is_entry: bool,
    /// Whether nothing that has a view into a static calls it: one of those that no library's is.
    is_uncalled: bool,
}

impl Walk<'_> {
    fn own(&self) -> &Own {
        self.own.get_or_init(|| {
            let sig = (self.steps.part == Part::Body).then(|| self.own_sig()).flatten();
            let mut params =
                self.steps.params.iter().skip(self.body.captures).map(|p| self.places.name(*p));
            let mut bind = Bind::default();
            let captures = self.steps.params.iter().take(self.body.captures);
            bind.env = captures.map(|p| self.places.name(*p)).collect();
            let mut first = State::default();
            let mut kills = Vec::new();
            if let Some(sig) = &sig {
                if sig.sig.takes_self.is_some() {
                    bind.this = params.next();
                }
                if let (BodyOwner::Drop(_), Some(this)) = (&self.body.owner, bind.this) {
                    // A `drop` lets go of all there is.
                    let this = set(vec![View::of(this)]);
                    let all = self.followed(&mut first, &this, &mut Vec::new());
                    kills.extend(all.iter().map(|v| (Kind::Gone, v.at)));
                }
                bind.params = params.map(|p| vec![p]).collect();
                bind.params.resize(sig.sig.params.len(), Vec::new());
                for path in &sig.sig.kills {
                    for n in self.named(&mut first, sig, &bind, path) {
                        let found = self.kills_of(&mut first, sig, &n);
                        kills.extend(found.into_iter().map(|(k, q, _)| (k, q)));
                    }
                }
            }
            let is_entry = sig.as_ref().is_some_and(|s| s.sig.entry_point);
            // A library's function calls the handler of its event, and may be called by one that has a
            // view of a static.
            let is_uncalled = is_entry && matches!(self.body.owner, BodyOwner::Fn(_));
            Own { sig, bind, first: RefCell::new(first), kills, is_entry, is_uncalled }
        })
    }

    /// The signature that the body is held to, where it has one.
    pub(super) fn own_signature(&self) -> Option<&Sig> {
        self.own().sig.as_ref()
    }

    /// `kind` at `q`, if it is memory of the caller's, has to be in the body's `kills`.
    pub(super) fn allowed(&self, at: At<'_>, kind: Kind, q: Place) {
        if !self.telling.get() || at.vouched {
            return;
        }
        let own = self.own();
        match self.places.root_of(q) {
            // An event's is lent the program's state, which nothing else has a view of (§3.1).
            Root::Caller(_) if !own.is_entry => {}
            // What `unsafe` does to a static is vouched for there (D-0094).
            Root::Static(_) if !own.is_uncalled && !at.is_unsafe => {}
            _ => return,
        }
        // What an `Rc` refers to is reached through a guard, which keeps it (spec §14.5): to let
        // a handle go ends nothing of the caller's.
        let is_said = !matches!(kind, Kind::Written | Kind::Changed)
            || self.types.must_say(&self.places.ty(q));
        if own.sig.is_none() || !is_said || self.is_covered(&own.kills, kind, q, 0) {
            return;
        }
        let shown = self.places.show(q);
        let killed = self.spelled(q);
        if !matches!(self.body.owner, BodyOwner::Closure { .. }) {
            let text = format!("no `kills` says that it ends {shown}");
            return self.say(codes::KILL_NOT_DECLARED, at.span, text, Told::Kill { killed });
        }
        // A closure writes no clause: it is a view of what it captured, and ends none of that; and of
        // the rest, what the `view fn` type it is made as allows (spec §7.8).
        let param = self.param_of(q);
        if param.is_some_and(|n| self.steps.params[..self.body.captures].contains(&n)) {
            let text = format!("the closure ends what it captured, {shown}");
            return self.say(
                codes::CLOSURE_KILLS_CAPTURE,
                at.span,
                text,
                Told::Captured { killed },
            );
        }
        let text = format!("the closure's type does not say that it ends {shown}");
        let of_static = param.is_none();
        let told = Told::TypeKills { killed, of_static };
        self.say(codes::FN_KILLS_TOO_MUCH, at.span, text, told);
    }

    /// The parameter that `q` is reached through, if it is memory of the caller's.
    pub(super) fn param_of(&self, q: Place) -> Option<NameId> {
        let Root::Caller(slot) = self.places.root_of(q) else { return None };
        match self.places.root_of(slot) {
            Root::Name(n) => Some(n),
            Root::Caller(_) => self.param_of(slot),
            _ => None,
        }
    }

    /// Whether one of `kills` says as much as `kind` at `q`, or several do between them, each a
    /// part of what is there.
    fn is_covered(&self, kills: &[(Kind, Place)], kind: Kind, q: Place, depth: u32) -> bool {
        let (er, eh) = self.places.path(q);
        let whole = kills.iter().any(|(k, p)| {
            let (kr, kh) = self.places.path(*p);
            // What is kept for a `T` may be what is kept for any one type, and is not said to be.
            let every = Hop::Key(self.places.type_number(&Ty::Error), false);
            let other_key = |(a, b): (&Hop, &Hop)| {
                matches!((a, b), (Hop::Key(..), Hop::Key(..)) if a != b && *a != every)
            };
            if kh.iter().zip(&eh).any(other_key) {
                return false;
            }
            match meet((kr, &kh), (er, &eh)) {
                Lie::Under(rest) => match (k, kind) {
                    (Kind::Gone, _)
                    | (Kind::Written | Kind::Changed, Kind::Written | Kind::Changed | Kind::Gone) => {
                        true
                    }
                    (Kind::Written | Kind::Changed, Kind::Memory) => {
                        rest.iter().any(Hop::is_let_go)
                    }
                    // A `String`'s text ends with the memory the `String` is in, wherever that text
                    // is (`ends`): it may be kept in place.
                    (Kind::Memory, Kind::Memory) => !rest.contains(&Hop::Owned),
                    (Kind::Memory, Kind::Written | Kind::Changed | Kind::Gone) => false,
                },
                Lie::Perhaps(_) => {
                    kh.iter().any(|h| matches!(h, Hop::Under(_)))
                        || *k != Kind::Memory && self.is_in_an_element(*p, q)
                }
                Lie::Apart | Lie::Above => false,
            }
        });
        if whole {
            return true;
        }
        if kind == Kind::Memory || depth > 8 {
            return false;
        }
        match self.parts_let_go(q) {
            Some(parts) => {
                !parts.is_empty()
                    && parts.into_iter().all(|(k, p)| self.is_covered(kills, k, p, depth + 1))
            }
            None => false,
        }
    }

    /// Whether `q` is in one of the elements `every` names all of: what is somewhere in the memory of
    /// a sequence, and is a value and no sequence, is an element of it, or in one.
    fn is_in_an_element(&self, every: Place, q: Place) -> bool {
        let Some((memory, Hop::Element(Element::Any))) = self.places.parent(every) else {
            return false;
        };
        let (above, depth) = (self.places.above(q), self.places.above(memory).len());
        let Some(at) = above.get(depth) else { return false };
        self.places.memory(memory)
            && above[depth - 1] == memory
            && self.places.parent(*at).is_some_and(|(_, h)| h.is_unknown())
            && !self.places.memory(*at)
    }

    /// What writing over `q` ends, part by part; none where a part is one no clause can name.
    fn parts_let_go(&self, q: Place) -> Option<Vec<(Kind, Place)>> {
        match self.places.ty(q) {
            // It lets go of its memory, and drops nothing that is in it (§6.2).
            Ty::OwnPtr { .. } => Some(vec![(Kind::Memory, self.places.child(q, Hop::Owned, None))]),
            Ty::Array { elem, .. } if self.types.must_say(&elem) => {
                Some(vec![(Kind::Written, self.places.child(q, Hop::Element(Element::Any), None))])
            }
            Ty::Tuple(parts) => {
                let owning = parts.iter().enumerate().filter(|(_, t)| self.types.must_say(t));
                Some(
                    owning
                        .map(|(i, _)| (Kind::Written, self.places.child(q, Hop::Part(i), None)))
                        .collect(),
                )
            }
            Ty::Named { sym, args } => {
                let s = match self.table().get(sym) {
                    Some(dz_check::ItemSig::Struct(s)) if !s.is_union => s,
                    _ => return None,
                };
                let tys = self.table().field_types(sym, &args, &s.fields);
                let mut out = Vec::new();
                for (f, t) in s.fields.iter().zip(&tys) {
                    if f.in_union {
                        return None;
                    }
                    let at = self.places.child(q, Hop::Field(f.name.as_str().into()), None);
                    if matches!(self.places.parent(at), Some((_, Hop::Inline))) {
                        out.push((Kind::Memory, at));
                    } else if self.types.must_say(t) {
                        out.push((Kind::Written, at));
                    }
                }
                Some(out)
            }
            _ => None,
        }
    }

    // --- what it leaves in what it was lent ---------------------------------------------

    /// The value `carried` is kept at `place`: where that is the caller's, each view in it has to
    /// be one the signature says may go there.
    pub(super) fn kept(&self, st: &mut State, at: At<'_>, place: Place, carried: &Carried) {
        if !self.telling.get()
            || !matches!(self.places.root_of(place), Root::Caller(_) | Root::Static(_))
        {
            return;
        }
        for (slot, views) in self.paired(place, carried) {
            self.keeps(st, at, slot, &views);
        }
    }

    pub(super) fn keeps(&self, _st: &mut State, at: At<'_>, slot: Place, views: &Set) {
        if !self.telling.get() {
            return;
        }
        let own = self.own();
        let Some(sig) = &own.sig else { return };
        let home = self.places.root_of(slot);
        // Such a pointer says nothing of where it points, wherever that is (D-0240).
        if self.is_raw(slot) {
            return;
        }
        for v in views.iter().filter(|v| !v.lender && v.dead == 0) {
            match self.places.root_of(v.at) {
                Root::Forever | Root::Vouched | Root::Lost => continue,
                // It ends with its guard, before the body does.
                Root::Shared(_) => continue,
                // It dies with the body, before the caller sees it: `returns` says so.
                Root::Name(_) => continue,
                // The caller takes it that a value's views may be left anywhere under what any of
                // them of one type was of (`Walk::walked_down`).
                Root::Caller(_) if self.is_led_to(&sig.sig, v.at, home, slot) => continue,
                Root::Caller(_) | Root::Static(_) | Root::Declared(_) => {}
            }
            if self.is_sent(own, sig, slot, *v) {
                continue;
            }
            let text = format!(
                "no `sends` says that a view of {} goes to {}",
                self.places.show(v.at),
                self.places.show(slot)
            );
            let told = Told::Send { from: self.spelled(v.at), to: self.spelled(slot) };
            self.say(codes::SEND_NOT_DECLARED, at.span, text, told);
        }
    }

    /// Whether what the caller put in a slot at `home` that may be as `slot` is led to `p`, one
    /// after another.
    fn is_led_to(&self, sig: &FnSig, p: Place, home: Root, slot: Place) -> bool {
        let as_slot = |p: Place| {
            let p = self.places.slot(p);
            Slot { hops: self.places.path(p).1, ty: self.places.ty(p), rest: false }
        };
        let to = as_slot(slot);
        let mut at = p;
        for _ in 0..24 {
            let root = self.places.root_of(at);
            // It is in what the slot is in, which is nothing that a caller could tell; and what a
            // pointer without a type of its own points at, `unsafe` answers for.
            if root == home {
                return at == p && matches!(to.ty, Ty::Ptr { .. } | Ty::RawCStr);
            }
            let Root::Caller(up) = root else { return false };
            if self.places.root_of(up) == home
                && self.may_go(&to, &as_slot(up))
                && !self.is_out_of_reach(sig, slot, up)
            {
                return true;
            }
            at = up;
        }
        false
    }

    /// Whether `slot` is at one of `to`, or somewhere those lead ([`Walk::lent_from`]).
    fn is_lent_from(&self, to: &[(Place, Place)], slot: Place) -> bool {
        let mut at = slot;
        for _ in 0..24 {
            let (sr, sh) = self.places.path(at);
            let is_at = to.iter().any(|(t, _)| {
                let (tr, th) = self.places.path(*t);
                matches!(meet((tr, &th), (sr, &sh)), Lie::Under(_))
            });
            if is_at {
                return true;
            }
            let Root::Caller(up) = sr else { return false };
            at = up;
        }
        false
    }

    fn is_sent(&self, own: &Own, sig: &Sig, slot: Place, v: View) -> bool {
        let mut first = own.first.borrow_mut();
        let first = &mut *first;
        let want = self.places.ty(slot);
        sig.sig.sends.iter().any(|send| {
            let to = self.targets(first, sig, &own.bind, &send.to);
            if !self.is_lent_from(&to, slot) {
                return false;
            }
            let mut may = Vec::new();
            for (p, much) in self.sent_from(first, sig, &own.bind, &send.what) {
                let want = Want::new(&want, ((u32::MAX - 1, 0), 0));
                self.views_from(first, p, much, &want, &mut Done::default(), &mut may);
                if much != Much::No {
                    // Of what it was lent, anything there.
                    let any = Some((&Ty::Error, false));
                    may.push(View::of(self.places.child(p.0, Hop::Under(0), any)));
                }
            }
            self.is_among(&set(may), v)
        })
    }

    // --- what it returns ----------------------------------------------------------------

    /// The value of `n`, which the body returns, is used: all that is in it has to be good.
    pub(super) fn gives_back(&self, st: &mut State, at: At<'_>, n: NameId) {
        if self.is_literal(n) {
            return;
        }
        // Got from a value this was given, which is dropped here: whoever calls this with a view
        // struct that has a `drop` is told, where the type is known (T-1119).
        let of_a_parameter = |v: &View| {
            v.lender
                && matches!(self.places.ty(v.at), Ty::Param(_) | Ty::Assoc(_))
                && matches!(self.places.root_of(v.at),
                    Root::Name(n) if self.is_given(n, 0))
        };
        for (slot, _) in self.slots_at(self.places.name(n)) {
            let held = self.load(st, slot);
            if held.iter().all(|v| v.lender) {
                self.used(at, &[View::of(self.nothing_known(slot))]);
            }
            let held: Vec<View> = held.iter().filter(|v| !of_a_parameter(v)).copied().collect();
            self.used(at, &held);
        }
    }

    /// What a body returns by `n`, where `unsafe` answers for where that points. Of what the body
    /// itself ends no `unsafe` can say so: that is left as it is.
    pub(super) fn answered_for(&self, n: NameId, carried: &mut Carried) {
        if !self.is_answered_for(n, 0) {
            return;
        }
        for (_, _, views) in &mut carried.slots {
            let of = |v: &View| match self.places.root_of(v.at) {
                Root::Caller(_) | Root::Static(_) if v.dead == 0 => View::of(self.places.vouched()),
                _ => *v,
            };
            *views = set(views.iter().map(of).collect());
        }
    }

    /// Whether `unsafe` answers for where `n` points: it is a raw pointer that an `unsafe` block
    /// gives, or is made of one that such a block cast (spec §5.2, `return unsafe { p }`).
    fn is_answered_for(&self, n: NameId, depth: usize) -> bool {
        let raw = |n: NameId| matches!(self.steps.names[n.index()].ty, Ty::Ptr { .. });
        let mut made =
            self.steps.blocks.iter().flat_map(|b| &b.instrs).filter_map(|i| match &i.op {
                Op::Read { to, place, .. } if *to == n => {
                    let from = place.steps.iter().all(|s| *s == Step::Some).then_some(place.root);
                    Some((i.is_unsafe, false, from))
                }
                Op::Make { to, what, parts } if *to == n => match parts[..] {
                    [(_, Given::Value(from))] => {
                        let is_cast = *what == Made::Convert && raw(n) && raw(from);
                        Some((i.is_unsafe, is_cast, Some(from)))
                    }
                    _ => Some((false, false, None)),
                },
                // What a cast pointer points at is taken through it.
                Op::Borrow { to, place, .. } if *to == n => {
                    let from = (place.steps.first() == Some(&Step::Raw)).then_some(place.root);
                    Some((i.is_unsafe, false, from))
                }
                Op::Call { to: Some(to), .. } if *to == n => Some((i.is_unsafe, false, None)),
                Op::Write { place, .. } if place.root == n => Some((false, false, None)),
                _ => None,
            });
        let (Some((is_unsafe, is_cast, from)), None) = (made.next(), made.next()) else {
            return false;
        };
        is_unsafe
            && (is_cast
                || depth == 0 && raw(n)
                || depth < 8 && from.is_some_and(|m| self.is_answered_for(m, depth + 1)))
    }

    /// Whether what `n` holds is a parameter's value, and it all: the parameter, or a name that
    /// one such is moved into whole and nothing else is, as a loop's iterator is.
    fn is_given(&self, n: NameId, depth: usize) -> bool {
        if self.steps.params.contains(&n) {
            return true;
        }
        let mut from = Vec::new();
        for i in self.steps.blocks.iter().flat_map(|b| &b.instrs) {
            match &i.op {
                Op::Read { to, place, .. } if *to == n => {
                    from.push(place.steps.is_empty().then_some(place.root));
                }
                Op::Write { place, value, .. } if place.root == n => {
                    from.push(place.steps.is_empty().then_some(*value));
                }
                Op::Borrow { to, .. } | Op::Make { to, .. } | Op::Call { to: Some(to), .. }
                    if *to == n =>
                {
                    from.push(None);
                }
                _ => {}
            }
        }
        let is_it = |m: &Option<NameId>| m.is_some_and(|m| self.is_given(m, depth + 1));
        depth < 8 && !from.is_empty() && from.iter().all(is_it)
    }

    /// The body returns `value`.
    pub(super) fn returns(&self, st: &mut State, at: At<'_>, value: Option<NameId>) {
        if !self.telling.get() {
            return;
        }
        let own = self.own();
        let Some(sig) = &own.sig else { return };
        if let Some(n) = value.filter(|n| !self.is_literal(*n)) {
            let whole = self.places.name(n);
            for (i, (slot, s)) in self.slots_at(whole).into_iter().enumerate() {
                let may = {
                    let mut first = own.first.borrow_mut();
                    self.result(&mut first, at, sig, &own.bind, &s.ty, (slot, whole), i as u32)
                };
                let held = self.load(st, slot);
                for v in held.iter().filter(|v| !v.lender && v.dead == 0) {
                    if matches!(
                        self.places.root_of(v.at),
                        Root::Forever | Root::Vouched | Root::Lost | Root::Shared(_)
                    ) || self.is_among(&may, *v)
                    {
                        continue;
                    }
                    if self.is_answered_for(n, 0) {
                        continue;
                    }
                    let allowed: Vec<String> = may.iter().map(|m| self.places.show(m.at)).collect();
                    let text = format!(
                        "a view of {} is returned, and its `in` says {}",
                        self.places.show(v.at),
                        allowed.join(", ")
                    );
                    self.say(
                        codes::RETURN_OUTSIDE_TIE,
                        at.span,
                        text,
                        Told::Return { of: self.spelled(v.at) },
                    );
                }
            }
        }
        // What the caller lent holds only what is good when it is given back.
        for (slot, held) in &st.slots {
            if !matches!(self.places.root_of(*slot), Root::Caller(_) | Root::Static(_)) {
                continue;
            }
            for v in held.iter().filter(|v| v.dead != 0) {
                // The caller has it end as well, by the clause that says so, wherever it is.
                let mut said = own.kills.iter();
                if said.any(|(kind, q)| self.is_ended(*kind, *q, View { dead: 0, ..*v })) {
                    continue;
                }
                let (_, why) = self.reasons.borrow()[v.dead as usize];
                let text = format!(
                    "{} is given back with a view of {}, and {why}",
                    self.places.show(*slot),
                    self.places.show(v.at)
                );
                self.say(codes::USE_AFTER_KILL, at.span, text, self.told_given_back(*slot, *v));
            }
        }
    }

    /// Whether `v` is of a place that one of `may` says: the same, or somewhere under one that
    /// says only that.
    fn is_among(&self, may: &Set, v: View) -> bool {
        may.iter().any(|m| !m.lender && (m.at == v.at || self.is_in(m.at, v.at)))
    }

    /// Whether the place `v` is one that `m` says.
    fn is_in(&self, m: Place, v: Place) -> bool {
        let ((mr, mh), (vr, vh)) = (self.places.path(m), self.places.path(v));
        if mr != vr {
            return false;
        }
        for (i, a) in mh.iter().enumerate() {
            if matches!(a, Hop::Under(_)) {
                return true;
            }
            if matches!(a, Hop::Within(_)) {
                return self.is_said_by(v, i);
            }
            let Some(b) = vh.get(i) else {
                // A sequence, and all of its elements.
                return self.places.memory(v) && matches!(mh[i..], [Hop::Range]);
            };
            if b.is_unknown() && matches!(a, Hop::Range | Hop::Element(Element::Any)) {
                return i + 1 == mh.len() && self.is_one_with(v, i);
            }
            let holds = match a {
                _ if a == b => true,
                Hop::Element(Element::Any) | Hop::Range => {
                    matches!(b, Hop::Element(_) | Hop::Range | Hop::Key(..))
                }
                Hop::AnyField => matches!(b, Hop::Field(_)),
                Hop::AnyPart => matches!(b, Hop::Part(_)),
                _ => false,
            };
            if !holds {
                return false;
            }
        }
        self.is_one_with(v, mh.len())
    }

    /// Whether the steps of `v` past the first `from` go nowhere that ends apart from where they
    /// start: no event tells the two places apart.
    fn is_one_with(&self, v: Place, from: usize) -> bool {
        let (above, hops) = (self.places.above(v), self.places.path(v).1);
        hops.iter().enumerate().skip(from).all(|(i, h)| match h {
            Hop::Under(_) => !self.lets_go(above[i]) || self.places.is_a_class(above[i]),
            // Whoever is told that it is in the object takes it to end with it.
            Hop::Object => true,
            h => !h.is_let_go(),
        })
    }

    /// Whether `v` is in what a clause that names the place `from` steps down says, where its type
    /// is another: the caller takes it as anywhere under there, so what is left to hold it to is
    /// that a clause could not say more, by a path that goes on to a tie.
    fn is_said_by(&self, v: Place, from: usize) -> bool {
        let (above, hops) = (self.places.above(v), self.places.path(v).1);
        hops.iter().enumerate().skip(from).all(|(i, h)| match h {
            Hop::Under(_) => self.is_one_with(above[i + 1], i),
            Hop::Inline | Hop::Key(..) => false,
            Hop::Owned => !self.is_tied_field(above[i]),
            _ => true,
        })
    }

    /// Whether `p` is a field that a tie of its struct starts at.
    pub(super) fn is_tied_field(&self, p: Place) -> bool {
        let Some((up, Hop::Field(name))) = self.places.parent(p) else { return true };
        let Ty::Named { sym, .. } = self.places.ty(up) else { return true };
        let ties = dz_check::ties::tie_decls(self.table(), sym);
        ties.iter().flat_map(|t| &t.paths).any(|t| t.root.name == *name)
    }
}
