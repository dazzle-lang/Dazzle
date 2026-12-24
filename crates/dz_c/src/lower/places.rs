//! Fields, elements and slices.

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    pub(super) fn field(&mut self, base: ExprId, index: usize) -> Expr {
        let bty = self.ty(base).clone();
        let through = matches!(bty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. });
        // A field of a value nothing holds (`holder().name`) is read from a temporary that is
        // dropped whole as the statement ends, not copied out of it and the rest forgotten.
        let b = if through { self.expr(base) } else { self.place(base) };
        // A `&mut &T`, what indexing a `mut` list of references gives, is two pointers in C.
        let b = match &bty {
            Ty::Ref { mutable: true, inner }
                if matches!(**inner, Ty::Ref { .. })
                    && !lends_view(inner)
                    && self.g.trait_object(inner).is_none() =>
            {
                b.deref()
            }
            _ => b,
        };
        let name = match bty.peeled() {
            Ty::Named { sym, .. } => match self.g.table.struct_sig(*sym) {
                Some(s) => s.fields.get(index).map(field_name),
                None => None,
            },
            Ty::Variant(sym, vi, _) => match self.g.table.get(*sym) {
                Some(ItemSig::Union { variants, .. }) => {
                    variants.get(*vi).and_then(|v| v.fields.get(index)).map(field_name)
                }
                _ => None,
            },
            Ty::Builtin(_) => Some(builtin_field(&bty, index).to_owned()),
            _ => None,
        };
        let Some(name) = name else {
            return self.unsupported(format!("a field of {:?}", bty.peeled()));
        };
        if let Ty::Named { sym, args } = bty.peeled() {
            let class = self.g.res.symbol(*sym).name.clone();
            if !self.g.mirror_has(*sym, index) {
                return self.unsupported(format!(
                    "`{name}` of the C++ class {class}, which starts inside another of its \
                     fields, so a C struct has no place for it (T-0352)"
                ));
            }
            // A class kept on the heap is a pointer to it: the field is at its offset there.
            if let Some(at) = self.g.boxed_field(*sym, index) {
                let Some(off) = at else {
                    return self.unsupported(format!(
                        "the bit-field `{name}` of the C++ class {class}, which is kept on the \
                         heap (T-0352)"
                    ));
                };
                let ft = self.g.table.struct_sig(*sym).and_then(|s| {
                    self.g.table.field_types(*sym, args, &s.fields).get(index).cloned()
                });
                let Some(ft) = ft else {
                    return self.unsupported(format!("a field of {class}"));
                };
                let c = self.g.c_ty(&ft);
                let obj = if through { b.arrow("dzw_obj") } else { b.field("dzw_obj") };
                let at = Expr::Binary(
                    "+",
                    Box::new(Expr::cast("char*", obj)),
                    Box::new(Expr::raw(off.to_string())),
                );
                return Expr::cast(format!("{c}*"), at).deref();
            }
        }
        // A `SourceLocation` is its constant's address (`dz_loc`, T-0625).
        // Its fields are read-only (spec §12.7), and read as values: the constant is `const`,
        // so a field lent, `println!`'s `&here.line`, is a copy's address.
        if matches!(bty.peeled(), Ty::Builtin(dz_hir::ty::BuiltinTy::SourceLocation)) {
            let c =
                if matches!(name.as_str(), "line" | "column") { "uint32_t" } else { "const char*" };
            return Expr::cast(c, if through { b.deref() } else { b }.arrow(name));
        }
        let member = if through { b.arrow(name) } else { b.field(name) };
        // A C header's struct holds an array as C does, bare; the C output's `[N]T` is a
        // struct of one, laid out the same, so the member is read as one (spec §15.2).
        if let Ty::Named { sym, args } = bty.peeled() {
            if self.g.foreign_c_name(*sym).is_some() {
                if let Some(s) = self.g.table.struct_sig(*sym) {
                    let ft = self.g.table.field_types(*sym, args, &s.fields).get(index).cloned();
                    if let Some(ft @ Ty::Array { .. }) = ft {
                        let c = self.g.c_ty(&ft);
                        return Expr::Cast(format!("{c}*"), Box::new(member.addr())).deref();
                    }
                    // A pointer the header spells as another C type, `char **` for Dazzle's
                    // `^mut ^mut i8`, is read and written as Dazzle's, as a parameter is cast
                    // (spec §15.2): through its address, so it stays a place.
                    let mismatched = s.fields.get(index).is_some_and(|f| f.c_cast.is_some());
                    if let (true, Some(ft)) = (mismatched, ft) {
                        let c = self.g.c_ty(&ft);
                        return Expr::Cast(format!("{c}*"), Box::new(member.addr())).deref();
                    }
                }
            }
        }
        member
    }

    pub(super) fn index(&mut self, e: ExprId, base: ExprId, index: ExprId) -> Expr {
        let bty = self.ty(base).clone();
        let steps = self.body.steps_by_pointee(e, base);
        let b = self.expr(base);
        let before = self.out.last().map_or(0, Vec::len);
        let i = self.expr(index);
        // What is indexed is complete before the index runs (spec §7.2, T-0961): in a local,
        // or where it is a place that a call finds, as `xs[f()]` is in `xs[f()][g()]`, that
        // place's address.
        let lifted = self.out.last().map_or(0, Vec::len) > before;
        let view = is_view(bty.peeled_refs());
        let rewritten = |l: &mut Self| {
            view && names_place(l.body, base)
                && l.may_be_written(&[ArgItem::Expr(base), ArgItem::Expr(index)], &bty)
        };
        let b = if (lifted || i.has_call()) && (b.has_call() || (lifted && rewritten(self))) {
            let work: Vec<Stmt> = self.out.last_mut().unwrap().drain(before..).collect();
            let b = if !view && is_lvalue(&b) {
                self.pointer_temp(&bty, b).deref()
            } else {
                let t = self.hold(b, &bty);
                if let (false, Some(glue)) = (view, self.g.drop_glue(&bty)) {
                    self.stmt_drops.push((t.clone().addr(), glue));
                }
                t
            };
            self.out.last_mut().unwrap().extend(work);
            b
        } else {
            b
        };
        let span = self.body.expr(base).span;
        match bty.peeled_refs() {
            Ty::Array { len, .. } => {
                // An array a call returns is put in a temporary first: in C the array in a
                // returned struct lives only to the end of the full expression, so
                // `&SIGNS().v[0]`, a `const` array's element passed by reference to
                // `println!`, pointed at nothing by the next statement (`-Wdangling`).
                let arr = if matches!(bty, Ty::Ref { .. }) {
                    b.deref()
                } else if is_lvalue(&b) {
                    b
                } else {
                    let t = self.temp_of(&bty, b);
                    if let Some(glue) = self.g.drop_glue(&bty) {
                        self.stmt_drops.push((t.clone().addr(), glue));
                    }
                    t
                };
                let checked = Expr::call(
                    "dz_index",
                    vec![i, Expr::raw(format!("{len}")), self.location(span).addr()],
                );
                Expr::Index(Box::new(arr.field("v")), Box::new(checked))
            }
            Ty::Slice { .. } | Ty::ConstSlice(_) => {
                let b = self.viewed(b, &bty);
                let s = if b.is_simple() { b } else { self.temp_of(bty.peeled_refs(), b) };
                let checked = Expr::call(
                    "dz_index",
                    vec![i, s.clone().field("len"), self.location(span).addr()],
                );
                Expr::Index(Box::new(s.field("ptr")), Box::new(checked))
            }
            // A pointer to an array is indexed as the array is, through it; not the `^T` of a
            // generic body whose `T` is an array here, which is the `i`-th array (T-0787).
            Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. }
                if !steps && matches!(**inner, Ty::Array { .. }) =>
            {
                let Ty::Array { len, .. } = &**inner else { unreachable!() };
                let checked = Expr::call(
                    "dz_index",
                    vec![i, Expr::raw(format!("{len}")), self.location(span).addr()],
                );
                Expr::Index(Box::new(b.deref().field("v")), Box::new(checked))
            }
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => Expr::Index(Box::new(b), Box::new(i)),
            other => {
                let what = format!("indexing {other:?}");
                self.unsupported(what)
            }
        }
    }

    /// `xs[a..b]`: a view of part of an array, a slice, a string or, inside `unsafe`, what a
    /// pointer points at (spec §5.3), with its bounds checked.
    pub(super) fn slice_range(
        &mut self,
        base: ExprId,
        start: Option<ExprId>,
        end: Option<ExprId>,
        ty: &Ty,
    ) -> Expr {
        let bty = self.ty(base).clone();
        if matches!(bty, Ty::Array { .. }) {
            self.hold_root(base, true);
        }
        let b = self.expr(base);
        let usize_ty = Ty::Int(IntTy::Usize);
        let (data, len) = match bty.peeled_refs() {
            Ty::Array { len, .. } => {
                let arr = if matches!(bty, Ty::Ref { .. }) { b.deref() } else { b };
                let arr = if arr.is_simple() {
                    arr
                } else {
                    self.pointer_temp(bty.peeled_refs(), arr).deref()
                };
                (arr.field("v"), Some(Expr::raw(format!("{len}"))))
            }
            Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr => {
                let b = self.viewed(b, &bty);
                let s = if b.is_simple() { b } else { self.temp_of(bty.peeled_refs(), b) };
                (s.clone().field("ptr"), Some(s.field("len")))
            }
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => {
                // Read twice below, where the start is not known to be zero.
                let p = if b.is_simple() { b } else { self.temp_of(&bty, b) };
                (p, None)
            }
            other => {
                let what = format!("a slice of {other:?}");
                return self.unsupported(what);
            }
        };
        let s = match start {
            Some(s) => {
                let v = self.expr(s);
                if v.is_simple() {
                    v
                } else {
                    self.temp_of(&usize_ty, v)
                }
            }
            None => Expr::raw("0"),
        };
        let e = match (end, &len) {
            (Some(e), _) => {
                let v = self.expr(e);
                if v.is_simple() {
                    v
                } else {
                    self.temp_of(&usize_ty, v)
                }
            }
            (None, Some(l)) => l.clone(),
            (None, None) => return self.unsupported("a slice of a pointer with no end"),
        };
        if let Some(l) = len {
            let at = self.location(self.body.expr(base).span).addr();
            self.push(Stmt::Expr(Expr::call("dz_check_range", vec![s.clone(), e.clone(), l, at])));
        }
        let c = self.g.c_ty(ty);
        let ptr_c = match ty {
            Ty::Str | Ty::ConstStr => "const uint8_t*".to_owned(),
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => format!("{}*", self.g.c_ty(elem)),
            _ => "void*".to_owned(),
        };
        // An empty list's array, and an empty slice's pointer, may be null, and C leaves even
        // `NULL + 0` undefined (C11 6.5.6; T-0372). A start of zero adds nothing, and any
        // other adds only when it is not zero, which an optimising compiler folds back into
        // the addition, the two being equal wherever both are defined.
        let at = if matches!(&s, Expr::Raw(r) if r == "0") {
            data
        } else {
            Expr::Cond(
                Box::new(s.clone()),
                Box::new(Expr::binary("+", data.clone(), s.clone())),
                Box::new(data),
            )
        };
        let ptr = Expr::cast(ptr_c, at);
        Expr::Compound(c, vec![ptr, Expr::binary("-", e, s)])
    }
}
