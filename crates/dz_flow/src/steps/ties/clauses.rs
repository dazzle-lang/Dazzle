//! A clause's path as places (spec §6.7, "Tie paths"), at the arguments of a call or at a body's
//! own parameters; and what a result, or what is sent, may view ([`Walk::views_from`]).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dz_ast::{TiePath, TieStep};
use dz_check::ties::{self, Root as ClauseRoot, Step as ClauseStep};
use dz_check::{FnSig, ItemSig, StructSig};
use dz_hir::ty::{FnKills, Ty};

use super::callee::{keys_in, Sig};
use super::ends::Kind;
use super::place::{Hop, Place, Root, Site};
use super::slots::Seen;
use super::state::{set, Set, State, View};
use super::Walk;
use crate::steps::Element;

/// The values a signature's names stand for.
#[derive(Clone, Default)]
pub(crate) struct Bind {
    pub this: Option<Place>,
    /// Each parameter's: several of a pack's.
    pub params: Vec<Vec<Place>>,
    /// The function value called, or each capture of the closure whose body it is.
    pub env: Vec<Place>,
}

impl Bind {
    pub fn all(&self) -> impl Iterator<Item = Place> + '_ {
        self.this.iter().copied().chain(self.params.iter().flatten().copied())
    }
}

/// What the end of a path names there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum What {
    /// The value at the place: a parameter, a field.
    Value,
    /// The memory it is, `@items`.
    Memory,
    /// Each element there, `[*]`.
    Elements,
    /// What a pointer to one value points at, `state[*]`.
    Pointee,
    /// What is kept for one type, `@[T]`: the value itself, and all it owns.
    Part,
    /// Anywhere under it, `@*`.
    Anywhere,
    /// Whose home it is in: what is taken out of it, `@home`.
    Home,
}

#[derive(Clone, Debug)]
pub(crate) struct Named {
    pub at: Place,
    pub what: What,
    /// Whether the path ends by naming a field, which may be a view struct's own.
    pub field: bool,
    /// Whether it goes through a field of a view struct.
    pub in_view: bool,
    /// Whether it is what a view field that a tie names is of: a body may give what is anywhere
    /// under it, where no type says that it is the thing itself.
    pub all: bool,
    /// The slots the way there went through.
    pub via: Vec<Place>,
    /// Ended already, or what lent it: said of whatever is got there.
    pub dead: u32,
    pub lent: Vec<View>,
    /// The same path from the parameter's type as it is written.
    pub written: Place,
}

/// Whose clause it is that ends what is under a place, and whether it names a tie's memory.
struct Beneath<'s> {
    sig: &'s Sig,
    memory: bool,
    /// Whether the body that runs may be one the clause was not written for, or C's.
    any_body: bool,
}

/// Where [`Walk::views_from`] has been, and what it found.
#[derive(Default)]
pub(crate) struct Done {
    places: Vec<Place>,
    shared: Option<Shared>,
    /// What ended the views on the way here, or 0: it ended what is found from here too.
    pub dead: u32,
}

/// For searches of one type from many places into one list. A chain's views lead to one another, and
/// with each searched from anew one `for` over a `Filter` in a generic function took forty seconds
/// (T-1630).
#[derive(Default)]
struct Shared {
    /// Each visit, by all that what it finds hangs on, and whether it found any.
    visits: HashMap<(Place, Place, Own, u32), bool>,
    found: HashSet<View>,
}

impl Done {
    pub fn shared() -> Done {
        Done { shared: Some(Shared::default()), ..Done::default() }
    }

    /// `v` into `out`, ended where the way to it is.
    pub fn find(&mut self, v: View, out: &mut Vec<View>) {
        let v = View { dead: v.dead.max(self.dead), ..v };
        if self.shared.as_mut().is_none_or(|s| s.found.insert(v)) {
            out.push(v);
        }
    }

    /// Whether anything was found at `p`, if it was visited before. In searches that share, one
    /// still under way counts as if so, which at most says more than there is.
    fn before(&mut self, p: Place, written: Place, own: Own) -> Option<bool> {
        if let Some(shared) = &mut self.shared {
            let found = shared.visits.get(&(p, written, own, self.dead)).copied();
            if found.is_none() {
                shared.visits.insert((p, written, own, self.dead), true);
            }
            return found;
        }
        if self.places.contains(&p) {
            return Some(false);
        }
        self.places.push(p);
        None
    }

    fn after(&mut self, p: Place, written: Place, own: Own, found: bool) {
        if let Some(shared) = &mut self.shared {
            shared.visits.insert((p, written, own, self.dead), found);
        }
    }
}

/// How much of a place a result may be in.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Own {
    /// None of it: only what the views in it are of.
    No,
    /// None of it: only the own bytes of what the views in it are of, as of one named by itself.
    InViews,
    /// Its own bytes, which whoever is told so takes as anywhere under it where no type says
    /// which.
    Bytes,
    /// Its own bytes, and no more: what a body may give for a clause that says `Bytes`.
    OnlyBytes,
    /// Anywhere under it.
    Any,
    /// Wherever under it its type has one: no clause says of it, and no one has to have read one.
    ByType,
}

/// The view that is looked for.
#[derive(Clone)]
pub(crate) struct Want<'w> {
    pub ty: &'w Ty,
    /// Its type as the signature writes it, where one does.
    pub written: Option<Ty>,
    /// The type parameter that is in a value of, where a body that knows nothing of it makes no
    /// part of one: it hands on one that it was given.
    pub whole: Option<Ty>,
    /// Whether every one of those that the body may have is one it was given.
    pub is_given: bool,
    /// Whether the body may have one that something it was given made (`Walk::has_no_other`).
    pub is_made: bool,
    /// Whether the body is given a function that gives a view of what it is lent (`Walk::is_asked`).
    pub is_asked: bool,
    /// Which one of the instruction this is asked at, where it is somewhere in what is named.
    pub key: (Site, u32),
}

impl<'w> Want<'w> {
    pub fn new(ty: &'w Ty, key: (Site, u32)) -> Self {
        Want {
            ty,
            written: None,
            whole: None,
            is_given: false,
            is_made: false,
            is_asked: false,
            key,
        }
    }
}

impl Walk<'_> {
    /// Where a clause's path goes. A type that owns nothing has no `@home`, which a `T` given for
    /// it is still written with: what is taken out of it is the same.
    pub fn clause(&self, sig: &Sig, path: &TiePath) -> Result<Rc<ties::Tie>, ties::Error> {
        let Some(number) = sig.number_of(path) else {
            return self.resolved(sig, path).map(Rc::new);
        };
        if let Some(known) = sig.clauses.borrow().get(&number) {
            return Ok(known.clone());
        }
        let found = Rc::new(self.resolved(sig, path)?);
        sig.clauses.borrow_mut().insert(number, found.clone());
        Ok(found)
    }

    fn resolved(&self, sig: &Sig, path: &TiePath) -> Result<ties::Tie, ties::Error> {
        let is_home = matches!(path.steps.last(), Some(TieStep::Tie(t)) if t.name == "home");
        if !is_home {
            return ties::resolve(&sig.scope(self), path);
        }
        let mut path = path.clone();
        path.steps.pop();
        let mut tie = ties::resolve(&sig.scope(self), &path)?;
        tie.steps.push(ClauseStep::Home);
        Ok(tie)
    }

    /// What `path` names with the arguments `bind`: what is at its end, a view as what it is of.
    pub fn named(&self, st: &mut State, sig: &Sig, bind: &Bind, path: &TiePath) -> Vec<Named> {
        // A name of a parameter is of what it refers to.
        let mut out = Vec::new();
        for n in self.end_of(st, sig, bind, path) {
            match n.what {
                What::Value | What::Anywhere if !n.field || self.is_ref(n.at) => {
                    out.extend(self.behind(st, n));
                }
                _ => out.push(n),
            }
        }
        out
    }

    /// Where `path` is written to go through: past the one reference at its end, and no view that
    /// is kept there. Each with where it is in the types as the signature writes them.
    pub fn written_at(
        &self,
        st: &mut State,
        sig: &Sig,
        bind: &Bind,
        path: &TiePath,
    ) -> Vec<(Place, Place)> {
        let mut out = Vec::new();
        for n in self.end_of(st, sig, bind, path) {
            match self.is_ref(n.at) {
                true => out.extend(self.through(st, &n)),
                false => out.push(n),
            }
        }
        out.into_iter().map(|n| (n.at, n.written)).collect()
    }

    fn end_of(&self, st: &mut State, sig: &Sig, bind: &Bind, path: &TiePath) -> Vec<Named> {
        let Ok(tie) = self.clause(sig, path) else { return Vec::new() };
        let (start, written): (Vec<Place>, _) = match tie.root {
            ClauseRoot::SelfValue => {
                (bind.this.into_iter().collect(), self.written_self(sig, bind))
            }
            ClauseRoot::Param(i) => {
                (bind.params.get(i).cloned().unwrap_or_default(), sig.written.get(i).cloned())
            }
            ClauseRoot::Static(sym) => (vec![self.static_place(sym)], None),
        };
        let written = written.map(|t| self.places.declared(&t));
        let start = start.into_iter().map(|at| Named {
            in_view: false,
            all: false,
            at,
            what: What::Value,
            field: false,
            via: Vec::new(),
            dead: 0,
            lent: Vec::new(),
            written: written.unwrap_or(at),
        });
        self.steps_from(st, start.collect(), &tie.steps, 0)
    }

    pub fn static_place(&self, sym: dz_resolve::SymbolId) -> Place {
        let ty = match self.table().get(sym) {
            Some(dz_check::ItemSig::Static(ty)) => ty.clone(),
            _ => Ty::Error,
        };
        self.places.root(Root::Static(sym), &ty, false)
    }

    fn is_ref(&self, p: Place) -> bool {
        matches!(self.places.ty(p), Ty::Ref { .. })
    }

    /// `n`, past each reference and pointer it is, to what they refer to.
    fn behind(&self, st: &mut State, n: Named) -> Vec<Named> {
        let mut todo = vec![n];
        let mut out = Vec::new();
        for _ in 0..8 {
            let mut next = Vec::new();
            for n in std::mem::take(&mut todo) {
                let ty = self.places.ty(n.at);
                let goes_on = !self.places.is_outside(n.at)
                    && match ty {
                        Ty::Ref { .. } | Ty::Ptr { .. } | Ty::CStr | Ty::RawCStr => true,
                        Ty::Slice { .. } | Ty::Str | Ty::ConstStr | Ty::ConstSlice(_) => {
                            !self.places.memory(n.at)
                        }
                        _ => false,
                    };
                if goes_on {
                    next.extend(self.through(st, &n));
                } else {
                    out.push(n);
                }
            }
            if next.is_empty() {
                break;
            }
            todo = next;
        }
        out
    }

    /// Each place the view kept at `n` is of.
    fn through(&self, st: &mut State, n: &Named) -> Vec<Named> {
        let here = super::state::set(vec![View::of(n.at)]);
        let found = self.followed(st, &here, &mut Vec::new());
        let mut lent = n.lent.clone();
        lent.extend(found.iter().filter(|v| v.lender));
        let slot = self.places.slot(n.at);
        let written = self.written_through(n.written);
        let places = found.iter().filter(|v| !v.lender);
        places
            .map(|v| {
                let mut via = n.via.clone();
                via.push(slot);
                Named {
                    at: v.at,
                    what: n.what,
                    field: false,
                    in_view: n.in_view,
                    all: false,
                    via,
                    dead: n.dead.max(v.dead),
                    lent: lent.clone(),
                    written,
                }
            })
            .collect()
    }

    /// What a view kept at `p`, a place of a signature's own types, is of.
    pub fn written_through(&self, p: Place) -> Place {
        match self.places.is_outside(p) {
            true => p,
            false => self.caller(self.places.slot(p)),
        }
    }

    /// Where `q`, which is under `p`, is under `written`, which is `p` in a signature's types.
    pub fn written_under(&self, p: Place, written: Place, q: Place) -> Place {
        if self.places.is_outside(written) {
            return written;
        }
        let above = self.places.above(q);
        // An element of a run is one of what the run is of, beside the run.
        let is_under = above.contains(&p);
        let from = self.places.above(p).len() - usize::from(!is_under);
        let hops = self.places.path(q).1.into_iter().skip(from - 1);
        hops.enumerate().fold(written, |w, (i, hop)| {
            // Only where no type says what is there is it what the other is.
            let to = above[from + i];
            let hint = (self.places.ty(to), self.places.memory(to));
            let needs = hop.is_unknown() || matches!(hop, Hop::Key(..));
            self.places.child(w, hop, needs.then_some((&hint.0, hint.1)))
        })
    }

    /// Each argument with the type its parameter is written as, as a place of one; where the
    /// body that runs may be one the signature was not written for, with none.
    pub fn args_written(&self, sig: &Sig, bind: &Bind) -> Vec<(Place, Place)> {
        let to = |p: Place, t: Option<Ty>| match t.filter(|_| !sig.any_body) {
            Some(t) => (p, self.places.declared(&t)),
            None => (p, self.places.lost()),
        };
        let this = bind.this.map(|p| to(p, self.written_self(sig, bind)));
        let params = bind.params.iter().enumerate();
        let params = params.flat_map(|(i, ps)| ps.iter().map(move |p| (*p, i)));
        this.into_iter().chain(params.map(|(p, i)| to(p, sig.written.get(i).cloned()))).collect()
    }

    /// The type of `self` as the signature has it: a reference, where one is given.
    fn written_self(&self, sig: &Sig, bind: &Bind) -> Option<Ty> {
        let this = sig.written_self.clone()?;
        Some(match self.places.ty(bind.this?) {
            Ty::Ref { mutable, .. } if !matches!(this, Ty::Ref { .. }) => {
                Ty::reference(mutable, this)
            }
            _ => this,
        })
    }

    /// Whether `w`, a place of a signature's own types, is in what is written as a type parameter
    /// that no method of its bounds gives a view into: it is handed on as it is.
    pub fn is_closed(&self, w: Place) -> bool {
        let Some(open) = self.open_at(w) else { return false };
        !self.may_call(&open, |m| self.gives_a_view(m))
    }

    /// How many places, from `w` up, are in a value of the type parameter `open`, where no method
    /// makes another of one.
    fn handed_on(&self, open: &Ty, w: Place) -> Option<usize> {
        let above = self.places.above(w);
        let is_open = |a: &Place| super::slots::is_open(&self.places.ty(*a));
        let at = above.iter().position(is_open)?;
        let is_it = self.places.ty(above[at]) == *open && matches!(open, Ty::Param(_));
        (is_it && !self.may_call(open, |m| m.ret.mentions_self())).then_some(above.len() - at)
    }

    fn gives_a_view(&self, m: &FnSig) -> bool {
        m.ret != Ty::SelfTy
            && (super::slots::is_open(&m.ret)
                || !self.types.slots(&m.ret, false).is_empty()
                || !m.sends.is_empty())
    }

    /// Whether it is written as a type parameter whose bounds have no method that takes one to
    /// change, or gives anything of one: a body that knows nothing of it, and only
    /// lends it as a `&`, writes nothing through what it refers to (spec §5.2).
    pub fn is_unwritten(&self, w: Place) -> bool {
        let lends = |t: &Ty| match t {
            Ty::Ref { mutable: false, inner } if matches!(**inner, Ty::SelfTy) => true,
            t => !t.mentions_self(),
        };
        let writes = |m: &FnSig| {
            m.takes_self == Some(true)
                || self.gives_a_view(m)
                || !m.params.iter().all(|p| lends(&p.ty))
        };
        self.open_at(w).is_some_and(|open| !self.may_call(&open, writes))
    }

    /// Whether `w`, a place of a signature's own types, is or keeps values of one type parameter,
    /// and what is wanted is written as another, or a view of it: a body finds no `V` in a `K`.
    fn is_another(&self, w: Place, wanted: &Want<'_>) -> bool {
        let open = |t: &Ty| matches!(t, Ty::Param(_) | Ty::Assoc(_)).then(|| t.clone());
        let Some(want) = &wanted.written else { return false };
        // A key is a type of the caller's, and so is what is kept for it.
        if self.places.path(w).1.iter().any(|h| matches!(h, Hop::Key(..))) {
            return false;
        }
        let want = match want {
            Ty::Ref { inner: t, .. } | Ty::Ptr { inner: t, .. } | Ty::Slice { elem: t, .. } => t,
            t => t,
        };
        let here = self.places.ty(w);
        let here = open(&here).or_else(|| here.element().and_then(open));
        match (here, open(want)) {
            (Some(here), Some(want)) => {
                here != want
                    && matches!((&here, &want), (Ty::Param(_), Ty::Param(_)))
                    && !self.may_call(&here, |m| self.gives_a_view(m))
            }
            _ => false,
        }
    }

    /// Whether `to` and `from` are in one view struct, each under ties of its own. What one tie of it
    /// views is under that tie for as long as no `sends` says otherwise, so a method that moves a view
    /// from one to the other says `sends self@b to self@a`, and a caller of one that says nothing knows
    /// each tie to view what it did (T-1406). One that says `kills self` has said more: the whole value
    /// ends there, and what is given back in its place has any of its views in any of its ties.
    fn are_two_ties(&self, sig: &FnSig, to: Place, from: Place) -> bool {
        if sig.kills_unknown || sig.kills.iter().any(|k| k.steps.is_empty()) {
            return false;
        }
        // As slots, which a body that names two elements has the same as a caller that names none.
        let (to, from) = (self.places.slot(to), self.places.slot(from));
        let ((tr, th), (fr, fh)) = (self.places.path(to), self.places.path(from));
        let same = th.iter().zip(&fh).take_while(|(a, b)| a == b).count();
        if tr != fr || th[..same].iter().any(Hop::is_unknown) {
            return false;
        }
        let (Some(Hop::Field(t)), Some(Hop::Field(f))) = (th.get(same), fh.get(same)) else {
            return false;
        };
        let Ty::Named { sym, .. } = self.places.ty(self.places.above(to)[same]) else {
            return false;
        };
        let decls = match self.table().is_view_struct(sym) {
            true => ties::tie_decls(self.table(), sym),
            false => Vec::new(),
        };
        let under = |field: &str| -> Vec<usize> {
            let is_of = |d: &&dz_check::TieSig| d.paths.iter().any(|p| p.root.name == field);
            decls.iter().enumerate().filter(|(_, d)| is_of(d)).map(|(i, _)| i).collect()
        };
        let (t, f) = (under(t), under(f));
        !t.is_empty() && !f.is_empty() && !t.iter().any(|i| f.contains(i))
    }

    /// Whether no body may move a view it finds at `from` to `to` and say nothing, both places of a
    /// signature's own types: where they are two ties of one struct; and where either is in a value
    /// of a type parameter, only a method of its bounds gets a view out of one, or puts one in it.
    pub fn is_out_of_reach(&self, sig: &FnSig, to: Place, from: Place) -> bool {
        if self.are_two_ties(sig, to, from) {
            return true;
        }
        let (t, f) = (self.open_over(to), self.open_over(from));
        if t == f {
            return false;
        }
        // A trait's own `Item` is that of whoever implements it, and no type that a body could write.
        let of = |(owner, m): Of<'_>, t: &Ty, other: &Option<Ty>, at: Place| match t {
            Ty::Param(p) if m.generics.iter().any(|g| g.param.id == p.id) => true,
            Ty::Param(p) => {
                other.is_some() || !owner.assoc_types.iter().any(|a| *a.name == *p.name)
            }
            Ty::Assoc(_) => other.is_some(),
            Ty::SelfTy => false,
            t => other.is_none() && self.types.may_be(t, &self.places.ty(at)),
        };
        let has = |by: Of<'_>, t: &Ty, other: &Option<Ty>, at: Place| {
            of(by, t, other, at)
                || !super::slots::is_open(t)
                    && self.types.slots(t, false).iter().any(|s| of(by, &s.ty, other, at))
        };
        let takes = |by: Of<'_>| {
            by.1.params.iter().any(|p| matches!(p.ty, Ty::Fn { .. }) || has(by, &p.ty, &f, from))
        };
        let gives = f.as_ref().is_none_or(|p| {
            let calls = |m: &FnSig| m.params.iter().any(|p| matches!(p.ty, Ty::Fn { .. }));
            self.may_call_of(p, |owner, m| {
                !m.sends.is_empty() || calls(m) || has((owner, m), &m.ret, &t, to)
            })
        });
        let kept = t.as_ref().is_none_or(|p| self.may_call_of(p, |owner, m| takes((owner, m))));
        !(gives && kept)
    }

    /// The type parameter that `w` is in a value of, or in what the views in one lead to.
    fn open_over(&self, w: Place) -> Option<Ty> {
        let mut at = w;
        for _ in 0..24 {
            if let Some(open) = self.open_at(at) {
                return Some(open);
            }
            let Root::Caller(up) = self.places.root_of(at) else { return None };
            at = up;
        }
        None
    }

    /// The type parameter that `w` is in a value of.
    pub fn open_at(&self, w: Place) -> Option<Ty> {
        let above = self.places.above(w).into_iter().map(|a| self.places.ty(a));
        above.into_iter().find(|t| super::slots::is_open(t) && *t != Ty::Error)
    }

    /// Whether the bounds of `open` have a method that is `one`, or say nothing.
    fn may_call(&self, open: &Ty, one: impl Fn(&FnSig) -> bool) -> bool {
        self.may_call_of(open, |_, m| one(m))
    }

    /// The same, given the trait as well.
    fn may_call_of(&self, open: &Ty, one: impl Fn(&StructSig, &FnSig) -> bool) -> bool {
        let table = self.table();
        let bounds = match open {
            Ty::Param(p) => table.bounds_of(p).to_vec(),
            Ty::Assoc(p) => table.assoc_bounds(p),
            _ => return true,
        };
        table.trait_closure(&bounds, open).iter().any(|t| match table.get(t.trait_sym) {
            Some(ItemSig::Trait(t)) => t.methods.values().any(|m| one(t, m)),
            _ => true,
        })
    }

    fn is_trait(&self, sym: dz_resolve::SymbolId) -> bool {
        matches!(self.table().get(sym), Some(ItemSig::Trait(_)))
    }

    /// Whether what a body gives of an `is`, which it knows as a `written`, may be the value's own
    /// where the body takes it for a view: it was given a view struct that lends its own by a trait,
    /// or one with a value in it that does (T-1656).
    fn lends_its_own(&self, is: &Ty, written: &Ty) -> bool {
        let Ty::Named { sym, args } = is else { return false };
        let table = self.table();
        let is_object = matches!(written, Ty::Named { sym, .. } if self.is_trait(*sym));
        let is_open = super::slots::is_open(written) || is_object;
        if is_open && self.types.lends_by_a_trait(is) {
            return true;
        }
        let as_written = match written {
            Ty::Named { sym: s, args } if s == sym => Some(args),
            _ if is_open => None,
            _ => return false,
        };
        table.type_params(*sym).iter().zip(args).enumerate().any(|(i, (p, arg))| {
            let param = Ty::Param(p.param.clone());
            let written = as_written.and_then(|a| a.get(i)).unwrap_or(&param);
            p.param.view
                && super::slots::is_open(written)
                && dz_check::ties::holds_param(table, *sym, p.param.id)
                && match arg {
                    Ty::Named { sym, .. } if table.is_view_struct(*sym) => {
                        self.lends_its_own(arg, written)
                    }
                    Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Fn { .. } | Ty::Slice { .. } => false,
                    Ty::Str | Ty::ConstStr | Ty::CStr | Ty::ConstCStr | Ty::ConstSlice(_) => false,
                    // Its body is as a type parameter's.
                    Ty::Param(_) | Ty::Assoc(_) | Ty::SelfTy => false,
                    _ => self.may_call(&param, |m| self.gives_a_view(m)),
                }
        })
    }

    /// One step on from `n`.
    fn down(&self, n: &Named, hop: Hop, hint: Option<(&Ty, bool)>) -> Named {
        let written = self.places.child(n.written, hop.clone(), hint);
        Named { at: self.places.child(n.at, hop, hint), field: false, written, ..n.clone() }
    }

    fn steps_from(
        &self,
        st: &mut State,
        start: Vec<Named>,
        steps: &[ClauseStep],
        depth: usize,
    ) -> Vec<Named> {
        let mut at = start;
        for step in steps {
            let mut next = Vec::new();
            for n in &at {
                next.extend(self.step_from(st, n, step, depth));
            }
            if next.is_empty() {
                // Nothing in the type is what the step names: it is somewhere there.
                next = at
                    .iter()
                    .map(|n| {
                        let any = Some((&Ty::Error, false));
                        Named { field: n.field, ..self.down(n, Hop::Under(0), any) }
                    })
                    .collect();
            }
            at = next;
        }
        at
    }

    fn step_from(&self, st: &mut State, n: &Named, step: &ClauseStep, depth: usize) -> Vec<Named> {
        let table = self.table();
        if self.places.is_outside(n.at) {
            return vec![n.clone()];
        }
        match step {
            ClauseStep::Field(name) => {
                let mut out = Vec::new();
                for b in self.behind(st, n.clone()) {
                    if self.places.is_outside(b.at) {
                        out.push(b);
                        continue;
                    }
                    let Ty::Named { sym, .. } = self.places.ty(b.at) else { continue };
                    let Some(s) = table.struct_sig(sym) else { continue };
                    let Some(f) = s.fields.iter().find(|f| f.name == *name) else { continue };
                    let name = name.as_str().into();
                    let hop = match s.is_union || f.in_union {
                        true => Hop::Overlaid(name),
                        false => Hop::Field(name),
                    };
                    let in_view = b.in_view || table.is_view_struct(sym);
                    let next = self.down(&b, hop, None);
                    out.push(Named { what: What::Value, field: true, in_view, ..next });
                }
                out
            }
            ClauseStep::Elements => self.elements_from(st, n, depth),
            ClauseStep::Tie(name) => {
                let mut out = Vec::new();
                for b in self.behind(st, n.clone()) {
                    out.extend(self.tie_from(st, &b, Some(name), depth));
                }
                out
            }
            ClauseStep::KeyedTie(key) => {
                let mut out = Vec::new();
                for b in self.behind(st, n.clone()) {
                    for key in keys_in(&key.0) {
                        out.extend(self.keyed_from(st, &b, key, depth));
                    }
                }
                out
            }
            ClauseStep::KeyedElements(key) => {
                let mut out = Vec::new();
                for b in self.behind(st, n.clone()) {
                    out.extend(
                        keys_in(&key.0)
                            .iter()
                            .map(|key| Named { what: What::Part, ..self.keyed_element(&b, key) }),
                    );
                }
                out
            }
            // What is taken out of it: the views in it, wherever a parameter's own reference goes.
            ClauseStep::Home => vec![Named { what: What::Home, ..n.clone() }],
            ClauseStep::Anywhere => (self.behind(st, n.clone()).into_iter())
                .map(|b| Named { what: What::Anywhere, ..b })
                .collect(),
        }
    }

    /// The element `p` keeps for the type `key`; any of them, where the key is not one type yet.
    fn keyed_element(&self, n: &Named, key: &Ty) -> Named {
        let is_one = ties::Key(key.clone()).concrete();
        self.down(n, Hop::Key(self.places.type_number(key), is_one), Some((key, false)))
    }

    /// `[*]`: the elements of a sequence, of what a pointer field points at, or what the type's
    /// own `tie [*]` says.
    fn elements_from(&self, st: &mut State, n: &Named, depth: usize) -> Vec<Named> {
        const ANY: Hop = Hop::Element(Element::Any);
        let one = |n: &Named, hint: Option<(&Ty, bool)>| Named {
            what: What::Elements,
            ..self.down(n, ANY, hint)
        };
        match self.places.ty(n.at) {
            t if matches!(t, Ty::OwnPtr { .. }) || self.is_owning_pointer(n.at) => {
                return vec![one(&self.down(n, Hop::Owned, None), None)];
            }
            Ty::Ptr { inner, .. } => {
                // One value, or the first of a run: what it was made of says.
                let of = self.through(st, n);
                let is_run =
                    |p: Place| matches!(self.places.parent(p), Some((_, Hop::Range | Hop::Owned)));
                return (of.iter())
                    .map(|b| match is_run(b.at) {
                        true => one(b, Some((&inner, false))),
                        false => Named { what: What::Pointee, field: false, ..b.clone() },
                    })
                    .collect();
            }
            _ => {}
        }
        let mut out = Vec::new();
        for b in self.behind(st, n.clone()) {
            match self.places.ty(b.at) {
                Ty::Named { .. } => {
                    let found = self.tie_from(st, &b, None, depth);
                    out.extend(found.into_iter().map(|f| Named { what: What::Elements, ..f }));
                }
                // Text has no elements a clause names.
                _ => out.push(one(&b, None)),
            }
        }
        out
    }

    /// What the tie `name` of the type at `n` stands for, `[*]` with no name (spec §6.7,
    /// "Ties").
    fn tie_from(&self, st: &mut State, n: &Named, name: Option<&str>, depth: usize) -> Vec<Named> {
        let (table, res) = (self.table(), self.places.res);
        let Ty::Named { sym, args } = self.places.ty(n.at) else { return Vec::new() };
        if depth > 12 {
            return Vec::new();
        }
        let mut out = Vec::new();
        let prelude = res.symbol(sym).module == res.prelude;
        let keyed = table.struct_sig(sym).filter(|_| prelude).and_then(|s| s.keyed_tie.as_ref());
        let of = self.places.known_ty(n.at);
        for (i, tie) in ties::tie_decls(table, sym).iter().enumerate() {
            if tie.name.as_deref() != name || tie.key.is_some() {
                continue;
            }
            for (j, path) in tie.paths.iter().enumerate() {
                // One of `std`'s keeps a value for each type, and this names them all.
                let one = keyed.filter(|k| k.paths.iter().any(|k| is_every_key(k, path)));
                if let Some(key) = one.and_then(|k| k.key.clone()) {
                    let every = Hop::Key(self.places.type_number(&Ty::Error), false);
                    let at = self.down(n, every, Some((&Ty::Param(key), false)));
                    out.push(Named { what: What::Part, ..at });
                    continue;
                }
                let known = of.tied.borrow().get(&(i, j)).cloned();
                let steps = known.unwrap_or_else(|| {
                    let steps = ties::export_path(table, res, sym, &args, path).ok();
                    let steps = steps.map(|(steps, ..)| steps.into());
                    of.tied.borrow_mut().insert((i, j), steps.clone());
                    steps
                });
                let Some(steps) = steps else { continue };
                let found = self.steps_from(st, vec![n.clone()], &steps, depth + 1);
                for f in found {
                    out.extend(self.tied(st, f));
                }
            }
        }
        out
    }

    /// The memory that the ties of the iterator `at` refers to name, and those of an iterator in it.
    pub fn walked_by_ties(&self, st: &mut State, at: Place) -> Set {
        let start = Named {
            in_view: false,
            all: false,
            at,
            what: What::Value,
            field: false,
            via: Vec::new(),
            dead: 0,
            lent: Vec::new(),
            written: at,
        };
        let mut todo = self.behind(st, start);
        let mut out = Vec::new();
        while let Some(n) = todo.pop() {
            let Ty::Named { sym, .. } = self.places.ty(n.at) else { continue };
            if !self.table().is_view_struct(sym) || out.len() + todo.len() > 32 {
                continue;
            }
            let ties = ties::tie_decls(self.table(), sym);
            for tie in ties.iter().filter(|t| t.key.is_none()) {
                if tie.paths.iter().all(|p| p.steps.is_empty()) {
                    continue;
                }
                let found = self.tie_from(st, &n, tie.name.as_deref(), 0);
                out.extend(found.iter().map(|f| View { dead: f.dead, ..View::of(f.at) }));
            }
            let Some(s) = self.table().struct_sig(sym) else { continue };
            for f in s.fields.iter().filter(|f| !f.in_union) {
                todo.push(self.down(&n, Hop::Field(f.name.as_str().into()), None));
            }
        }
        set(out)
    }

    fn keyed_from(&self, st: &mut State, n: &Named, key: &Ty, depth: usize) -> Vec<Named> {
        let (table, res) = (self.table(), self.places.res);
        let Ty::Named { sym, args } = self.places.ty(n.at) else { return Vec::new() };
        let prelude = res.symbol(sym).module == res.prelude;
        let mut owners = table.with_bases(sym).into_iter();
        let keyed = owners.find_map(|b| table.struct_sig(b)?.keyed_tie.as_ref());
        let Some(tie) = keyed.filter(|_| !prelude && depth <= 12) else {
            return vec![Named { what: What::Part, ..self.keyed_element(n, key) }];
        };
        let mut out = Vec::new();
        for path in &tie.paths {
            let Ok((steps, ..)) = ties::export_keyed_path(table, res, sym, &args, tie, path, key)
            else {
                continue;
            };
            for f in self.steps_from(st, vec![n.clone()], &steps, depth + 1) {
                out.extend(self.tied(st, f));
            }
        }
        out
    }

    /// What a tie whose path ends at `n` stands for: the memory a pointer field owns, what a view
    /// field views, the bytes of plain data, and everything there of anything else.
    fn tied(&self, st: &mut State, n: Named) -> Vec<Named> {
        if n.what != What::Value {
            return vec![n];
        }
        if matches!(self.places.parent(n.at), Some((_, Hop::Inline))) {
            return vec![Named { what: What::Memory, field: false, ..n }];
        }
        match self.places.ty(n.at) {
            t if matches!(t, Ty::OwnPtr { .. }) || self.is_owning_pointer(n.at) => {
                vec![Named { what: What::Memory, ..self.down(&n, Hop::Owned, None) }]
            }
            Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr
                if !self.places.memory(n.at) =>
            {
                let of = self.through(st, &n).into_iter();
                of.map(|f| Named { what: What::Memory, ..f }).collect()
            }
            // All there is where that refers to, as a caller takes it.
            Ty::Ref { .. } | Ty::Ptr { .. } | Ty::CStr => {
                let of = self.behind(st, n).into_iter();
                of.map(|f| Named { all: true, ..f }).collect()
            }
            Ty::Named { sym, .. } if self.table().is_view_struct(sym) => {
                // What it views, whichever of its ties say it.
                vec![Named { field: false, ..n }]
            }
            _ => vec![n],
        }
    }

    /// The other places of each tie that stands for the memory at `q` among several: they live
    /// and die together (T-0207).
    pub fn beside(&self, q: Place) -> Vec<Place> {
        let mut out = Vec::new();
        for up in self.places.above(q) {
            let Ty::Named { sym, .. } = self.places.ty(up) else { continue };
            if self.places.memory(up) || up == q {
                continue;
            }
            for tie in ties::tie_decls(self.table(), sym) {
                let Some(name) = tie.name.as_deref().filter(|_| tie.paths.len() > 1) else {
                    continue;
                };
                let n = Named {
                    in_view: false,
                    all: false,
                    at: up,
                    what: What::Value,
                    field: false,
                    via: Vec::new(),
                    dead: 0,
                    lent: Vec::new(),
                    written: up,
                };
                // What it goes through no reference to is all that is asked, so no state is.
                let named = self.tie_from(&mut State::default(), &n, Some(name), 0);
                let mut at: Vec<Place> = named.into_iter().map(|n| n.at).collect();
                at.retain(|p| self.places.root_of(*p) == self.places.root_of(q));
                if at.contains(&q) {
                    out.extend(at.into_iter().filter(|p| *p != q));
                }
            }
        }
        out
    }

    // --- what a clause ends ------------------------------------------------------------

    /// The events that a `kills` path is, and the slots each was reached through.
    pub fn kills_of(
        &self,
        st: &mut State,
        sig: &Sig,
        named: &Named,
    ) -> Vec<(Kind, Place, Vec<Place>)> {
        let mut out = Vec::new();
        let kind = match named.what {
            What::Memory => Kind::Memory,
            What::Pointee | What::Part => Kind::Gone,
            What::Value | What::Elements | What::Anywhere | What::Home => Kind::Written,
        };
        // A slice owns nothing: `kills xs` of one names no memory.
        let owns_nothing = named.what == What::Value && self.places.memory(named.at);
        if !owns_nothing {
            out.push((kind, named.at, named.via.clone()));
        }
        // One that stops at a view struct says that it may be written over, which ends nothing its
        // fields refer to: but where the callee has it as something else, a trait's, and calls
        // what it does not see.
        let sym = |p: Place| match self.places.ty(p) {
            Ty::Named { sym, .. } => Some(sym),
            _ => None,
        };
        let ends_there = sym(named.at).filter(|s| self.table().is_view_struct(*s));
        let stops = matches!(named.what, What::Value | What::Elements | What::Pointee)
            && ends_there.is_some()
            && ends_there == sym(named.written)
            && !named.field;
        // Past a field of a view struct, what its elements refer to has a path of its own,
        // `w.all[*]@items`, and `w.all@items` is the memory of that list (T-1308).
        let is_that_alone = named.what == What::Memory && named.in_view;
        if !(stops || is_that_alone) || sig.any_body {
            let on = Beneath { sig, memory: named.what == What::Memory, any_body: sig.any_body };
            self.beneath(st, (named.at, named.written), &named.via, &on, &mut out);
        }
        out
    }

    /// What code that says nothing may end: all that `p` leads to and lets be changed.
    pub fn all_beneath(
        &self,
        st: &mut State,
        sig: &Sig,
        p: Place,
        written: Place,
    ) -> Vec<(Kind, Place, Vec<Place>)> {
        let mut out = Vec::new();
        let on = Beneath { sig, memory: false, any_body: true };
        self.beneath(st, (p, written), &[], &on, &mut out);
        out
    }

    /// What may be changed through the views under `p`: each `&mut` and slice, and through those
    /// too. The second of the two is that place in the types as the signature writes them.
    fn beneath(
        &self,
        st: &mut State,
        (p, written): (Place, Place),
        via: &[Place],
        on: &Beneath<'_>,
        out: &mut Vec<(Kind, Place, Vec<Place>)>,
    ) {
        if self.places.is_outside(p) || via.len() > 12 {
            return;
        }
        for (slot, s) in self.slots_at(p) {
            if !changes(&s.ty) {
                continue;
            }
            let w = self.written_under(p, written, slot);
            // A `^mut T` given for a `^T` lets nothing be changed.
            let as_written = self.places.ty(w);
            let is_read = matches!(as_written, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. });
            if is_read && !changes(&as_written) || self.is_unseen(on, w) {
                continue;
            }
            let mut via = via.to_vec();
            via.push(self.places.slot(slot));
            let held = self.load(st, slot);
            for v in held.iter().filter(|v| !v.lender && !self.places.is_outside(v.at)) {
                let mut to = (v.at, self.written_through(w));
                if self.places.memory(v.at) {
                    let any = || Hop::Element(Element::Any);
                    to = (
                        self.places.child(to.0, any(), None),
                        self.places.child(to.1, any(), None),
                    );
                }
                let by_c = on.sig.sig.kills_unknown;
                let kind = if by_c { Kind::Changed } else { Kind::Written };
                if out.iter().any(|(k, q, _)| *k == kind && *q == to.0) {
                    continue;
                }
                // C writes what it declares, and the `unsafe` that gave it another type's says that it
                // is one: writing a value that owns nothing ends nothing.
                if !(by_c
                    && self.owns_nothing(&self.places.ty(to.1))
                    && !self.places.is_a_class(to.0))
                {
                    out.push((kind, to.0, via.clone()));
                }
                self.beneath(st, to, &via, on, out);
            }
        }
    }

    /// Whether a `t` that C writes over is known to let nothing go: bytes and `void` are anything.
    fn owns_nothing(&self, t: &Ty) -> bool {
        !matches!(t, Ty::Void) && !super::place::plain_bytes(t) && !self.types.lets_go(t)
    }

    /// Whether `w` is in what the signature writes as a type parameter, and its body can end
    /// nothing that one refers to: only a method of its bounds that says so could, or a function
    /// the body is given. A clause of a tie's memory says none of that: the method called there
    /// ends what the elements are, which `[*]` says.
    fn is_unseen(&self, on: &Beneath<'_>, w: Place) -> bool {
        let Some(open) = self.open_at(w).filter(|_| !on.any_body) else { return false };
        let ends_some = |m: &FnSig| m.kills_unknown || !m.kills.is_empty();
        on.memory || !self.may_call(&open, ends_some) && !self.is_given_one(on.sig)
    }

    /// Whether a function that ends something may be among what the signature's body is given.
    fn is_given_one(&self, sig: &Sig) -> bool {
        let mut first = State::default();
        sig.written.iter().chain(&sig.written_self).any(|t| {
            self.reached(&mut first, self.places.declared(t)).iter().any(|(slot, _)| {
                matches!(self.places.ty(*slot), Ty::Fn { kills, .. } if kills != FnKills::none())
            })
        })
    }

    // --- what a result may view --------------------------------------------------------

    /// What a view of type `want` may be of, got from what `named` names. `key` names
    /// the place where it is somewhere in it.
    pub fn views_of(
        &self,
        st: &mut State,
        named: &Named,
        wanted: &Want<'_>,
        sig: &Sig,
        bind: &Bind,
    ) -> (Vec<View>, bool) {
        let (want, key) = (wanted.ty, wanted.key);
        let held = sig.held;
        let ty = self.places.ty(named.at);
        let seen = self.types.seen(want);
        // A view struct stands for what it views, but where a field of it is named, or where the
        // result may refer to a view, which is then the struct's (T-1140). A value of a `view` parameter is
        // as one, and what it gives of a type of its own, `T::Item`, is a view as such a field is;
        // where what it was given for owns that, it ends with the value (`Walk::lenders`).
        let is_view_struct = match &ty {
            Ty::Named { sym, .. } => self.table().is_view_struct(*sym),
            Ty::Param(_) | Ty::Assoc(_) | Ty::SelfTy => self.types.may_be_guard(&ty),
            _ => false,
        };
        let of_a_view = !super::slots::is_open(want)
            && (super::slots::is_open(&seen.0) || !self.types.slots(&seen.0, seen.1).is_empty());
        // A trait's own body knows no more of the type than the trait says.
        let by_trait = sig.owner.is_some_and(|o| self.is_trait(o));
        let written = if by_trait { Ty::SelfTy } else { self.places.ty(named.written) };
        let lends_its_own = self.lends_its_own(&ty, &written);
        let stands = is_view_struct && !named.field && !of_a_view && !lends_its_own;
        // The callee's own copy of what it was given by value is gone when it returns.
        let is_copy =
            named.via.is_empty() && matches!(self.places.root_of(named.at), Root::Name(_));
        let by_c = sig.sig.kills_unknown
            || sig.owner.is_some_and(|o| self.program.res.cpp_path(o).is_some());
        let own = match named.what {
            What::Home => Own::No,
            // An optional or a tuple of references is named for what each refers to.
            What::Value
                if is_copy && matches!(ty, Ty::Optional(_) | Ty::Tuple(_) | Ty::Array { .. }) =>
            {
                Own::InViews
            }
            _ if is_copy => Own::No,
            _ if stands => Own::No,
            What::Anywhere => Own::Any,
            // A header says nothing of where in the object it is: one that the object owns too.
            What::Value if by_c => Own::Any,
            // A slice has no bytes of its own beside what it is of: `in xs` is wherever under it,
            // as its caller takes it.
            What::Value if held && matches!(ty, Ty::Slice { .. } | Ty::ConstSlice(_)) => Own::Any,
            What::Value | What::Memory | What::Elements | What::Part | What::Pointee => Own::Bytes,
        };
        let mut out = Vec::new();
        let mut done = Done::default();
        // `in p` of a `p: &&str` names the text, and the `&str` that a `&&str` it gives is of.
        if named.what == What::Value && super::state::is_kept_view(&seen) {
            let on_the_way = named.via.iter().skip(1).filter(|p| {
                !self.places.memory(**p) && self.types.alike(&self.places.ty(**p), &seen.0)
            });
            out.extend(on_the_way.map(|p| View::of(*p)));
        }
        let of_its_own = !matches!(own, Own::No | Own::InViews);
        if held && of_its_own && !self.is_beside(named.written, wanted) {
            // The body may give no more than the clause says.
            let here = (ty.clone(), self.places.memory(named.at));
            let all = named.all && self.exactly(named.at, &here, &seen).is_none();
            let much = if all { Own::Any } else { own };
            out.extend(self.in_place(named.at, much, &seen, key).map(View::of));
        }
        let is_given_whole = |(i, open): (usize, &bool)| {
            *open && bind.params.get(i).is_some_and(|p| p.contains(&named.at))
        };
        // What the body hands on whole is not of the value itself, but a `T::Item` is what a method of
        // the value's gave.
        let may_be_its_own = match &wanted.whole {
            None => true,
            Some(Ty::Assoc(a)) => self.may_call(&a.on, |m| self.gives_a_view(m)),
            Some(_) => false,
        };
        if is_copy
            && !stands
            && may_be_its_own
            && (lends_its_own || sig.open.iter().enumerate().any(is_given_whole))
        {
            // The body takes what it was given for a view, and this one owns what it gives views
            // of, which went with it.
            if let Some(at) = self.anywhere_in(named.at, Own::Any, &seen, key) {
                out.push(View {
                    dead: self.reason(key.0, "it was given to a call by value"),
                    ..View::of(at)
                });
            }
        }
        let of_it = match own {
            Own::InViews if held => own,
            _ if held => Own::No,
            Own::InViews => Own::No,
            _ => own,
        };
        let at = (named.at, if sig.any_body { self.places.lost() } else { named.written });
        self.views_from(st, at, of_it, wanted, &mut done, &mut out);
        for v in &mut out {
            v.dead = v.dead.max(named.dead);
        }
        if !out.is_empty() {
            out.extend(named.lent.iter().copied());
            out.extend(self.lenders(named.at));
        }
        // Where no type says that there is one there, a caller takes it as anywhere under it, and
        // so may the body, where that is in the thing's own bytes.
        let here = (ty, self.places.memory(named.at));
        let anywhere = own == Own::Any
            // `^void` says nothing of what it is of.
            || seen.0 == Ty::Void
            || !matches!(seen.0, Ty::Fn { .. })
                && !self.types.lets_go_at(here.clone())
                && !self.types.holds(&here, &seen);
        (out, of_its_own && (!held || anywhere))
    }

    /// Somewhere under what `named` names: no type says how, and the clause says that it is.
    pub fn under_all(&self, named: &[Named], want: &Want<'_>) -> Vec<View> {
        let (seen, (site, part)) = (self.types.seen(want.ty), want.key);
        let mut out = Vec::new();
        for n in named {
            let within = !self.lets_go(n.at);
            let at = self.places.somewhere(n.at, site, part, within, &seen.0, seen.1);
            out.push(View { dead: n.dead, ..View::of(at) });
            out.extend(n.lent.iter().copied());
            out.extend(self.lenders(n.at));
        }
        out
    }

    /// Each view of type `want` that is to somewhere at `p`, as much of it as `own` says, or to
    /// what the views in it are of. The second place is that one in the types as the signature
    /// writes them, or none ([`Walk::args_written`]). Whether there was any.
    #[allow(clippy::too_many_arguments)]
    pub fn views_from(
        &self,
        st: &mut State,
        (p, written): (Place, Place),
        own: Own,
        wanted: &Want<'_>,
        done: &mut Done,
        out: &mut Vec<View>,
    ) -> bool {
        if self.places.is_outside(p) {
            done.find(View::of(p), out);
            return true;
        }
        if self.is_const(p) {
            done.find(View::of(self.places.forever()), out);
            return true;
        }
        if self.is_another(written, wanted) {
            return false;
        }
        if let Some(found) = done.before(p, written, own) {
            return found;
        }
        let path_dead = done.dead;
        let mut is_found = false;
        let (want, key) = (wanted.ty, wanted.key);
        let seen = self.types.seen(want);
        // What implements a trait, or derives from a base, may keep a view of any type.
        let holds_any = match want {
            Ty::Error => true,
            Ty::Named { sym, .. } => matches!(self.table().get(*sym), Some(ItemSig::Trait(_))),
            _ => false,
        };
        // A `T` got from what has a `T`, and nothing that makes one of something else, is that one, or what
        // a method gave for it, whose views are of what that one's are: `in self` of a view struct is what it views.
        let slots = self.types.slots(&self.places.ty(p), self.places.memory(p));
        let is_got = slots.iter().any(|s| match super::slots::is_open(want) {
            true => s.ty == *want && !wanted.is_made,
            // A `&` of a place that keeps a view is the view.
            false => s.hops.is_empty() && self.types.alike(&s.ty, want),
        });
        // A closure that captured anything dies with the function that made it (§7.8), so one that a
        // function gives is one it was given, and captured nothing of what is here.
        let is_fn = matches!(want, Ty::Fn { view: true, .. });
        let is_given = is_fn && self.shows_its_closures(p, want);
        if !matches!(own, Own::No | Own::InViews)
            && !is_got
            && !is_given
            && !self.is_beside(written, wanted)
        {
            let exact = self.is_itself(written, wanted).then(|| {
                let here = (self.places.ty(p), self.places.memory(p));
                self.exactly(p, &here, &seen)
            });
            let at = exact.flatten().or_else(|| match own {
                Own::OnlyBytes => self.in_place(p, Own::Bytes, &seen, key),
                _ => self.anywhere_in(p, own, &seen, key),
            });
            if let Some(at) = at {
                done.find(View::of(at), out);
                is_found = true;
            }
        }
        for (slot, s) in self.slots_at(p) {
            if !self.leads(&s.ty, want, &mut Vec::new()) {
                continue;
            }
            let held = self.load(st, slot);
            let mut lent = self.lenders(slot);
            let written = self.written_under(p, written, slot);
            let is_beside = self.is_beside(written, wanted);
            // A `T` that a body knows nothing of, and gives, is the one it was in, which moved with
            // what it had: it is not left behind to end.
            if let Some(depth) = wanted.whole.as_ref().and_then(|t| self.handed_on(t, written)) {
                let above = self.places.above(slot);
                let from = above.len().saturating_sub(depth);
                lent.retain(|v| !above[from..].contains(&v.at));
            }
            let is_closed = !wanted.is_asked && self.is_closed(written);
            for v in held.iter() {
                if v.lender {
                    done.find(*v, out);
                    is_found = true;
                    continue;
                }
                let mut is_there = false;
                // The view itself is what it was, where it is of the type; and what is under it
                // may be too.
                let is_one = self.types.alike(&s.ty, want);
                let is_that = is_one
                    && (is_closed || is_fn || !self.types.nests(&seen))
                    && !self.places.is_a_class(v.at);
                // One in a value of a type parameter's captured what that value has views of.
                let is_in_it = is_fn && matches!(s.ty, Ty::Param(_) | Ty::Assoc(_));
                if (holds_any || is_that || is_in_it) && !is_beside {
                    done.find(*v, out);
                    is_there = true;
                }
                // It is not in what the body has as a type parameter's, and knows nothing of.
                if !is_closed && (holds_any || !is_that) {
                    let to = (v.at, self.written_through(written));
                    let under = if own == Own::InViews { Own::OnlyBytes } else { Own::ByType };
                    done.dead = path_dead.max(v.dead);
                    is_there |= self.views_from(st, to, under, wanted, done, out);
                    done.dead = path_dead;
                }
                if is_there {
                    is_found = true;
                    lent.iter().for_each(|v| done.find(*v, out));
                }
            }
        }
        done.after(p, written, own, is_found);
        is_found
    }

    /// Whether every function value that is at `p` is in a slot of it: it has none, or it is a view
    /// struct whose fields are all known, or of a type parameter, and no base that something derives
    /// from.
    fn shows_its_closures(&self, p: Place, want: &Ty) -> bool {
        let (t, memory) = (self.places.ty(p), self.places.memory(p));
        if !self.types.holds(&(t.clone(), memory), &(want.clone(), false)) {
            return true;
        }
        let Ty::Named { sym, .. } = t else { return false };
        let table = self.table();
        table.is_view_struct(sym)
            && table.struct_sig(sym).is_some_and(|s| !s.polymorphic)
            && (self.types.slots(&t, memory).iter())
                .all(|s| !s.rest && !matches!(s.ty, Ty::Error | Ty::SelfTy | Ty::Each(_)))
    }

    /// Whether what is at `written` is in no `V` that the body was given, where a view in one is wanted:
    /// a body that has a `V` only where it was given one gives that one back, with the views it came in
    /// with, and none of them is of memory that its container has. What is kept by a key is of a type
    /// that the caller names.
    fn is_beside(&self, written: Place, wanted: &Want<'_>) -> bool {
        wanted.is_given
            && !self.places.is_outside(written)
            && !self.places.path(written).1.iter().any(|h| matches!(h, Hop::Key(..)))
            && self.open_at(written) != wanted.whole
    }

    /// Whether what is wanted is a view of a type parameter's value and the place is one, or keeps
    /// some, as the signature writes both. A body that knows nothing of a `T` finds none in
    /// another, so the one it gives is one of those.
    fn is_itself(&self, written: Place, wanted: &Want<'_>) -> bool {
        let Some(want) = &wanted.written else { return false };
        let of = match want {
            Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::Slice { elem: inner, .. } => inner,
            _ => return false,
        };
        let here = self.places.ty(written);
        matches!(**of, Ty::Param(_) | Ty::Assoc(_) | Ty::SelfTy)
            && (here == **of || here.element().is_some_and(|e| *e == **of))
    }

    /// Whether a view of type `from` may lead to one of type `to`: it may be one, or be of what
    /// one may be of, or of what holds such a view.
    fn leads(&self, from: &Ty, to: &Ty, inside: &mut Vec<Ty>) -> bool {
        if self.types.may_be(from, to) {
            return true;
        }
        if inside.contains(from) || inside.len() > 8 {
            return inside.len() > 8;
        }
        inside.push(from.clone());
        let (from, to_seen) = (self.types.seen(from), self.types.seen(to));
        self.types.holds(&from, &to_seen)
            || self.types.slots(&from.0, from.1).iter().any(|s| self.leads(&s.ty, to, inside))
    }

    /// Where in `p` a `seen` is, as whoever is told that it is in `p` takes it: exactly there where
    /// `own` is the place's own bytes and they are one, and otherwise anywhere under it, what it
    /// owns included. A type kept in raw memory, or behind a type parameter, is not told by `p`'s.
    fn anywhere_in(&self, p: Place, own: Own, seen: &Seen, key: (Site, u32)) -> Option<Place> {
        // An object of C++'s owns what no header shows, so what a method of one gives is anywhere in it,
        // and so is what a function gives that calls one.
        if self.places.is_a_class(p) {
            return Some(self.places.somewhere(p, key.0, key.1, false, &seen.0, seen.1));
        }
        let here: Seen = (self.places.ty(p), self.places.memory(p));
        // What lets nothing go has nothing under it but its own bytes.
        let is_all = own == Own::Any && !self.lets_go(p);
        if own == Own::Bytes || is_all {
            if let Some(exact) = self.exactly(p, &here, seen) {
                return Some(exact);
            }
        }
        if own == Own::ByType && !self.types.nests(seen) {
            if let Some(exact) = self.exactly(p, &here, seen) {
                return Some(exact);
            }
        }
        let is_there = self.types.holds(&here, seen);
        if own == Own::ByType {
            let hint = Some((&seen.0, seen.1));
            return is_there.then(|| self.places.child(p, Hop::Under(0), hint));
        }
        is_there.then(|| self.places.somewhere(p, key.0, key.1, is_all, &seen.0, seen.1))
    }

    /// The place at `p` that a `seen` named there is: `p`, one of the elements it is the memory
    /// of, or a run of them.
    fn exactly(&self, p: Place, here: &Seen, seen: &Seen) -> Option<Place> {
        const ANY: Hop = Hop::Element(Element::Any);
        let types = &self.types;
        if seen.0 == Ty::Error {
            return None;
        }
        let elem = here.0.element().filter(|_| here.1 || matches!(here.0, Ty::Array { .. }));
        let is = |t: &Ty| types.alike(t, &seen.0) || *t == seen.0;
        if !seen.1 && !here.1 && is(&here.0) {
            return Some(p);
        }
        if !seen.1 && elem.is_some_and(is) {
            return Some(self.places.child(p, ANY, None));
        }
        if seen.1 && here.1 && matches!((&seen.0, &here.0), (Ty::Str, Ty::Str | Ty::ConstStr)) {
            return Some(p);
        }
        if seen.1 && here.1 && is(&here.0) {
            return Some(self.places.child(p, Hop::Range, None));
        }
        if matches!(seen.0, Ty::Str) {
            // The bytes of a text, whatever they are kept as.
            if matches!(self.places.parent(p), Some((_, Hop::Inline))) {
                return Some(p);
            }
            if here.1 && elem.is_some_and(super::place::plain_bytes) {
                return Some(self.places.child(p, Hop::Range, None));
            }
        }
        let wanted = seen.0.element().filter(|_| seen.1);
        if here.1 && matches!(here.0, Ty::Str) && wanted.is_some_and(super::place::plain_bytes) {
            return Some(p);
        }
        if let (Some(e), Some(w)) = (elem, wanted) {
            return types.alike(e, w).then(|| self.places.child(p, Hop::Range, None));
        }
        None
    }

    /// Where in `p` a body may give a `seen` from, where its `in` names `p`: the place itself, or
    /// in its own bytes, past nothing that is let go apart from it.
    fn in_place(&self, p: Place, own: Own, seen: &Seen, key: (Site, u32)) -> Option<Place> {
        let here: Seen = (self.places.ty(p), self.places.memory(p));
        if !self.types.holds(&here, seen) {
            return None;
        }
        let within = own == Own::Bytes;
        let exact = within.then(|| self.exactly(p, &here, seen)).flatten();
        let some = || self.places.somewhere(p, key.0, key.1, within, &seen.0, seen.1);
        Some(exact.unwrap_or_else(some))
    }
}

/// A method, and the trait it is one of.
type Of<'t> = (&'t StructSig, &'t FnSig);

/// Whether `all` is the path of the keyed tie `one` with any type for its key: `m_entries[*]@value`
/// of `m_entries[T]@value`.
fn is_every_key(one: &TiePath, all: &TiePath) -> bool {
    one.root.name == all.root.name
        && one.steps.len() == all.steps.len()
        && one.steps.iter().zip(&all.steps).all(|(a, b)| match (a, b) {
            (TieStep::Field(a), TieStep::Field(b)) | (TieStep::Tie(a), TieStep::Tie(b)) => {
                a.name == b.name
            }
            (TieStep::Keyed(..) | TieStep::Elements(_), TieStep::Elements(_)) => true,
            _ => false,
        })
}

/// Whether a view of this type may let what it is of be written, or may be one that does.
pub fn changes(view: &Ty) -> bool {
    matches!(
        view,
        Ty::Ref { mutable: true, .. }
            | Ty::Ptr { mutable: true, .. }
            | Ty::Slice { mutable: true, .. }
            | Ty::Error
            | Ty::Param(_)
            | Ty::Assoc(_)
            | Ty::SelfTy
            | Ty::Fn { .. }
    )
}
