//! What the check asks of a type, and of nothing else: where in it the views are ([`slots`]),
//! what of another type may be in it, and what writing one over lets go.

use std::rc::Rc;

use dz_check::{ItemSig, TypeTable};
use dz_hir::ty::Ty;

use super::known::{Asked, Known, Shared, Type};
use super::place::Hop;
use crate::steps::{types, Element, Step};

/// One place in a value that keeps a view.
#[derive(Clone, Debug)]
pub struct Slot {
    /// The steps to it from the value.
    pub hops: Shared<Hop>,
    /// The view's type; [`Ty::Error`] where it may be of any.
    pub ty: Ty,
    /// Whether it stands for every view there is further in, of a type that holds itself.
    pub rest: bool,
}

/// Where a closure keeps what it captured to write, and what it captured only to read.
pub const WRITTEN: Hop = Hop::Part(0);
pub const ONLY_READ: Hop = Hop::Part(1);

/// How far in a type is looked for views before the rest of it is one slot.
const DEEPEST: usize = 14;
const MOST: usize = 96;

/// Answers about types, each worked out once ([`Known`]).
pub struct Types<'a> {
    pub table: &'a TypeTable,
    res: &'a dz_resolve::Resolution,
    known: Rc<Known>,
    /// `Rc` and `Weak`.
    counted: Vec<dz_resolve::SymbolId>,
}

/// What a value of a type refers to: its type, and whether it is a sequence's memory.
pub type Seen = (Ty, bool);

impl<'a> Types<'a> {
    pub fn new(table: &'a TypeTable, res: &'a dz_resolve::Resolution) -> Self {
        let counted = ["Rc", "Weak"].iter().filter_map(|n| res.lookup(res.prelude, n)).collect();
        Types { table, res, known: Known::of(table), counted }
    }

    /// Where the views in a value of `ty` are; in what a view of a sequence is of, if `memory`.
    pub fn slots(&self, ty: &Ty, memory: bool) -> Shared<Slot> {
        self.slots_of(&self.known.get(ty), memory)
    }

    pub(super) fn slots_of(&self, of: &Type, memory: bool) -> Shared<Slot> {
        of.slots[usize::from(memory)].get_or_init(|| self.slots_in(&of.ty, memory)).clone()
    }

    fn slots_in(&self, ty: &Ty, memory: bool) -> Shared<Slot> {
        let mut out = Vec::new();
        self.find(ty, memory, true, &mut Vec::new(), &mut Vec::new(), &mut out);
        if out.iter().all(|s| s.rest) && !matches!(ty, Ty::Error) {
            out.clear();
        }
        if out.len() > MOST {
            out = vec![Slot { hops: Vec::new().into(), ty: Ty::Error, rest: true }];
        }
        out.into()
    }

    /// `followed`: whether a raw pointer here is one the check follows, a local's or a field
    /// that a view struct ties.
    fn find(
        &self,
        ty: &Ty,
        memory: bool,
        followed: bool,
        at: &mut Vec<Hop>,
        inside: &mut Vec<Ty>,
        out: &mut Vec<Slot>,
    ) {
        macro_rules! slot {
            ($rest:expr, $ty:expr) => {
                out.push(Slot { hops: at.clone().into(), ty: $ty.clone(), rest: $rest })
            };
        }
        // The same of a part, `hops` on.
        macro_rules! into {
            ($hops:expr, $ty:expr, $memory:expr, $followed:expr, $out:expr) => {{
                let len = at.len();
                at.extend_from_slice($hops);
                self.find($ty, $memory, $followed, at, inside, $out);
                at.truncate(len);
            }};
        }
        if at.len() > DEEPEST {
            return slot!(true, Ty::Error);
        }
        const ANY: Hop = Hop::Element(Element::Any);
        match ty {
            Ty::Ref { .. } => slot!(false, ty),
            Ty::Fn { view: true, .. } if memory => slot!(false, ty),
            // What it captured to write, and what it only reads: its type says neither.
            Ty::Fn { view: true, .. } => {
                for hop in [WRITTEN, ONLY_READ] {
                    at.push(hop);
                    slot!(false, ty);
                    at.pop();
                }
            }
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) if memory => {
                into!(&[ANY], elem, false, followed, out);
            }
            Ty::Str | Ty::ConstStr if memory => {}
            Ty::Slice { .. } | Ty::Str | Ty::CStr => slot!(false, ty),
            // What a `const` view is of never ends.
            Ty::ConstSlice(_) | Ty::ConstStr | Ty::ConstCStr => {}
            Ty::Ptr { .. } | Ty::RawCStr if followed => slot!(false, ty),
            Ty::Ptr { .. } | Ty::RawCStr => {}
            Ty::OwnPtr { inner, .. } => into!(&[Hop::Owned, ANY], inner, false, false, out),
            Ty::Optional(t) => into!(&[Hop::Some], t, false, followed, out),
            Ty::Fallible(t) => into!(&[Hop::Ok], t, false, followed, out),
            Ty::Array { elem, .. } => into!(&[ANY], elem, false, followed, out),
            Ty::Tuple(parts) if parts.iter().any(|p| dz_hir::ty::pack_entry(p).is_some()) => {
                if self.table.stored_as_view(ty) {
                    slot!(true, Ty::Error);
                }
            }
            Ty::Tuple(parts) => {
                for (i, t) in parts.iter().enumerate() {
                    into!(&[Hop::Part(i)], t, false, followed, out);
                }
            }
            Ty::Each(e) => {
                if self.table.stored_as_view(&e.ty) {
                    slot!(true, Ty::Error);
                }
            }
            Ty::Param(_) | Ty::Assoc(_) => {
                if self.table.placed_as_view(ty) {
                    slot!(false, ty);
                }
            }
            // What a method's `Self` is, a trait's say, no one knows.
            Ty::SelfTy => slot!(false, ty),
            Ty::Error => slot!(true, ty),
            Ty::Named { sym, args } => {
                if inside.contains(ty) {
                    return slot!(true, Ty::Error);
                }
                let table = self.table;
                inside.push(ty.clone());
                match table.get(*sym) {
                    // What implements it may hold any view.
                    Some(ItemSig::Trait(_)) => slot!(false, ty),
                    Some(ItemSig::Struct(s)) => {
                        let tys = table.field_types(*sym, args, &s.fields);
                        for (f, t) in s.fields.iter().zip(&tys) {
                            let name: std::sync::Arc<str> = f.name.as_str().into();
                            let tied = self.is_tied(*sym, &f.name);
                            let hop = if s.is_union || f.in_union {
                                Hop::Overlaid(name)
                            } else {
                                Hop::Field(name)
                            };
                            into!(&[hop], t, false, tied, out);
                        }
                        // One that derives from it may keep more, and this may be one.
                        let is_base =
                            s.methods.values().any(|m| m.dispatch != dz_ast::Dispatch::Static);
                        if is_base && self.table.is_view_struct(*sym) {
                            let mut hops = at.clone();
                            hops.push(Hop::AnyField);
                            out.push(Slot { hops: hops.into(), ty: Ty::Error, rest: false });
                        }
                    }
                    Some(ItemSig::Union { variants, .. }) => {
                        for (i, v) in variants.iter().enumerate() {
                            let payload = match v.carries {
                                Some(c) => Ty::plain(c),
                                None => Ty::Variant(*sym, i, args.clone()),
                            };
                            into!(&[Hop::Payload(i)], &payload, false, false, out);
                        }
                    }
                    _ => {}
                }
                inside.pop();
            }
            Ty::Variant(sym, index, args) => {
                let Some(ItemSig::Union { variants, .. }) = self.table.get(*sym) else { return };
                let Some(v) = variants.get(*index) else { return };
                let tys = self.table.payload_types(*sym, args, v);
                for (f, t) in v.fields.iter().zip(&tys) {
                    let hop = Hop::Field(f.name.as_str().into());
                    into!(&[hop], t, false, false, out);
                }
            }
            Ty::Never
            | Ty::Void
            | Ty::Bool
            | Ty::Char
            | Ty::Int(_)
            | Ty::Float(_)
            | Ty::IntLit
            | Ty::FloatLit
            | Ty::Range(_)
            | Ty::Fn { view: false, .. }
            | Ty::Builtin(_) => {}
        }
    }

    /// Whether a tie of the view struct `sym` starts at its field `name`.
    pub fn is_tied(&self, sym: dz_resolve::SymbolId, name: &str) -> bool {
        self.table.is_view_struct(sym)
            && dz_check::ties::tie_decls(self.table, sym)
                .iter()
                .flat_map(|t| &t.paths)
                .any(|p| p.root.name == name)
    }

    /// What a view of type `view` is of.
    pub fn seen(&self, view: &Ty) -> Seen {
        let (of, memory) = self.seen_of(&self.known.get(view));
        (of.ty.clone(), memory)
    }

    pub(super) fn seen_of(&self, view: &Type) -> (Rc<Type>, bool) {
        view.seen(&self.known, || self.seen_by(&view.ty))
    }

    fn seen_by(&self, view: &Ty) -> Seen {
        let step = match view {
            Ty::Ptr { .. } => Step::Raw,
            Ty::RawCStr => return (Ty::Str, true),
            // What a closure captured has any type, and only another function value leads to it.
            Ty::Fn { .. } => return (view.clone(), false),
            _ => Step::Deref,
        };
        types::step_type(self.table, view, false, &step).unwrap_or((Ty::Error, false))
    }

    /// Whether what is said to be a `b` may be an `a`: the same type, or one that stands for
    /// others, a base, a trait or a parameter.
    pub fn may_be(&self, a: &Ty, b: &Ty) -> bool {
        use Ty as T;
        match (a, b) {
            (T::Error | T::Param(_) | T::Assoc(_) | T::SelfTy | T::Each(_), _)
            | (_, T::Error | T::Param(_) | T::Assoc(_) | T::SelfTy | T::Each(_)) => true,
            (
                T::Ref { inner: x, .. } | T::Ptr { inner: x, .. } | T::OwnPtr { inner: x, .. },
                T::Ref { inner: y, .. } | T::Ptr { inner: y, .. } | T::OwnPtr { inner: y, .. },
            ) => self.may_be(x, y),
            // `&&T` is the `&T`.
            (T::Ref { mutable: false, inner: x }, y) if types::is_view(y) => self.may_be(x, y),
            (x, T::Ref { mutable: false, inner: y }) if types::is_view(x) => self.may_be(x, y),
            (
                T::Slice { elem: x, .. } | T::ConstSlice(x),
                T::Slice { elem: y, .. } | T::ConstSlice(y),
            )
            | (T::Array { elem: x, .. }, T::Array { elem: y, .. })
            | (T::Optional(x), T::Optional(y))
            | (T::Fallible(x), T::Fallible(y))
            | (T::Range(x), T::Range(y)) => self.may_be(x, y),
            (T::Str | T::ConstStr, T::Str | T::ConstStr) => true,
            (T::CStr | T::ConstCStr | T::RawCStr, T::CStr | T::ConstCStr | T::RawCStr) => true,
            (T::Tuple(x), T::Tuple(y)) => {
                x.len() != y.len() || x.iter().zip(y).all(|(x, y)| self.may_be(x, y))
            }
            (T::Named { sym: x, args: p }, T::Named { sym: y, args: q }) => {
                let is_trait = |s| matches!(self.table.get(s), Some(ItemSig::Trait(_)));
                if x == y {
                    return p.iter().zip(q).all(|(x, y)| self.may_be(x, y));
                }
                is_trait(*x)
                    || is_trait(*y)
                    || self.table.inherits_from(*x, *y)
                    || self.table.inherits_from(*y, *x)
            }
            (T::Fn { .. }, T::Fn { .. }) => true,
            // A struct a trait stands for may be any other type too.
            (T::Named { sym, .. }, _) | (_, T::Named { sym, .. }) => {
                matches!(self.table.get(*sym), Some(ItemSig::Trait(_)))
            }
            (a, b) => a == b,
        }
    }

    /// The same, of two that are known.
    pub(super) fn known_may_be(&self, a: &Type, b: &Type) -> bool {
        // Whatever it is, it may be itself.
        a.id == b.id || self.known.pair(Asked::MayBe, a.id, b.id, || self.may_be(&a.ty, &b.ty))
    }

    pub(super) fn known_alike(&self, a: &Type, b: &Type) -> bool {
        a.id == b.id || self.known.pair(Asked::Alike, a.id, b.id, || self.alike(&a.ty, &b.ty))
    }

    /// Whether they are the same but for what a view of one says of writing and of ending.
    pub fn alike(&self, a: &Ty, b: &Ty) -> bool {
        let (a, b) = (one_view(a), one_view(b));
        a == b || (!matches!(a, Ty::Error) && !matches!(b, Ty::Error) && self.same_shape(a, b))
    }

    fn same_shape(&self, a: &Ty, b: &Ty) -> bool {
        use Ty as T;
        match (a, b) {
            (
                T::Ref { inner: x, .. } | T::Ptr { inner: x, .. } | T::OwnPtr { inner: x, .. },
                T::Ref { inner: y, .. } | T::Ptr { inner: y, .. } | T::OwnPtr { inner: y, .. },
            ) => self.same_shape(x, y),
            (
                T::Slice { elem: x, .. } | T::ConstSlice(x),
                T::Slice { elem: y, .. } | T::ConstSlice(y),
            )
            | (T::Optional(x), T::Optional(y))
            | (T::Fallible(x), T::Fallible(y))
            | (T::Array { elem: x, .. }, T::Array { elem: y, .. }) => self.same_shape(x, y),
            (T::Str | T::ConstStr, T::Str | T::ConstStr) => true,
            (T::Tuple(x), T::Tuple(y)) => {
                x.len() == y.len() && x.iter().zip(y).all(|(x, y)| self.same_shape(x, y))
            }
            (T::Named { sym: x, args: p }, T::Named { sym: y, args: q }) => {
                x == y && p.iter().zip(q).all(|(x, y)| self.same_shape(x, y))
            }
            (T::Fn { .. }, T::Fn { .. }) => true,
            _ => a == b,
        }
    }

    /// Whether what a `t` holds and owns may hold a `seen` in it: itself, a part, what an owning
    /// pointer has. Not what a view in it is of. True where nothing says.
    pub fn holds(&self, t: &Seen, seen: &Seen) -> bool {
        self.holds_once(t, seen, true)
    }

    fn holds_once(&self, t: &Seen, seen: &Seen, itself: bool) -> bool {
        let (a, b) = (self.known.get(&t.0), self.known.get(&seen.0));
        let asked = Asked::Holds { memory: t.1, of_memory: seen.1, itself };
        self.known
            .pair(asked, a.id, b.id, || self.holds_at(&t.0, t.1, seen, itself, &mut Vec::new()))
    }

    /// The same, but itself.
    pub fn holds_within(&self, t: &Seen, seen: &Seen) -> bool {
        self.holds_once(t, seen, false)
    }

    /// Whether something of type `seen` may have another in it: a node has the next one.
    pub fn nests(&self, seen: &Seen) -> bool {
        let of = self.known.get(&seen.0);
        *of.nests[usize::from(seen.1)].get_or_init(|| self.nests_at(seen))
    }

    fn nests_at(&self, seen: &Seen) -> bool {
        match (seen.0.element(), seen.1) {
            (Some(e), true) => {
                self.nests(&(e.clone(), false)) || { self.holds_within(&(e.clone(), false), seen) }
            }
            _ => match &seen.0 {
                Ty::Str | Ty::ConstStr => false,
                // What one of these has in it, only a method of its bounds knows.
                Ty::Param(p) => !self.table.bounds_of(p).is_empty(),
                Ty::Assoc(p) => !self.table.assoc_bounds(p).is_empty(),
                _ => self.holds_within(seen, seen),
            },
        }
    }

    /// Whether `sym` is a class of C++'s that may keep memory of its own: with a destructor, or
    /// with a pointer in it.
    pub fn is_a_class(&self, sym: dz_resolve::SymbolId) -> bool {
        self.table.struct_sig(sym).is_some_and(|s| s.cpp_owned || s.points_out)
    }

    /// Whether C++ may have a `t` of its own: any type but one that a Dazzle module declares.
    fn may_be_cpp_s(&self, t: &Ty) -> bool {
        match t {
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => self.may_be_cpp_s(elem),
            Ty::Named { sym, .. } => {
                self.res.cpp_path(*sym).is_some()
                    || matches!(self.table.get(*sym), Some(ItemSig::Trait(_)))
            }
            _ => true,
        }
    }

    fn holds_at(
        &self,
        t: &Ty,
        memory: bool,
        seen: &Seen,
        itself: bool,
        inside: &mut Vec<Ty>,
    ) -> bool {
        // One of a sequence is a sequence of one, `[x]`, and text may be of any bytes.
        let is_seen = if seen.1 {
            match &seen.0 {
                Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => {
                    self.may_be(t, elem)
                        || (memory && self.may_be(t, &seen.0))
                        || (memory && matches!(t, Ty::Str) && super::place::plain_bytes(elem))
                }
                Ty::Str | Ty::ConstStr => match t {
                    Ty::Int(dz_hir::ty::IntTy::U8 | dz_hir::ty::IntTy::I8) | Ty::Char => true,
                    Ty::Str | Ty::ConstStr => memory,
                    // A `String` keeps its text in two words.
                    Ty::Array { elem, .. } => super::place::plain_bytes(elem),
                    _ => false,
                },
                _ => true,
            }
        } else {
            !memory && self.may_be(t, &seen.0)
        };
        if itself && is_seen {
            return true;
        }
        let mut into = |t: &Ty| self.holds_at(t, false, seen, true, inside);
        match t {
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => memory && into(elem),
            Ty::Str | Ty::ConstStr => memory && !seen.1 && super::place::plain_bytes(&seen.0),
            Ty::OwnPtr { inner, .. } => into(inner),
            Ty::Optional(t) | Ty::Fallible(t) | Ty::Array { elem: t, .. } => into(t),
            Ty::Tuple(parts) => parts.iter().any(into),
            Ty::Each(_) | Ty::Param(_) | Ty::Assoc(_) | Ty::SelfTy | Ty::Error => true,
            Ty::Named { sym, args } => {
                if inside.contains(t) {
                    return false;
                }
                inside.push(t.clone());
                let table = self.table;
                let found = match table.get(*sym) {
                    Some(ItemSig::Trait(_)) => true,
                    Some(ItemSig::Struct(s)) => {
                        // A derived type may be behind it, with fields no one sees here, and a class of
                        // C++'s has private ones, and memory behind a pointer.
                        s.polymorphic
                            || self.is_a_class(*sym) && self.may_be_cpp_s(&seen.0)
                            || table
                                .field_types(*sym, args, &s.fields)
                                .iter()
                                .any(|t| self.holds_at(t, false, seen, true, inside))
                    }
                    Some(ItemSig::Union { variants, .. }) => variants.iter().any(|v| {
                        v.carries.is_some_and(|c| {
                            self.holds_at(&Ty::plain(c), false, seen, true, inside)
                        }) || table
                            .payload_types(*sym, args, v)
                            .iter()
                            .any(|t| self.holds_at(t, false, seen, true, inside))
                    }),
                    _ => false,
                };
                inside.pop();
                found
            }
            Ty::Variant(sym, index, args) => match self.table.get(*sym) {
                Some(ItemSig::Union { variants, .. }) => variants.get(*index).is_some_and(|v| {
                    (self.table.payload_types(*sym, args, v).iter())
                        .any(|t| self.holds_at(t, false, seen, true, inside))
                }),
                _ => true,
            },
            _ => false,
        }
    }

    /// Whether writing a `t` over ends anything at all: it owns memory, or has a part that is
    /// there only for some values.
    pub fn lets_go(&self, t: &Ty) -> bool {
        self.lets_go_but(t, false)
    }

    /// The same at a place: a slice of memory is its elements, not a view of them.
    pub fn lets_go_at(&self, (t, memory): (Ty, bool)) -> bool {
        match t {
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) if memory => self.lets_go(&elem),
            t => self.lets_go(&t),
        }
    }

    /// The same, of what a `kills` has to say: all of it but the handles of an `Rc`.
    pub fn must_say(&self, t: &Ty) -> bool {
        self.lets_go_but(t, true)
    }

    fn lets_go_but(&self, t: &Ty, counted: bool) -> bool {
        self.lets_go_of(&self.known.get(t), counted)
    }

    pub(super) fn lets_go_of(&self, t: &Type, counted: bool) -> bool {
        *t.lets_go[usize::from(counted)]
            .get_or_init(|| self.lets_go_in(&t.ty, counted, &mut Vec::new()))
    }

    fn lets_go_in(&self, t: &Ty, counted: bool, inside: &mut Vec<Ty>) -> bool {
        match t {
            Ty::OwnPtr { .. } | Ty::Optional(_) | Ty::Fallible(_) => true,
            Ty::Param(_) | Ty::Assoc(_) | Ty::SelfTy | Ty::Error => true,
            Ty::Each(e) => self.lets_go_in(&e.ty, counted, inside),
            Ty::Array { elem, .. } => self.lets_go_in(elem, counted, inside),
            Ty::Tuple(parts) => parts.iter().any(|p| self.lets_go_in(p, counted, inside)),
            Ty::Variant(sym, index, args) => match self.table.get(*sym) {
                Some(ItemSig::Union { variants, .. }) => variants.get(*index).is_some_and(|v| {
                    (self.table.payload_types(*sym, args, v).iter())
                        .any(|t| self.lets_go_in(t, counted, inside))
                }),
                _ => true,
            },
            Ty::Named { sym, .. } if counted && self.counted.contains(sym) => false,
            Ty::Named { sym, args } => match self.table.get(*sym) {
                Some(ItemSig::Struct(s)) => {
                    if inside.contains(t) {
                        return false;
                    }
                    inside.push(t.clone());
                    // What a `drop` of its own gives back may be anything. A member of a union of
                    // C's is there no longer once another is written: its tag says which is, but
                    // for numbers, which any bits are, and with no tag `unsafe` does (D-0237).
                    let found = self.drops_itself(t)
                        || self.is_a_class(*sym)
                        || self.table.tag_guards(*sym)
                        || (self.table.field_types(*sym, args, &s.fields).iter())
                            .any(|t| self.lets_go_in(t, counted, inside));
                    inside.pop();
                    found
                }
                Some(ItemSig::Enum { .. }) => false,
                Some(_) => true,
                None => true,
            },
            _ => false,
        }
    }

    /// A view struct with a `drop`, its own or a base's: what is got from one ends with it.
    pub fn is_guard(&self, t: &Ty) -> bool {
        let Ty::Named { sym, .. } = t else { return false };
        self.table.is_view_struct(*sym) && self.drops_itself(t)
    }

    pub(super) fn is_guard_of(&self, t: &Type) -> bool {
        *t.is_guard.get_or_init(|| self.is_guard(&t.ty))
    }

    /// The same, or a type that one may be given for (T-1119); or an owner of what it gives views
    /// of, which ends as one does.
    pub fn may_be_guard(&self, t: &Ty) -> bool {
        match t {
            Ty::Param(_) | Ty::Assoc(_) => self.table.placed_as_view(t),
            // What a trait's default body is given for: an implementation's type may be one.
            Ty::SelfTy => true,
            _ => self.is_guard(t),
        }
    }

    /// Whether a view struct's method lends its own where a trait says what it views.
    pub fn lends_by_a_trait(&self, t: &Ty) -> bool {
        let Ty::Named { sym, .. } = t else { return false };
        *self.known.get(t).lends.get_or_init(|| dz_check::ties::lends_by_a_trait(self.table, *sym))
    }

    /// Whether dropping a `t` runs a `drop` the program or `std` wrote for it.
    pub fn drops_itself(&self, t: &Ty) -> bool {
        let Ty::Named { sym, .. } = t else { return false };
        self.table.with_bases(*sym).iter().any(|b| {
            self.table.drop_impl(*b).is_some()
                || self.table.struct_sig(*b).is_some_and(|s| s.drop.is_some() || s.cpp_owned)
        })
    }

    /// Whether a `drop` that runs as a `t` ends may read the views in it: one of a view struct
    /// in it does. A list of views only frees its array.
    pub fn drop_reads(&self, t: &Ty) -> bool {
        self.drop_reads_of(&self.known.get(t))
    }

    pub(super) fn drop_reads_of(&self, t: &Type) -> bool {
        *t.drop_reads.get_or_init(|| self.drop_reads_at(&t.ty, &mut Vec::new()))
    }

    fn drop_reads_at(&self, t: &Ty, inside: &mut Vec<Ty>) -> bool {
        match t {
            Ty::OwnPtr { inner: t, .. }
            | Ty::Optional(t)
            | Ty::Fallible(t)
            | Ty::Array { elem: t, .. } => self.drop_reads_at(t, inside),
            Ty::Tuple(parts) => parts.iter().any(|p| self.drop_reads_at(p, inside)),
            Ty::Named { sym, args } => {
                if inside.contains(t) {
                    return false;
                }
                if self.is_guard(t) {
                    return true;
                }
                inside.push(t.clone());
                let found = self.table.struct_sig(*sym).is_some_and(|s| {
                    (self.table.field_types(*sym, args, &s.fields).iter())
                        .any(|t| self.drop_reads_at(t, inside))
                });
                inside.pop();
                found
            }
            _ => false,
        }
    }
}

/// Whether nothing says what it is: it may be of any type, or hold one.
pub fn is_open(t: &Ty) -> bool {
    matches!(t, Ty::Error | Ty::Param(_) | Ty::Assoc(_) | Ty::SelfTy | Ty::Each(_))
}

/// The view that a `&` of a view is: the same words (T-0449).
fn one_view(mut t: &Ty) -> &Ty {
    while let Ty::Ref { mutable: false, inner } = t {
        if !matches!(**inner, Ty::Ref { .. }) && !types::is_view(inner) {
            break;
        }
        t = inner;
    }
    t
}
