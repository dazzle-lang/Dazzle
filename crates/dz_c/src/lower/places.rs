//! Fields, elements and slices.

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    /// A member with no address, or a place inside one, as C writes it: `p.xs[i]`, where a place
    /// with an address is `(*(arr3_u32*)(&p.xs)).v[i]`. A C compiler knows where such a member
    /// may be from its name alone, and takes a pointer to one to be aligned as its type is
    /// (spec §15.2, T-1184). `again` where the caller writes it twice.
    pub(super) fn without_address(&mut self, e: ExprId, again: bool) -> Expr {
        let mut held = Vec::new();
        if again || self.finds_with_code(e) {
            self.settle(e, &mut held);
        }
        let place = self.bare(e);
        for h in held {
            self.held_roots.remove(&h);
        }
        place
    }

    /// The value of a member with no address, as Dazzle's type.
    pub(super) fn read_without_address(&mut self, e: ExprId) -> Expr {
        let place = self.without_address(e, false);
        match self.c_spelled(e) {
            Some(_) => Expr::cast(self.g.c_ty(&self.ty(e).clone()), place),
            None => Expr::Read(Box::new(place)),
        }
    }

    /// The C type the header gives the member `e`, where Dazzle's is another, `char **`.
    pub(super) fn c_spelled(&self, e: ExprId) -> Option<String> {
        let ExprKind::Field { base, index } = self.body.expr(e).kind else { return None };
        let sym = self.ty(base).peeled().named()?;
        self.g.table.struct_sig(sym)?.fields.get(index)?.c_cast.clone()
    }

    /// Whether finding the place `e` runs anything but the reading of a name.
    fn finds_with_code(&self, e: ExprId) -> bool {
        match self.body.expr(e).kind {
            ExprKind::Field { base, .. } => self.finds_with_code(base),
            ExprKind::Index { base, index } => {
                !matches!(self.body.expr(index).kind, ExprKind::Int(_) | ExprKind::Local(_))
                    || self.finds_with_code(base)
            }
            _ => false,
        }
    }

    /// Works out once, in the order written, what the place `e` is found through: the address of
    /// the nearest struct around it that has one, and each index.
    fn settle(&mut self, e: ExprId, held: &mut Vec<ExprId>) {
        let (base, index) = match self.body.expr(e).kind {
            ExprKind::Field { base, .. } => (base, None),
            ExprKind::Index { base, index } => (base, Some(index)),
            _ => return,
        };
        if storage::without_address(self.g.table, self.body, base).is_some() {
            self.settle(base, held);
        } else {
            let bty = self.ty(base).clone();
            let at = if matches!(bty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
                // One that is a `mut` local may be given another before the place is read again.
                let v = self.expr(base);
                let fixed = |l: LocalId| !self.body.local(l).mutable;
                if v.is_simple() && kept_in(self.body, base).is_some_and(fixed) {
                    v
                } else {
                    self.hold(v, &bty)
                }
            } else {
                let v = self.place(base);
                if v.is_simple() {
                    v
                } else {
                    self.pointer_temp(&bty, v).deref()
                }
            };
            self.held_roots.insert(base, at);
            held.push(base);
        }
        if let Some(index) = index {
            if !matches!(self.body.expr(index).kind, ExprKind::Int(_)) {
                let ity = self.ty(index).clone();
                let i = self.expr(index);
                let i = self.temp_of(&ity, i);
                self.held_roots.insert(index, i);
                held.push(index);
            }
        }
    }

    fn bare(&mut self, e: ExprId) -> Expr {
        match self.body.expr(e).kind {
            ExprKind::Field { base, index } => {
                if storage::without_address(self.g.table, self.body, base).is_none() {
                    return self.field(base, index, true);
                }
                let b = self.bare(base);
                self.held_roots.insert(base, b);
                let place = self.field(base, index, true);
                self.held_roots.remove(&base);
                place
            }
            ExprKind::Index { base, index } => {
                let array = self.bare(base);
                // A C++ class's C struct is Dazzle's own, whose arrays are structs of one.
                let array = if self.header_has(base) { array } else { array.field("v") };
                let Ty::Array { len, .. } = *self.ty(base) else {
                    return self.unsupported("an element of a member with no address");
                };
                let i = self.expr(index);
                let at = self.location(self.body.expr(base).span).addr();
                let i = Expr::call("dz_index", vec![i, Expr::raw(format!("{len}")), at]);
                Expr::Index(Box::new(array), Box::new(i))
            }
            _ => self.place(e),
        }
    }

    /// Whether the array `e` is a member of a struct C reads from its own header, or in one.
    pub(super) fn header_has(&self, e: ExprId) -> bool {
        match self.body.expr(e).kind {
            ExprKind::Index { base, .. } => self.header_has(base),
            ExprKind::Field { base, .. } => {
                self.ty(base).peeled().named().is_some_and(|s| self.g.foreign_c_name(s).is_some())
            }
            _ => false,
        }
    }

    /// `bare` for a member as the C struct has it, whatever type Dazzle's is.
    pub(super) fn field(&mut self, base: ExprId, index: usize, bare: bool) -> Expr {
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
            if self.g.foreign_c_name(*sym).is_some() && !bare {
                if let Some(s) = self.g.table.struct_sig(*sym) {
                    let ft = self.g.table.field_types(*sym, args, &s.fields).get(index).cloned();
                    if let Some(ft @ Ty::Array { .. }) = ft {
                        let c = self.g.c_ty(&ft);
                        return Expr::Cast(format!("{c}*"), Box::new(member.addr())).deref();
                    }
                    // A pointer the header spells as another C type, `char **` for Dazzle's
                    // `^mut ^mut i8`, is read and written as Dazzle's, as a parameter is cast
                    // (spec §15.2): through its address, so it stays a place. So is a `const`
                    // member, whose address is a `const int *` where Dazzle's is an `int32_t*`
                    // nothing writes through: the checker refuses that (T-1190).
                    let mismatched =
                        s.fields.get(index).is_some_and(|f| f.c_cast.is_some() || f.read_only);
                    if let (true, Some(ft)) = (mismatched, ft) {
                        let c = self.g.c_ty(&ft);
                        return Expr::Cast(format!("{c}*"), Box::new(member.addr())).deref();
                    }
                }
            }
        }
        member
    }

    /// Whether field `index` of `base` is declared a `&mut` of a view, a pointer in C.
    pub(super) fn keeps_pointer(&self, base: ExprId, index: usize) -> bool {
        let Ty::Named { sym, args } = self.ty(base).peeled() else { return false };
        let Some(s) = self.g.table.struct_sig(*sym) else { return false };
        let declared = self.g.table.field_types(*sym, args, &s.fields).into_iter().nth(index);
        declared.is_some_and(|t| matches!(t, Ty::Ref { mutable: true, .. }) && !lends_view(&t))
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
        // A pointer is copied as a view is, `p[{ p = q; 0 }]`, where the index writes it (T-1395).
        let pointer = matches!(bty, Ty::Ptr { .. });
        let rewritten = |l: &mut Self| {
            names_place(l.body, base)
                && (view && l.may_be_written(&[ArgItem::Expr(base), ArgItem::Expr(index)], &bty)
                    || pointer && l.given_another(base, &Runs::expr(l.body, index)))
        };
        let b = if (lifted || i.has_call()) && (b.has_call() || (lifted && rewritten(self))) {
            let work: Vec<Stmt> = self.out.last_mut().unwrap().drain(before..).collect();
            let b = if !view && !pointer && is_lvalue(&b) {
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
        // What is cut is complete before the bounds run (spec §7.2): `v[{ v = w  1 }..]` cuts what
        // `v` was.
        let items: Vec<ArgItem> =
            [Some(base), start, end].into_iter().flatten().map(ArgItem::Expr).collect();
        let array = matches!(bty.peeled_refs(), Ty::Array { .. });
        let rewritten = !array && names_place(self.body, base) && self.may_be_written(&items, &bty);
        let b = if rewritten { self.hold(b, &bty) } else { b };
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
                // The end runs after it, and may write what it is read from (T-1395).
                let items: Vec<ArgItem> =
                    [Some(s), end].into_iter().flatten().map(ArgItem::Expr).collect();
                let written = !is_constant(&v) && self.may_be_written(&items, &usize_ty);
                if v.is_simple() && !written {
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
