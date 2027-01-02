//! What is worked out of a type, or of the signature of a call, once for all the bodies of a program
//! and not once in each: the lowering and the check ask the same few questions of the same few
//! hundred types at every instruction.
//!
//! It is kept with the type table ([`TypeTable::kept`]), which no longer changes when bodies are
//! checked, so an answer is one for good.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::ops::Deref;
use std::rc::Rc;
use std::sync::Arc;

use dz_check::ties::Step as ClauseStep;
use dz_check::{FnSig, ItemSig, TypeTable};
use dz_hir::ty::{FnKills, Param, Ty};
use dz_hir::{Body, Callee, ExprId, ExprKind};
use dz_resolve::SymbolId;

use super::callee::Sig;
use super::slots::{Seen, Slot};
use crate::steps::{types, Step};

/// A list that many keep: a copy of it is a number more on its count.
pub(crate) struct Shared<T>(Rc<[T]>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Shared(self.0.clone())
    }
}

impl<T> Deref for Shared<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.0
    }
}

impl<T> From<Vec<T>> for Shared<T> {
    fn from(of: Vec<T>) -> Self {
        Shared(of.into())
    }
}

impl<T: PartialEq> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Its parts by value, for a caller that keeps none of the list.
impl<T: Clone> IntoIterator for Shared<T> {
    type Item = T;
    type IntoIter = Parts<T>;

    fn into_iter(self) -> Parts<T> {
        Parts { of: self, next: 0 }
    }
}

impl<'s, T> IntoIterator for &'s Shared<T> {
    type Item = &'s T;
    type IntoIter = std::slice::Iter<'s, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

pub(crate) struct Parts<T> {
    of: Shared<T>,
    next: usize,
}

impl<T: Clone> Iterator for Parts<T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        self.next += 1;
        self.of.get(self.next - 1).cloned()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.of.len().saturating_sub(self.next);
        (left, Some(left))
    }
}

/// A map whose keys are the check's own numbers and names, which no one chooses so as to collide.
/// Nothing goes through one in its order.
pub(crate) type Map<K, V> = HashMap<K, V, BuildHasherDefault<Fast>>;

/// The multiply and rotate that rustc hashes its own tables with.
#[derive(Default)]
pub(crate) struct Fast(u64);

impl Fast {
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for Fast {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for word in bytes.chunks(8) {
            let mut whole = [0; 8];
            whole[..word.len()].copy_from_slice(word);
            self.add(u64::from_le_bytes(whole));
        }
    }

    fn write_u8(&mut self, n: u8) {
        self.add(n.into());
    }

    fn write_u32(&mut self, n: u32) {
        self.add(n.into());
    }

    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }

    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }

    fn write_isize(&mut self, n: isize) {
        self.add(n as u64);
    }
}

/// A type met, and what was asked of it.
pub(crate) struct Type {
    pub ty: Ty,
    /// Its number: the same for the same type.
    pub id: u32,
    /// Where the views in a value of it are, and in its memory.
    pub(super) slots: [OnceCell<Shared<Slot>>; 2],
    /// [`super::slots::Types::lets_go`] and `must_say`.
    pub(super) lets_go: [OnceCell<bool>; 2],
    pub(super) drop_reads: OnceCell<bool>,
    pub(super) is_guard: OnceCell<bool>,
    /// [`super::slots::Types::lends_by_a_trait`].
    pub(super) lends: OnceCell<bool>,
    pub(super) nests: [OnceCell<bool>; 2],
    /// What a view of this type is of, a type by its number.
    seen: OnceCell<(u32, bool)>,
    /// What an `own` pointer of this type has: a sequence.
    owned: OnceCell<Option<u32>>,
    /// What each step leads to, from a value of it and from its memory.
    #[allow(clippy::type_complexity)]
    after: RefCell<Map<(bool, Step), Option<(u32, bool)>>>,
    texts: OnceCell<Rc<[Rc<str>]>>,
    /// Where each path of each of its ties goes, by their places in its declaration.
    #[allow(clippy::type_complexity)]
    pub(super) tied: RefCell<Map<(usize, usize), Option<Rc<[ClauseStep]>>>>,
    /// [`types::owns`] and [`types::drop_order`].
    pub(in crate::steps) owns: OnceCell<bool>,
    #[allow(clippy::type_complexity)]
    pub(in crate::steps) drop_order: OnceCell<Option<Rc<[(Step, Ty)]>>>,
}

/// Every type met.
#[derive(Default)]
pub(crate) struct Known {
    types: RefCell<Vec<Rc<Type>>>,
    by_hash: RefCell<Map<u64, Vec<u32>>>,
    /// Questions of two types, each by its number: [`super::slots::Types::may_be`], ...
    pub(super) pairs: RefCell<Map<(Asked, u32, u32), bool>>,
    /// The signature of each call met, as the check has it and as the lowering has.
    pub(super) sigs: RefCell<Map<Call, Option<Rc<Sig>>>>,
    pub(in crate::steps) lowered_sigs: RefCell<Map<Call, Option<Rc<FnSig>>>>,
}

/// All that the signature of a call depends on: two that are the same have the same.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Call {
    of: Option<SymbolId>,
    kind: u8,
    /// Which constructor.
    index: usize,
    name: String,
    /// Types by their numbers.
    types: Vec<u32>,
}

/// A question of two types.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Asked {
    MayBe,
    Alike,
    /// Whether the first, or its memory, holds the second, or its memory; itself too, or not.
    Holds {
        memory: bool,
        of_memory: bool,
        itself: bool,
    },
}

impl Known {
    pub fn of(table: &TypeTable) -> Rc<Known> {
        table.kept().unwrap_or_default()
    }

    /// What is known of `ty`.
    pub fn get(&self, ty: &Ty) -> Rc<Type> {
        let mut hash = Fast::default();
        hash_type(ty, &mut hash);
        let mut by_hash = self.by_hash.borrow_mut();
        let known = by_hash.entry(hash.finish()).or_default();
        let mut types = self.types.borrow_mut();
        if let Some(n) = known.iter().find(|n| is_same(&types[**n as usize].ty, ty)) {
            return types[*n as usize].clone();
        }
        let id = types.len() as u32;
        known.push(id);
        types.push(Rc::new(Type {
            ty: ty.clone(),
            id,
            slots: Default::default(),
            lets_go: Default::default(),
            drop_reads: OnceCell::new(),
            is_guard: OnceCell::new(),
            lends: OnceCell::new(),
            nests: Default::default(),
            seen: OnceCell::new(),
            owned: OnceCell::new(),
            after: RefCell::default(),
            texts: OnceCell::new(),
            tied: RefCell::default(),
            owns: OnceCell::new(),
            drop_order: OnceCell::new(),
        }));
        types[id as usize].clone()
    }

    /// What the call `e` of `body` is told by; none where only its body can say.
    pub fn call(&self, table: &TypeTable, body: &Body, e: ExprId) -> Option<Call> {
        let ExprKind::Call { callee, args } = &body.expr(e).kind else { return None };
        let number = |t: &Ty| self.get(t).id;
        let numbers = |of: &[Ty]| of.iter().map(number).collect::<Vec<_>>();
        // Between lists of types, so that none runs into the next.
        const END: u32 = u32::MAX;
        // Which implementation of a trait it is may be told by what it is given and what it gives.
        let given = |types: &mut Vec<u32>| {
            types.push(END);
            types.push(args.first().map_or(END, |a| number(body.ty(*a))));
            types.push(number(body.ty(e)));
        };
        let call = |kind: u8, of: SymbolId, name: &str, types: Vec<u32>| Call {
            of: Some(of),
            kind,
            index: 0,
            name: name.to_owned(),
            types,
        };
        Some(match callee {
            Callee::Fn { sym, type_args } => call(0, *sym, "", numbers(type_args)),
            Callee::Method { recv, owner, name, method_args } => {
                let mut types = numbers(method_args);
                types.push(number(body.ty(*recv).peeled()));
                if matches!(table.get(*owner), Some(ItemSig::Trait(_))) {
                    given(&mut types);
                }
                call(1, *owner, name, types)
            }
            Callee::BaseMethod { recv, owner, name } => {
                call(2, *owner, name, vec![number(body.ty(*recv).peeled())])
            }
            Callee::Assoc { owner, type_args, name, method_args } => {
                let mut types = numbers(type_args);
                types.push(END);
                types.extend(numbers(method_args));
                call(3, *owner, name, types)
            }
            Callee::TraitFn { trait_sym, self_ty, name, method_args } => {
                let mut types = numbers(method_args);
                types.push(number(self_ty));
                given(&mut types);
                call(4, *trait_sym, name, types)
            }
            Callee::Ctor { owner, index } => {
                Call { index: *index, ..call(5, *owner, "", vec![number(body.ty(e))]) }
            }
            Callee::Value(value) => match &body.expr(*value).kind {
                ExprKind::FnItem { sym, type_args } => call(6, *sym, "", numbers(type_args)),
                _ => return None,
            },
        })
    }

    pub fn at(&self, id: u32) -> Rc<Type> {
        self.types.borrow()[id as usize].clone()
    }

    /// The answer of `find` to what is asked of `a` and `b`, asked once.
    pub(super) fn pair(&self, asked: Asked, a: u32, b: u32, find: impl FnOnce() -> bool) -> bool {
        let key = (asked, a, b);
        if let Some(known) = self.pairs.borrow().get(&key) {
            return *known;
        }
        let found = find();
        self.pairs.borrow_mut().insert(key, found);
        found
    }
}

impl Type {
    /// What `step` leads to from one of these; none where no type says.
    pub fn after(
        &self,
        table: &TypeTable,
        known: &Known,
        memory: bool,
        step: &Step,
    ) -> Option<(Rc<Type>, bool)> {
        let key = (memory, step.clone());
        let before = self.after.borrow().get(&key).copied();
        let found = before.unwrap_or_else(|| {
            let found = match types::step_type(table, &self.ty, memory, step) {
                Ok((t, m)) if !matches!(t, Ty::Error) => Some((known.get(&t).id, m)),
                _ => None,
            };
            self.after.borrow_mut().insert(key, found);
            found
        });
        found.map(|(id, m)| (known.at(id), m))
    }

    /// The memory that a pointer of this type has: a sequence, whatever its length.
    pub fn owned(&self, known: &Known) -> Option<Rc<Type>> {
        let found = self.owned.get_or_init(|| match &self.ty {
            Ty::OwnPtr { inner, .. } | Ty::Ptr { inner, .. } => {
                Some(known.get(&Ty::Slice { mutable: true, elem: inner.clone() }).id)
            }
            _ => None,
        });
        found.map(|id| known.at(id))
    }

    /// What a view of this type is of ([`super::slots::Types::seen`]).
    pub fn seen(&self, known: &Known, find: impl FnOnce() -> Seen) -> (Rc<Type>, bool) {
        let (id, memory) = *self.seen.get_or_init(|| {
            let (ty, memory) = find();
            (known.get(&ty).id, memory)
        });
        (known.at(id), memory)
    }

    /// The fields that are plain bytes a tie names, `tie @text = m_store`.
    pub fn texts(&self, table: &TypeTable) -> &[Rc<str>] {
        self.texts.get_or_init(|| {
            let Ty::Named { sym, args } = &self.ty else { return Rc::default() };
            let Some(ItemSig::Struct(s) | ItemSig::Trait(s)) = table.get(*sym) else {
                return Rc::default();
            };
            let ties = dz_check::ties::tie_decls(table, *sym);
            let is_named = |name: &str| {
                ties.iter().any(|t| {
                    t.name.is_some()
                        && t.paths.iter().any(|p| p.root.name == name && p.steps.is_empty())
                })
            };
            if !s.fields.iter().any(|f| is_named(&f.name)) {
                return Rc::default();
            }
            let tys = table.field_types(*sym, args, &s.fields);
            let texts = s
                .fields
                .iter()
                .zip(&tys)
                .filter(|(f, t)| super::place::plain_bytes(t) && is_named(&f.name));
            texts.map(|(f, _)| f.name.as_str().into()).collect()
        })
    }
}

/// Whether `a` and `b` are one type in all that this check may ask of them. More than `==` says,
/// which leaves out what is no part of a type's identity: a function type's clauses, and what a
/// parameter may be given.
fn is_same(a: &Ty, b: &Ty) -> bool {
    let all =
        |a: &[Ty], b: &[Ty]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| is_same(a, b));
    match (a, b) {
        (Ty::Ptr { mutable: m, inner: x }, Ty::Ptr { mutable: n, inner: y })
        | (Ty::OwnPtr { mutable: m, inner: x }, Ty::OwnPtr { mutable: n, inner: y })
        | (Ty::Ref { mutable: m, inner: x }, Ty::Ref { mutable: n, inner: y })
        | (Ty::Slice { mutable: m, elem: x }, Ty::Slice { mutable: n, elem: y }) => {
            m == n && is_same(x, y)
        }
        (Ty::ConstSlice(x), Ty::ConstSlice(y))
        | (Ty::Optional(x), Ty::Optional(y))
        | (Ty::Fallible(x), Ty::Fallible(y))
        | (Ty::Range(x), Ty::Range(y)) => is_same(x, y),
        (Ty::Array { len: m, elem: x }, Ty::Array { len: n, elem: y }) => m == n && is_same(x, y),
        (Ty::Tuple(x), Ty::Tuple(y)) => all(x, y),
        (Ty::Named { sym: x, args: p }, Ty::Named { sym: y, args: q }) => x == y && all(p, q),
        (Ty::Variant(x, i, p), Ty::Variant(y, j, q)) => x == y && i == j && all(p, q),
        (Ty::Param(x), Ty::Param(y)) => is_same_param(x, y),
        (Ty::Assoc(x), Ty::Assoc(y)) => {
            x.trait_sym == y.trait_sym
                && x.name == y.name
                && is_same(&x.on, &y.on)
                && all(&x.trait_args, &y.trait_args)
        }
        (Ty::Each(x), Ty::Each(y)) => is_same_param(&x.pack, &y.pack) && is_same(&x.ty, &y.ty),
        (
            Ty::Fn { params: p, ret: r, kills: k, main_thread: m, is_unsafe: u, view: v },
            Ty::Fn { params: q, ret: s, kills: l, main_thread: n, is_unsafe: w, view: x },
        ) => {
            v == x
                && m.0 == n.0
                && u.0 == w.0
                && is_same(r, s)
                && all(p, q)
                && are_same_clauses(k, l)
        }
        // The rest have nothing in them that `==` leaves out.
        _ => a == b,
    }
}

fn is_same_param(a: &Param, b: &Param) -> bool {
    let bounds = match (&a.bounds, &b.bounds) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    };
    a.id == b.id
        && a.name == b.name
        && a.view == b.view
        && a.pack == b.pack
        && a.reference == b.reference
        && bounds
}

/// Whether they are the same lists, or have nothing in them.
fn are_same_clauses(a: &FnKills, b: &FnKills) -> bool {
    fn one<T>(a: &Arc<[T]>, b: &Arc<[T]>) -> bool {
        Arc::ptr_eq(a, b) || (a.is_empty() && b.is_empty())
    }
    use FnKills as F;
    match (a, b) {
        (F::Unknown, F::Unknown) => true,
        (
            F::Known {
                names: a,
                results: b,
                paths: c,
                statics: d,
                sends: e,
                homes: f,
                lends: g,
                keys: h,
            },
            F::Known {
                names: i,
                results: j,
                paths: k,
                statics: l,
                sends: m,
                homes: n,
                lends: o,
                keys: p,
            },
        ) => {
            one(a, i)
                && one(b, j)
                && one(c, k)
                && one(d, l)
                && one(e, m)
                && one(f, n)
                && one(g, o)
                && one(h, p)
        }
        (F::Known { .. }, F::Unknown) | (F::Unknown, F::Known { .. }) => false,
    }
}

/// What two types that are the same have the same.
fn hash_type(t: &Ty, to: &mut Fast) {
    std::mem::discriminant(t).hash(to);
    let mut all = |of: &[Ty]| of.iter().for_each(|t| hash_type(t, to));
    match t {
        Ty::Ptr { mutable, inner: of }
        | Ty::OwnPtr { mutable, inner: of }
        | Ty::Ref { mutable, inner: of }
        | Ty::Slice { mutable, elem: of } => {
            to.write_u8(u8::from(*mutable));
            hash_type(of, to);
        }
        Ty::ConstSlice(of)
        | Ty::Optional(of)
        | Ty::Fallible(of)
        | Ty::Range(of)
        | Ty::Array { elem: of, .. } => hash_type(of, to),
        Ty::Tuple(parts) => all(parts),
        Ty::Fn { params, ret, .. } => {
            all(params);
            hash_type(ret, to);
        }
        Ty::Named { sym, args } => {
            all(args);
            sym.hash(to);
        }
        Ty::Variant(sym, index, args) => {
            all(args);
            sym.hash(to);
            to.write_usize(*index);
        }
        Ty::Param(p) => to.write_u32(p.id),
        Ty::Assoc(p) => {
            hash_type(&p.on, to);
            to.write(p.name.as_bytes());
        }
        Ty::Each(e) => hash_type(&e.ty, to),
        Ty::Int(n) => std::mem::discriminant(n).hash(to),
        Ty::Float(n) => std::mem::discriminant(n).hash(to),
        Ty::Error
        | Ty::Never
        | Ty::Void
        | Ty::Bool
        | Ty::Char
        | Ty::Str
        | Ty::ConstStr
        | Ty::CStr
        | Ty::ConstCStr
        | Ty::RawCStr
        | Ty::IntLit
        | Ty::FloatLit
        | Ty::Builtin(_)
        | Ty::SelfTy => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn function(kills: FnKills) -> Ty {
        Ty::Fn {
            params: Vec::new(),
            ret: Arc::new(Ty::Void),
            kills,
            main_thread: Default::default(),
            is_unsafe: Default::default(),
            view: false,
        }
    }

    /// What `==` says is one type may still say different things of ties, and is then two here.
    #[test]
    fn types_that_differ_in_their_clauses_are_two() {
        let known = Known::default();
        let (none, unknown) = (function(FnKills::none()), function(FnKills::Unknown));
        assert_eq!(none, unknown);
        assert_ne!(known.get(&none).id, known.get(&unknown).id);
        let list = |of: &Ty| Ty::Tuple(vec![Ty::Bool, of.clone()]);
        assert_ne!(known.get(&list(&none)).id, known.get(&list(&unknown)).id);
        assert_eq!(known.get(&list(&none)).id, known.get(&list(&none)).id);
    }

    /// Each body's `#for` numbers its fields' types from the same one on.
    #[test]
    fn field_types_with_other_bounds_are_two() {
        let known = Known::default();
        let field = |view| Ty::Param(Param::field(0, "f", view, Arc::from([])));
        assert_eq!(field(false), field(true));
        assert_ne!(known.get(&field(false)).id, known.get(&field(true)).id);
        let (one, other) = (field(false), field(false));
        // Their bounds are not the same list, so nothing says that they are the same.
        assert_ne!(known.get(&one).id, known.get(&other).id);
        assert_eq!(known.get(&one).id, known.get(&one).id);
    }
}
