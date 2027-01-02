//! Whether a body can have a `T`, a type parameter it knows nothing of, that it was not given
//! (spec §8.4): `HashMap::remove` gives back a `V` that came in as one, and a function value or a
//! bound such as `As<T>` makes one of anything.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dz_check::{FnSig, ItemSig, StructSig};
use dz_hir::ty::{self, TraitRef, Ty};

use super::callee::Sig;
use super::Walk;

/// What was met in the types of what a body is given.
struct Met<'t> {
    /// The type parameter, or what one says its type has, `I::Item`.
    open: &'t Ty,
    /// The types looked at, so that a node of a list is looked at once.
    done: Vec<Ty>,
    /// Whether one of them has a `T` in it.
    is_there: bool,
    /// Whether something in them may make a `T`, or keep one where no type says.
    is_made: bool,
}

impl Walk<'_> {
    /// Whether every `open` that the body `sig` is of may have is one it was given: something it is
    /// given has one, and nothing it is given makes one. Asked of the types as the signature writes them.
    ///
    /// Never of an `I::Item`, which a method of `I` makes ([`Walk::spelled_out`]).
    pub(super) fn is_only_given(&self, sig: &Sig, open: &Ty) -> bool {
        matches!(open, Ty::Param(_)) && self.has_no_other(sig, open)
    }

    /// Whether the body has no `open` but what it is given, or what the `I` of an `I::Item` makes.
    pub(super) fn has_no_other(&self, sig: &Sig, open: &Ty) -> bool {
        if sig.any_body
            || !matches!(open, Ty::Param(_) | Ty::Assoc(_))
            || sig.sig.kills_unknown
            || sig.sig.text_unsafe.is_some()
        {
            return false;
        }
        if let Some((_, known)) = sig.only_given.borrow().iter().find(|(t, _)| t == open) {
            return *known;
        }
        let mut met = Met { open, done: Vec::new(), is_there: false, is_made: false };
        self.meet(open, &mut met);
        // A bound's function runs with nothing of the type given, `S::make(…)`: the function's own type
        // parameters and its type's.
        for p in &sig.sig.generics {
            self.meet(&Ty::Param(p.param.clone()), &mut met);
        }
        if let Some(Ty::Named { args, .. }) = &sig.written_self {
            args.iter().for_each(|t| self.meet(t, &mut met));
        }
        met.is_there = false;
        met.done.clear();
        for t in sig.written.iter().chain(&sig.written_self) {
            self.meet(t, &mut met);
        }
        let is_only = met.is_there && !met.is_made;
        sig.only_given.borrow_mut().push((open.clone(), is_only));
        is_only
    }

    /// `sig` with the types it is called with written for its type parameters, as those types are declared:
    /// `Indexed<I>` of a map's keys is an `Indexed<HashMapKeys<K, V>>`, and its `I::Item` is a `&K`. A body
    /// has an `I::Item` from the methods of its `I` alone, which are written for any `K`; none where it
    /// may have one from elsewhere.
    pub(super) fn spelled_out(&self, sig: &Sig) -> Option<Rc<Sig>> {
        let find = || {
            let mut of = Vec::new();
            projections(&sig.written_ret, &mut of);
            if of.is_empty() || !of.iter().all(|t| self.has_no_other(sig, t)) {
                return None;
            }
            let mut map = HashMap::new();
            let params = sig.sig.params.iter().map(|p| &p.ty).zip(&sig.written);
            let this = sig.self_ty.iter().zip(&sig.written_self);
            this.chain(params).for_each(|(t, written)| given_for(written, t, &mut map));
            map.values_mut().for_each(|t| *t = self.as_declared(t));
            let to = |t: &Ty| self.table().subst(t, &map);
            Some(Rc::new(Sig {
                written: sig.written.iter().map(to).collect(),
                written_self: sig.written_self.as_ref().map(to),
                written_ret: to(&sig.written_ret),
                sig: sig.sig.clone(),
                module: sig.module,
                name: sig.name.clone(),
                self_ty: sig.self_ty.clone(),
                owner: sig.owner,
                makes: sig.makes.clone(),
                any_body: sig.any_body,
                through_value: sig.through_value,
                held: sig.held,
                open: sig.open.clone(),
                clauses: RefCell::default(),
                only_given: RefCell::default(),
                spelled_out: OnceCell::new(),
                asked: OnceCell::new(),
                runs: sig.runs.clone(),
            }))
        };
        sig.spelled_out.get_or_init(find).clone()
    }

    /// Whether the body is given a function of a type parameter's value that gives a view: what it has
    /// of one is then more than the methods of its bounds give, `fn(t: &T) -> &i32 in t@*` (T-1660).
    pub(super) fn is_asked(&self, sig: &Sig) -> bool {
        let find = || {
            let given = sig.written.iter().chain(&sig.written_self);
            !sig.any_body && given.into_iter().any(|t| self.asks(t, &mut Vec::new()))
        };
        *sig.asked.get_or_init(find)
    }

    /// Whether such a function is in a `t`; those in `done` were looked at.
    fn asks(&self, t: &Ty, done: &mut Vec<Ty>) -> bool {
        let table = self.table();
        match t {
            Ty::Fn { params, ret, .. } => {
                let is_view = match super::slots::is_open(ret) {
                    true => table.placed_as_view(ret),
                    false => !self.types.slots(ret, false).is_empty(),
                };
                is_view && params.iter().any(|p| super::slots::is_open(p.peeled()))
            }
            Ty::Ref { inner: t, .. } | Ty::Ptr { inner: t, .. } | Ty::OwnPtr { inner: t, .. } => {
                self.asks(t, done)
            }
            Ty::Optional(t) | Ty::Array { elem: t, .. } | Ty::Slice { elem: t, .. } => {
                self.asks(t, done)
            }
            Ty::Tuple(parts) => parts.iter().any(|t| self.asks(t, done)),
            Ty::Named { sym, args } if !done.contains(t) => {
                done.push(t.clone());
                let fields = match table.get(*sym) {
                    Some(ItemSig::Struct(s)) => table.field_types(*sym, args, &s.fields),
                    Some(ItemSig::Union { variants, .. }) => {
                        variants.iter().flat_map(|v| table.payload_types(*sym, args, v)).collect()
                    }
                    _ => Vec::new(),
                };
                args.iter().chain(&fields).any(|t| self.asks(t, done))
            }
            _ => false,
        }
    }

    /// The type with its own type parameters for what it was given, but where one has bounds and was given a
    /// type with some of its own: that one's, declared the same way.
    fn as_declared(&self, t: &Ty) -> Ty {
        let Ty::Named { sym, args } = t else { return t.clone() };
        let params = self.table().type_params(*sym).iter().zip(args);
        let args = params.map(|(p, arg)| match arg {
            Ty::Named { args, .. } if !p.bounds.is_empty() && !args.is_empty() => {
                self.as_declared(arg)
            }
            _ => Ty::Param(p.param.clone()),
        });
        Ty::Named { sym: *sym, args: args.collect() }
    }

    fn meet(&self, t: &Ty, met: &mut Met<'_>) {
        if met.is_made || met.done.contains(t) {
            return;
        }
        met.done.push(t.clone());
        let table = self.table();
        match t {
            Ty::Error | Ty::SelfTy | Ty::Each(_) => met.is_made = true,
            Ty::Param(p) => {
                met.is_there |= t == met.open || is_of(met.open, t);
                self.meet_bounds(t, table.bounds_of(p), met);
            }
            Ty::Assoc(p) => self.meet_bounds(t, &table.assoc_bounds(p), met),
            Ty::Ref { inner: t, .. } | Ty::Ptr { inner: t, .. } | Ty::OwnPtr { inner: t, .. } => {
                self.meet(t, met);
            }
            Ty::Optional(t) | Ty::Fallible(t) | Ty::Range(t) | Ty::ConstSlice(t) => {
                self.meet(t, met);
            }
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } => self.meet(elem, met),
            Ty::Tuple(parts) => parts.iter().for_each(|t| self.meet(t, met)),
            Ty::Fn { params, ret, .. } => met.is_made |= gives(params, ret, met.open),
            Ty::Named { sym, args } => {
                let has_one = args.iter().any(|a| mentions(a, met.open));
                let fields = match table.get(*sym) {
                    Some(ItemSig::Trait(_)) => {
                        let (trait_sym, args) = (*sym, args.clone());
                        let of = TraitRef { trait_sym, args, span: dz_span::Span::DUMMY };
                        return self.meet_bounds(t, &[of], met);
                    }
                    Some(ItemSig::Struct(s)) => {
                        // A derived type may be behind it, whose methods no one sees here.
                        met.is_made |= s.polymorphic && has_one || conjures(s);
                        table.field_types(*sym, args, &s.fields)
                    }
                    Some(ItemSig::Union { variants, methods }) => {
                        met.is_made |= conjures(methods);
                        variants.iter().flat_map(|v| table.payload_types(*sym, args, v)).collect()
                    }
                    Some(ItemSig::Enum { methods, .. }) => {
                        met.is_made |= conjures(methods);
                        Vec::new()
                    }
                    _ => return met.is_made = true,
                };
                // One of a `T` that has none in any field, or has a `^void` too, may keep it where
                // only `unsafe` knows. A few numbers keep nothing, as a `Key<T>`.
                let is_void = |t: &Ty| matches!(t.peeled(), Ty::Void);
                let keeps_one = fields.iter().any(|f| mentions(f, met.open));
                let is_plain =
                    |t: &Ty| matches!(t, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char);
                met.is_made |= has_one
                    && (!keeps_one && !fields.iter().all(is_plain) || fields.iter().any(is_void));
                fields.iter().for_each(|t| self.meet(t, met));
            }
            Ty::Variant(_, _, args) => {
                met.is_made |= args.iter().any(|a| mentions(a, met.open));
            }
            _ => {}
        }
    }

    /// What the methods that `bounds` give an `on` may make.
    fn meet_bounds(&self, on: &Ty, bounds: &[TraitRef], met: &mut Met<'_>) {
        let table = self.table();
        for of in table.trait_closure(bounds, on) {
            let Some(ItemSig::Trait(decl)) = table.get(of.trait_sym) else {
                met.is_made = true;
                return;
            };
            // What an `I::Item` is has its value from there.
            let is_its_own =
                matches!(met.open, Ty::Assoc(p) if p.on == *on && p.trait_sym == of.trait_sym);
            met.is_made |= conjures(decl);
            let params = table.type_params(of.trait_sym).iter().map(|p| p.param.id);
            let map: HashMap<u32, Ty> = params.zip(of.args.iter().cloned()).collect();
            let here = |t: &Ty| ty::substitute_with(t, &map, Some(on));
            for m in decl.methods.values() {
                let params: Vec<Ty> = m.params.iter().map(|p| here(&p.ty)).collect();
                let ret = here(&m.ret);
                // Another `T` made of a `T` alone has what that one has, which was given too.
                let is_of_one = is_one(on, met.open)
                    && params.iter().all(|t| is_one(t, met.open) || !self.may_have_a_view(t));
                if !is_of_one && !is_its_own && gives(&params, &ret, met.open) {
                    met.is_made = true;
                    return;
                }
                self.meet(&ret, met);
            }
        }
    }

    fn may_have_a_view(&self, t: &Ty) -> bool {
        super::slots::is_open(t) || !self.types.slots(t, false).is_empty()
    }
}

/// Whether `t` is the type parameter, or a `&` to one.
fn is_one(t: &Ty, open: &Ty) -> bool {
    matches!(open, Ty::Param(_)) && t.peeled() == open
}

/// Whether `open` is what `on` says its type has, `I::Item` of an `I`.
fn is_of(open: &Ty, on: &Ty) -> bool {
    matches!(open, Ty::Assoc(p) if p.on == *on)
}

/// Whether `t` has an `open` in it, or may have: one that is `I::Item` is in what has an `I`.
fn mentions(t: &Ty, open: &Ty) -> bool {
    match open {
        Ty::Param(p) => t.mentions_param(p.id),
        Ty::Assoc(p) => mentions(t, &p.on),
        _ => true,
    }
}

/// Each `I::Item` in `t`, of a type parameter `I`.
fn projections(t: &Ty, out: &mut Vec<Ty>) {
    match t {
        Ty::Assoc(p) if matches!(p.on, Ty::Param(_)) => out.push(t.clone()),
        Ty::Optional(t) | Ty::Fallible(t) => projections(t, out),
        Ty::Tuple(parts) => parts.iter().for_each(|t| projections(t, out)),
        Ty::Named { args, .. } => args.iter().for_each(|t| projections(t, out)),
        _ => {}
    }
}

/// What each type parameter in `written` is in `t`, the same type at a call.
fn given_for(written: &Ty, t: &Ty, map: &mut HashMap<u32, Ty>) {
    match (written, t) {
        (Ty::Param(p), t) => {
            map.insert(p.id, t.clone());
        }
        (Ty::Ref { inner: a, .. }, Ty::Ref { inner: b, .. })
        | (Ty::Optional(a), Ty::Optional(b))
        | (Ty::Slice { elem: a, .. }, Ty::Slice { elem: b, .. }) => given_for(a, b, map),
        (Ty::Tuple(a), Ty::Tuple(b)) if a.len() == b.len() => {
            a.iter().zip(b).for_each(|(a, b)| given_for(a, b, map));
        }
        (Ty::Named { sym: x, args: a }, Ty::Named { sym: y, args: b }) if x == y => {
            a.iter().zip(b).for_each(|(a, b)| given_for(a, b, map));
        }
        _ => {}
    }
}

/// Whether a function of these types may give a `T`: it returns one, or is lent the place of one.
fn gives(params: &[Ty], ret: &Ty, open: &Ty) -> bool {
    let is_lent = |t: &Ty| match t {
        Ty::Ref { mutable: true, inner } => mentions(inner, open),
        Ty::Slice { mutable: true, elem } => mentions(elem, open),
        _ => false,
    };
    mentions(ret, open) || params.iter().any(is_lent)
}

/// Whether a method gives a value of a type that its caller names and it is given nothing of:
/// `get<X>(&self) -> &X`, of what only `unsafe` knows the type of. A raw pointer is no value yet.
fn conjures(of: &StructSig) -> bool {
    let conjures = |m: &FnSig| {
        m.generics.iter().any(|x| {
            let id = x.param.id;
            !matches!(m.ret, Ty::Ptr { .. })
                && m.ret.mentions_param(id)
                && !m.params.iter().any(|p| p.ty.mentions_param(id))
        })
    };
    of.methods.values().any(conjures)
}
