//! An expression as the place it names, and a reference to one.

use dz_check::storage;
use dz_hir::ty::Ty;
use dz_hir::{Callee as HirCallee, ExprId, ExprKind, LocalId};

use super::lower::{Exit, Lower, Place};
use super::types::{self, is_pointer, is_view, lends_view};
use super::{Callee, Element, FieldTy, NameId, NameKind, Origin, Path, Step, Why};

impl Place {
    pub fn of(root: NameId) -> Place {
        Place { path: Path::of(root), memory: false }
    }

    pub fn then(self, step: Step) -> Place {
        Place { path: self.path.then(step), memory: false }
    }
}

impl Lower<'_> {
    /// Whether `e` names a place that is there without it, rather than makes a value.
    pub fn is_place(&self, e: ExprId) -> bool {
        match &self.body.expr(e).kind {
            ExprKind::Local(_)
            | ExprKind::Static(_)
            | ExprKind::Const(_)
            | ExprKind::AssocConst { .. }
            | ExprKind::Field { .. }
            | ExprKind::TupleIndex { .. }
            | ExprKind::Index { .. }
            | ExprKind::Deref(_) => true,
            ExprKind::Call { .. } => self.reads_through(e),
            _ => self.roots.contains_key(&e),
        }
    }

    /// The place `e` names, or a temporary of the statement's that holds its value.
    pub fn place(&mut self, e: ExprId) -> Place {
        if self.body.is_clone(e) && !self.plain(self.ty(e)) {
            return Place::of(self.value(e));
        }
        self.at(self.body.expr(e).span, Origin::Expr(e), |l| l.place_here(e))
    }

    /// [`Self::place`] of `e` itself, where it is one a `.clone()` copies.
    pub fn place_here(&mut self, e: ExprId) -> Place {
        if let Some(p) = self.roots.get(&e) {
            return p.clone();
        }
        let body = self.body;
        match &body.expr(e).kind {
            ExprKind::Local(l) => self.local_place(*l),
            ExprKind::Static(sym) => Place::of(self.static_name(*sym, self.ty(e))),
            ExprKind::Const(_) | ExprKind::AssocConst { .. } => self.constant(e),
            ExprKind::Field { base, index } => {
                let b = self.place(*base);
                let (b, t) = self.through(b, self.ty(*base));
                let Some(step) = types::field_step(self.table, &t, *index) else {
                    self.unknown("a field of a type that has none");
                    return b.then(Step::Unknown);
                };
                let kept = self.type_after(&t, &step);
                let p = b.then(step);
                // A `&mut []T` read through a `&` is a `&` of the slice, which is the slice
                // (T-1139): the field is a pointer to where it is kept.
                if lends_view(self.ty(e)) && !lends_view(&kept) && matches!(kept, Ty::Ref { .. }) {
                    return p.then(Step::Deref);
                }
                p
            }
            ExprKind::TupleIndex { base, index } => {
                let b = self.place(*base);
                let (b, _) = self.through(b, self.ty(*base));
                b.then(Step::Part(*index))
            }
            ExprKind::Index { base, index } => self.element(e, *base, *index),
            ExprKind::Deref(inner) => {
                let p = self.place(*inner);
                self.through_one(p, self.ty(*inner)).0
            }
            ExprKind::Call { callee, args } if self.reads_through(e) => {
                let (r, ty) = self.call_expr(e, callee, args, None);
                self.through_one(Place::of(r), &ty).0
            }
            _ => Place::of(self.uncopied(e, None)),
        }
    }

    /// `base[index]`.
    fn element(&mut self, e: ExprId, base: ExprId, index: ExprId) -> Place {
        let b = self.place(base);
        if let ExprKind::FieldIndex(_) = self.body.expr(index).kind {
            let (b, _) = self.through(b, self.ty(base));
            return b.then(Step::AnyField(FieldTy(self.ty(e).clone().into())));
        }
        let (b, t) = self.memory(b, self.ty(base));
        // A pointer is to the first of its elements.
        let (b, _) = if is_pointer(&t) { self.through_one(b, &t) } else { (b, t) };
        let at = match self.known_index(index) {
            Some(at) => {
                if let Element::Name { name, .. } = at {
                    self.out.names[name.index()].kept = true;
                }
                at
            }
            None => {
                let i = self.value(index);
                match self.out.names[i.index()].kind {
                    NameKind::Literal(Some(v)) => Element::Literal(v),
                    _ => {
                        self.used(i);
                        Element::Any
                    }
                }
            }
        };
        b.then(Step::Element(at))
    }

    /// `p`, a place of type `t`, through its references, and where what is there is a view, the
    /// memory that views.
    pub fn memory(&self, p: Place, t: &Ty) -> (Place, Ty) {
        let (mut p, mut t) = (p, t.clone());
        while matches!(t, Ty::Ref { .. }) {
            (p, t) = self.through_one(p, &t);
        }
        if is_view(&t) && !p.memory {
            p = Place { path: p.path.then(Step::Deref), memory: true };
        }
        (p, t)
    }

    /// The view `e` is, or refers to.
    pub fn view_value(&mut self, e: ExprId, want: Option<NameId>) -> NameId {
        let ty = self.ty(e);
        if is_view(ty) || lends_view(ty) {
            return self.value_to(e, want);
        }
        let p = self.place(e);
        let (mut p, mut t) = (p, ty.clone());
        while matches!(t, Ty::Ref { .. }) {
            (p, t) = self.through_one(p, &t);
        }
        self.read_place(p, &t, want, false)
    }

    // --- constants ---------------------------------------------------------------------

    /// A constant is a number, one object for the whole program, or computed where it is named,
    /// and then a temporary.
    fn constant(&mut self, e: ExprId) -> Place {
        let ty = self.ty(e).clone();
        let scalar = matches!(
            ty,
            Ty::Int(_)
                | Ty::Float(_)
                | Ty::Bool
                | Ty::Char
                | Ty::IntLit
                | Ty::FloatLit
                | Ty::Str
                | Ty::ConstStr
                | Ty::ConstSlice(_)
                | Ty::CStr
                | Ty::ConstCStr
                | Ty::RawCStr
                | Ty::Fn { .. }
        );
        let found = storage::constant_value(self.hir, self.body, e);
        let number = match found {
            Some((b, v)) => match b.expr(v).kind {
                ExprKind::Int(v) => Some(v),
                _ => None,
            },
            None => None,
        };
        if scalar {
            return Place::of(self.literal(&ty, number));
        }
        let object = match found {
            Some((b, _)) => storage::constant_object(self.hir, self.table, b),
            // A C header's: an object of the header's own.
            None => true,
        };
        if object {
            return Place::of(self.name(NameKind::Const(e), ty, self.at.0));
        }
        let array = matches!(ty, Ty::Array { .. });
        let viewed = array && storage::arrays_viewed(self.body, self.table).contains(&e);
        let to = self.bare(ty);
        self.call(Some(to), Callee::Constant(e), Vec::new(), Why::Constant);
        if viewed && self.out.names[to.index()].owns {
            self.hold_name(to);
        } else {
            self.ends_with_statement(to);
        }
        Place::of(to)
    }

    // --- references --------------------------------------------------------------------

    /// How many pointers a `t` is, once a view's `&` and a reference's are counted as what C
    /// has (`types.rs`).
    pub fn depth(&self, t: &Ty) -> usize {
        match t {
            Ty::Ref { .. } if lends_view(t) => 0,
            Ty::Ref { inner, .. } if types::ref_to_ref(self.table, t) => self.depth(inner),
            Ty::Ref { inner, .. } => 1 + self.depth(inner),
            _ => 0,
        }
    }

    /// `&place` or `&mut place`, the expression `e`.
    pub fn reference(
        &mut self,
        e: ExprId,
        mutable: bool,
        place: ExprId,
        temporary: bool,
        want: Option<NameId>,
    ) -> NameId {
        let (ty, of) = (self.ty(e), self.ty(place));
        if lends_view(ty) {
            return self.view_value(place, want);
        }
        if matches!(of, Ty::Ref { .. }) {
            let (have, wanted) = (self.depth(of), self.depth(ty));
            if have == wanted {
                return self.value_to(place, want);
            }
            if have > wanted {
                // `&list[i]` of a list of references that may be changed: its `index_mut` says
                // where the reference is kept, and that one is read (T-1340).
                let p = self.place(place);
                let (p, _) = self.through_one(p, of);
                return self.read_place(p, ty, want, false);
            }
        }
        if temporary {
            let p = self.place(place);
            return self.borrow(want, ty.clone(), p.path, mutable);
        }
        self.hold_root(place, false);
        let p = match self.is_place(place) && !self.body.is_clone(place) {
            true => self.place(place),
            false => Place::of(self.held(place)),
        };
        self.borrow(want, ty.clone(), p.path, mutable)
    }

    /// Holds the temporary `place` is a part of, `make()` for `&make().name`, to the end of the
    /// block; `whole` where the view is of all of it too.
    pub fn hold_root(&mut self, place: ExprId, whole: bool) {
        let root = storage::temporary_root(self.hir, self.table, self.body, place);
        let Some(root) = root.filter(|r| whole || *r != place) else { return };
        self.roots.remove(&root);
        let named =
            matches!(self.body.expr(root).kind, ExprKind::Const(_) | ExprKind::AssocConst { .. });
        // What reads through what it was given refers to that, which is held where it is.
        if self.reads_through(root) && !named {
            return;
        }
        let h = self.held(root);
        self.roots.insert(root, Place::of(h));
    }

    /// The value of `e`, which is no place, in a name that lives to the end of the block the
    /// statement is in.
    pub fn held(&mut self, e: ExprId) -> NameId {
        let ty = self.ty(e).clone();
        let h = self.name(NameKind::Temp, ty, self.at.0);
        let v = self.value_to(e, Some(h));
        self.store(h, v);
        self.hold_name(h);
        h
    }

    /// The text or the slice that `e` is a `&` of, in a name that lives as long.
    pub fn copy_of_a_view(&mut self, e: ExprId) -> NameId {
        let of = match self.ty(e).peeled() {
            t if is_view(t.peeled_refs()) => t.peeled_refs().clone(),
            t => t.clone(),
        };
        let h = self.name(NameKind::Temp, of.clone(), self.at.0);
        // Of a type parameter's value, its bits: whose it is drops it.
        self.out.names[h.index()].owns = false;
        let v = self.value_as(e, &of, Some(h));
        self.store(h, v);
        self.hold_name(h);
        h
    }

    fn hold_name(&mut self, h: NameId) {
        let at = self.stmt_scope.min(self.scopes.len().saturating_sub(1));
        if let Some(s) = self.scopes.get_mut(at) {
            s.exits.push(Exit::End(h));
        }
    }

    /// The local `guard`, with `init` in it.
    pub fn guard(&mut self, guard: LocalId, init: ExprId) -> NameId {
        let g = self.local(guard);
        let ty = self.name_ty(g).clone();
        let v = self.value_as(init, &ty, Some(g));
        self.store(g, v);
        g
    }

    /// Whether the call `e` gives a reference, and its type says what that refers to: `xs[i]` of
    /// a container is a call of `index`, and is the element.
    pub fn reads_through(&self, e: ExprId) -> bool {
        let ExprKind::Call { callee, args } = &self.body.expr(e).kind else { return false };
        if matches!(callee, HirCallee::Ctor { .. }) || matches!(self.ty(e), Ty::Ref { .. }) {
            return false;
        }
        let ret = self.result_ty(e, callee, args);
        matches!(ret, Ty::Ref { .. })
            && !lends_view(&ret)
            && !types::is_trait_object(self.table, &ret)
    }
}
