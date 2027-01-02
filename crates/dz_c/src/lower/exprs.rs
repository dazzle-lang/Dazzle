//! Expressions, one by one.

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    /// Runs `e`, whose value nothing reads: `three()` in `three().len`, whose answer is in its type.
    /// What it makes is dropped as the statement ends, and nothing is written for a name or a part
    /// of one.
    fn run(&mut self, e: ExprId) {
        match self.body.expr(e).kind {
            ExprKind::Local(_)
            | ExprKind::Const(_)
            | ExprKind::Static(_)
            | ExprKind::AssocConst { .. }
            | ExprKind::Int(_) => {}
            ExprKind::Field { base, .. }
            | ExprKind::TupleIndex { base, .. }
            | ExprKind::Deref(base)
            | ExprKind::Ref { place: base, .. } => self.run(base),
            // In the array whatever it is, as the checker saw.
            ExprKind::Index { base, index }
                if matches!(self.body.expr(index).kind, ExprKind::Int(_))
                    && matches!(self.ty(base).peeled_refs(), Ty::Array { .. }) =>
            {
                self.run(base)
            }
            _ => {
                let v = self.expr(e);
                if self.g.drop_glue(self.ty(e)).is_some() {
                    self.unowned(e, v);
                } else {
                    self.push(Stmt::Expr(Expr::cast("void", v)));
                }
            }
        }
    }

    /// The value of `e`. One that never gives any, `panic!()` or `return` where a value is wanted,
    /// is evaluated here, and what the statement does after it is not written: what would take the
    /// value never runs (T-1496).
    pub(super) fn expr(&mut self, e: ExprId) -> Expr {
        if self.unreached() {
            return Expr::raw("0");
        }
        let v = self.expr_or_none(e);
        if !matches!(self.ty(e), Ty::Never) {
            return v;
        }
        if !v.is_simple() {
            self.push(Stmt::Expr(v));
        }
        self.push(Stmt::Unreached);
        Expr::raw("0")
    }

    /// [`Self::expr`], where nothing takes the value and one that never comes ends nothing.
    pub(super) fn expr_or_none(&mut self, e: ExprId) -> Expr {
        let outer = std::mem::replace(&mut self.at, self.body.expr(e).span);
        let v = self.expr_here(e);
        self.at = outer;
        v
    }

    fn expr_here(&mut self, e: ExprId) -> Expr {
        // `x.clone()` is `x` marked as copied (spec §6.3): its copy, made from where it is.
        if self.body.is_clone(e) {
            let ty = self.ty(e).clone();
            // A copy the compiler placed is built where it was placed (T-0140).
            let placed = self.placed(e).is_some();
            if let Some(glue) = self.g.placed_copy_glue(&ty).filter(|_| placed) {
                let v = self.expr_value(e);
                let p = self.unowned(e, v);
                let at = self.call_placement(e);
                let p = self.copied_from(e, p);
                return Expr::call(glue, vec![p, at]);
            }
            if let Some(glue) = self.g.copy_glue(&ty) {
                let v = self.expr_value(e);
                let p = self.unowned(e, v);
                let p = self.copied_from(e, p);
                return Expr::call(glue, vec![p]);
            }
        }
        self.expr_value(e)
    }

    /// The address of `p`, the value of `e`, for the function that copies it, which takes a
    /// plain pointer: a place behind a `^T` is `const` to C.
    fn copied_from(&mut self, e: ExprId, p: Expr) -> Expr {
        if !self.through_read_only(e) {
            return p.addr();
        }
        let c = self.g.c_ty(self.ty(e));
        Expr::cast(format!("{c}*"), p.addr())
    }

    /// Holds the temporary `place` is a part of, `make()` for `&make().name` or
    /// `make()[0..2]`, to the end of the block, as `&make()` is: the ownership checks take a
    /// view of one to live that long (`dz_check::storage::temporary_root`, T-0769). `whole`
    /// where the view is of all of it too.
    pub(super) fn hold_root(&mut self, place: ExprId, whole: bool) {
        let root = storage::temporary_root(self.g.hir, self.g.table, self.body, place);
        let Some(root) = root.filter(|r| whole || *r != place) else { return };
        self.held_roots.remove(&root);
        let v = self.expr(root);
        // A constant array may be held already, where it is named.
        let named =
            matches!(self.body.expr(root).kind, ExprKind::Const(_) | ExprKind::AssocConst { .. });
        let at = if named && is_lvalue(&v) { v } else { self.held(root, v).deref() };
        self.held_roots.insert(root, at);
    }

    /// `v`, the constant `e` names. An array computed where it is used is held to the end of
    /// the block, which is how long the ownership checks take a slice of it to live (T-0769).
    /// One that owns memory is held only where a slice is made of it: read by value it is the
    /// reader's, to drop.
    fn held_constant(&mut self, e: ExprId, v: Expr) -> Expr {
        let ty = self.ty(e).clone();
        if !matches!(ty, Ty::Array { .. })
            || is_lvalue(&v)
            || (self.g.drop_glue(&ty).is_some() && !self.arrays_viewed.contains(&e))
        {
            return v;
        }
        self.held(e, v).deref()
    }

    /// The value of the imported integer constant `e` is, or is the negative of.
    fn foreign_int(&self, e: ExprId) -> Option<i128> {
        match self.body.expr(e).kind {
            ExprKind::Const(sym) => self.g.table.foreign_ints.get(&sym).copied(),
            ExprKind::Unary { op: UnaryOp::Neg, operand } => self.foreign_int(operand).map(|v| -v),
            _ => None,
        }
    }

    /// The value of imported integer constant `sym`, where an `i32` does not hold it.
    fn wide_foreign_int(&self, sym: SymbolId) -> Option<i128> {
        let v = *self.g.table.foreign_ints.get(&sym)?;
        (v < i128::from(i32::MIN) || v > i128::from(i32::MAX)).then_some(v)
    }

    fn expr_value(&mut self, e: ExprId) -> Expr {
        if let Some(at) = self.held_roots.get(&e) {
            return at.clone();
        }
        let ex = self.body.expr(e);
        let ty = ex.ty.clone();
        match &ex.kind {
            ExprKind::Error => self.unsupported("an expression the checker refused"),
            ExprKind::Fields { .. } | ExprKind::FieldIndex(_) | ExprKind::FieldName(_) => {
                self.unsupported("a `#for` no instance wrote out")
            }
            ExprKind::Closure { index, env } => self.closure(*index, env),
            ExprKind::Int(v) => int_literal(*v, &ty),
            ExprKind::Float(v) => float_literal(*v, &ty),
            ExprKind::Bool(b) => Expr::raw(if *b { "true" } else { "false" }),
            ExprKind::Char(c) => Expr::raw(format!("{}u", *c as u32)),
            ExprKind::Str(s) => {
                if matches!(ty, Ty::CStr | Ty::ConstCStr | Ty::RawCStr) {
                    let n = self.g.string_literal(s);
                    return Expr::raw(n);
                }
                let n = self.g.string_literal(s);
                Expr::raw(format!("dz_str_of({n}, {})", s.len()))
            }
            ExprKind::Null => self.g.null_of(&ty),
            ExprKind::NoneOpt => {
                let c = self.g.c_ty(&ty);
                Expr::call(format!("dz_none__{c}"), vec![])
            }
            ExprKind::Local(l) if self.self_ptr == Some(*l) => Expr::raw("self").deref(),
            ExprKind::Local(l) => match self.names[l.index()].strip_prefix(DEREF) {
                Some(p) => Expr::raw(p).deref(),
                None => Expr::raw(self.names[l.index()].clone()),
            },
            ExprKind::Const(sym) => {
                let sym = *sym;
                // A C++ header's constant, which no C header names: its value (T-0352).
                if let Some(v) = self.g.wrapped_const(sym) {
                    let c = self.g.c_ty(&ty);
                    return Expr::Cast(c, Box::new(Expr::raw(v)));
                }
                // A C header's integer past an `i32` is written as its value: `-1u` by name is a
                // warning of MSVC's, and an enumerator past an `int` is one to it (T-0949).
                if let (Some(v), Ty::Int(_) | Ty::Float(_)) = (self.wide_foreign_int(sym), &ty) {
                    return int_literal(v, &ty);
                }
                // A C header's constant, an enumerator or a macro: its own name (spec §15.2).
                if self.g.ws.module(self.g.res.symbol(sym).module).foreign.is_some() {
                    if let Some(path) = self.g.res.cpp_path(sym) {
                        if !path.trim_start_matches("::").contains("::") {
                            let v = Expr::raw(path.trim_start_matches("::").to_owned());
                            // A number is a value, not a place: cast, `&` takes a temporary.
                            // A struct macro is a compound literal, which is a place in C.
                            // A pointer or function pointer is cast to Dazzle's spelling of
                            // it, as the C++ output's is: a loader's `#define
                            // glGetShaderInfoLog glad_glGetShaderInfoLog` takes a `GLchar *`
                            // that Dazzle passes as `int8_t *`, which `-Wall` calls a
                            // difference in signedness. The two are the same on every ABI
                            // Dazzle targets (spec §15.2).
                            if matches!(
                                ty,
                                Ty::Int(_)
                                    | Ty::Float(_)
                                    | Ty::Bool
                                    | Ty::Char
                                    | Ty::Ptr { .. }
                                    | Ty::Fn { .. }
                            ) {
                                let c = self.g.c_ty(&ty);
                                return Expr::Cast(c, Box::new(v));
                            }
                            return v;
                        }
                    }
                }
                match self.g.const_fn(sym) {
                    Some((f, true)) => Expr::call(f, vec![]).deref(),
                    Some((f, false)) => self.held_constant(e, Expr::call(f, vec![])),
                    None => {
                        self.unsupported(format!("the constant {}", self.g.res.symbol(sym).name))
                    }
                }
            }
            ExprKind::Static(sym) => {
                let sym = *sym;
                // A header's global: C++ owns it, so the C reaches it where it is (T-0364).
                if self.g.ws.module(self.g.res.symbol(sym).module).foreign.is_some() {
                    let c = self.g.c_ty(&ty);
                    return match self.g.foreign_static(sym) {
                        Some(at) => Expr::Cast(format!("{c}*"), Box::new(at)).deref(),
                        None => self.unsupported(format!(
                            "the global variable `{}`",
                            self.g.res.symbol(sym).name
                        )),
                    };
                }
                match self.g.static_place(sym, &ty) {
                    Some(global) if self.g.constant_statics.contains(&global) => Expr::raw(global),
                    // Reached through a pointer, or a call that gives one (`hot.rs`).
                    Some(name) if self.g.hot_places.contains_key(&name) => {
                        let (c, of_thread) = &self.g.hot_places[&name];
                        let at = format!("{name}__at");
                        if *of_thread {
                            Expr::Cast(format!("{c}*"), Box::new(Expr::call(at, vec![]))).deref()
                        } else {
                            Expr::raw(at).deref()
                        }
                    }
                    Some(get) => Expr::call(get, vec![]).deref(),
                    None => {
                        self.unsupported(format!("the static `{}`", self.g.res.symbol(sym).name))
                    }
                }
            }
            ExprKind::AssocConst { owner, name } => {
                let (owner, name) = (*owner, name.clone());
                let v = self.assoc_const(owner, &name, &ty);
                self.held_constant(e, v)
            }
            ExprKind::FnItem { sym, type_args } => {
                let (sym, args) = (*sym, type_args.clone());
                if self.g.c_differs(sym) {
                    return self.c_value(e, &ty, hir::Callee::Fn { sym, type_args: Vec::new() });
                }
                match self.g.fn_name(sym, &args) {
                    Some(f) => {
                        // A function with a pack parameter, as a value, takes the pack's
                        // elements as parameters of their own (spec §8.7); its C function
                        // takes them as one tuple, so the value is a wrapper that makes it.
                        let packed = self.g.fn_body(sym, &args).filter(|b| b.pack_param.is_some());
                        match (packed, ty.clone()) {
                            (Some(b), Ty::Fn { params, ret, .. }) => {
                                let flat = self.flat_wrapper(&f, &b, &params, &ret);
                                Expr::raw(self.g.hot_fn(flat.text(), &ty))
                            }
                            (None, Ty::Fn { params, ret, .. }) => {
                                let fails = matches!(
                                    self.g.table.get(sym),
                                    Some(ItemSig::Fn(s)) if s.fallible
                                );
                                let f = self.g.value_of_type(&f, fails, &params, &ret);
                                Expr::raw(self.g.hot_fn(f, &ty))
                            }
                            _ => Expr::raw(f),
                        }
                    }
                    None => self.unsupported("a function used as a value"),
                }
            }
            // `Counter::add` as a value: the method's own C function, which takes the receiver
            // as its first parameter, as the function type does (spec §8.1, T-0261).
            ExprKind::MethodItem { owner, owner_args, name, method_args } => {
                let (owner, oargs, name, margs) =
                    (*owner, owner_args.clone(), name.clone(), method_args.clone());
                // A C++ class's `static` function is called through its wrapper alone (T-1189).
                // One with a receiver is no value: only the others are named through the class.
                if self.g.wrapped(owner).is_some() {
                    let callee =
                        hir::Callee::Assoc { owner, type_args: oargs, name, method_args: margs };
                    return self.c_value(e, &ty, callee);
                }
                let f = if margs.is_empty() {
                    let member = BodyOwner::Method { owner, name: name.clone() };
                    self.g.member_name(owner, &oargs, &member, &names::method(&name))
                } else {
                    self.g.method_instance_name(owner, &oargs, &name, &margs)
                };
                let fails = self.g.table.with_bases(owner).into_iter().any(|s| {
                    self.g
                        .table
                        .methods_sig(s)
                        .and_then(|m| m.methods.get(&name))
                        .is_some_and(|m| m.fallible)
                });
                match (f, ty.clone()) {
                    (Some(f), Ty::Fn { params, ret, .. }) => {
                        let f = self.g.value_of_type(&f, fails, &params, &ret);
                        Expr::raw(self.g.hot_fn(f, &ty))
                    }
                    (Some(f), _) => Expr::raw(f),
                    (None, _) => self.unsupported("a method used as a value"),
                }
            }
            ExprKind::Field { .. } | ExprKind::Index { .. }
                if storage::without_address(self.g.table, self.body, e).is_some() =>
            {
                self.read_without_address(e)
            }
            ExprKind::Field { base, index } => {
                let (base, index) = (*base, *index);
                let member = self.field(base, index, false);
                // A `&mut &[]T` field read through a `&` is a `&&[]T` (spec §6.7), which in C is
                // the slice itself, where the field is a pointer to it (T-1139).
                match lends_view(&ty) && self.keeps_pointer(base, index) {
                    true => member.deref(),
                    false => member,
                }
            }
            ExprKind::TupleIndex { base, index } => {
                let (base, index) = (*base, *index);
                let bty = self.ty(base).clone();
                // As a field is: a part of a tuple nothing holds leaves the rest to be dropped.
                if matches!(bty, Ty::Ref { .. } | Ty::Ptr { .. }) {
                    self.expr(base).arrow(format!("v{index}"))
                } else {
                    self.place(base).field(format!("v{index}"))
                }
            }
            ExprKind::Index { base, index } => {
                let (base, index) = (*base, *index);
                self.index(e, base, index)
            }
            ExprKind::SliceRange { base, start, end } => {
                let (base, start, end) = (*base, *start, *end);
                self.slice_range(base, start, end, &ty)
            }
            ExprKind::Deref(inner) => {
                let inner = *inner;
                let it = self.ty(inner).clone();
                let v = self.expr(inner);
                match &it {
                    _ if lends_view(&it) => v,
                    // A reference to a reference is the reference (`c_ty`, T-0449): read
                    // through, it is what it refers to already.
                    _ if self.g.ref_to_ref(&it) => v,
                    _ => v.deref(),
                }
            }
            ExprKind::Ref { place, temporary, .. } => {
                let (place, temporary) = (*place, *temporary);
                let pty = self.ty(place).clone();
                // A slice and a string are views already: a `&` of one is the view. A `&mut` is
                // where it is kept.
                if is_view(&pty) && !matches!(ty, Ty::Ref { mutable: true, .. }) {
                    let v = self.expr(place);
                    let copied = self.formatted_copies.remove(&e) && is_lvalue(&v);
                    return if copied { self.hold(v, &pty) } else { v };
                }
                if lends_view(&ty) && is_view(pty.peeled_refs()) {
                    let v = self.expr(place);
                    return self.viewed(v, &pty);
                }
                // `&mut xs[i]` on a container: its `index_mut` lends the reference already, and
                // `&r` on a reference C holds as one pointer is that pointer. Not `&` of an
                // element that is a `&Named`: C holds a trait object by value, two words, so
                // its address is another C type, `Named__dyn*` (T-0689).
                if matches!(pty, Ty::Ref { .. })
                    && self.g.mangle(pty.peeled_refs()) == self.g.mangle(ty.peeled_refs())
                    && self.g.c_ty(&pty) == self.g.c_ty(&ty)
                {
                    return self.expr(place);
                }
                // `&list[i]` of a list of `&T` that may be changed: its `index_mut` gives where the
                // reference is kept, and a `&` of a reference is that reference (T-1340).
                if let (Ty::Ref { mutable: true, inner: kept }, Ty::Ref { inner: of, .. }) =
                    (&pty, &ty)
                {
                    let same = self.g.mangle(kept) == self.g.mangle(of);
                    if same && self.g.ref_to_ref(&ty) {
                        return self.expr(place).deref();
                    }
                }
                if temporary {
                    let v = self.place(place);
                    if self.formatted_copies.remove(&e) && is_lvalue(&v) {
                        return self.hold(v, &pty).addr();
                    }
                    // A format's argument too, `{}` of `p.value`, as below (T-1285).
                    if self.through_read_only(place) {
                        return Expr::Cast(self.g.c_ty(&ty), Box::new(v.addr()));
                    }
                    return v.addr();
                }
                self.hold_root(place, false);
                let v = self.expr(place);
                // Control flow's value is in a fresh local, which only looks like a place
                // (T-0389): it is held, as any other value is. So does a function named as a
                // value: `&double` refers to a value that holds it, not to its code.
                let function = matches!(
                    self.body.expr(place).kind,
                    ExprKind::FnItem { .. }
                        | ExprKind::MethodItem { .. }
                        | ExprKind::Closure { .. }
                );
                if is_lvalue(&v) && !function && !self.is_control(place) {
                    // `&p[0].value` through a `^T` is a `T const*` to C, which the
                    // reference's type is not.
                    if self.through_read_only(place) {
                        return Expr::Cast(self.g.c_ty(&ty), Box::new(v.addr()));
                    }
                    return v.addr();
                }
                self.held(place, v)
            }
            ExprKind::Unary { .. } | ExprKind::Binary { .. } | ExprKind::Cast { .. }
                if let Some(v) = self.folded_int(e) =>
            {
                int_literal(v, &ty)
            }
            ExprKind::Unary { op, operand } => {
                let (op, operand) = (*op, *operand);
                let v = self.expr(operand);
                match op {
                    UnaryOp::Not => Expr::Unary("!", Box::new(v)),
                    UnaryOp::BitNot => Expr::cast(self.g.c_ty(&ty), Expr::Unary("~", Box::new(v))),
                    UnaryOp::Neg => match &ty {
                        Ty::Int(i) if self.stops_at_overflow() => {
                            let where_ = self.location(self.body.expr(e).span).addr();
                            Expr::call(format!("dz_neg_{}", i.name()), vec![v, where_])
                        }
                        Ty::Int(i) if i.is_signed() => {
                            let u = unsigned_of(*i);
                            Expr::cast(
                                int_name(*i),
                                Expr::binary("-", Expr::raw(format!("({u})0")), Expr::cast(u, v)),
                            )
                        }
                        // C negates one narrower than `int` as an `int`, whose answer is below
                        // zero and not yet what wraps (T-1548).
                        Ty::Int(IntTy::U8 | IntTy::U16) => {
                            Expr::cast(self.g.c_ty(&ty), Expr::Unary("-", Box::new(v)))
                        }
                        _ => Expr::Unary("-", Box::new(v)),
                    },
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let (op, lhs, rhs) = (*op, *lhs, *rhs);
                self.binary(op, lhs, rhs, &ty)
            }
            ExprKind::Cast { operand, .. } => {
                let operand = *operand;
                let from = self.ty(operand).clone();
                // A header's constant cut to a narrower type is the value it makes, as a
                // literal is (`folded_int`): MSVC warns of a constant a cast cuts (C4310).
                if let (Some(v), Ty::Int(i)) = (self.foreign_int(operand), &ty) {
                    let bits = self.g.ws.target.pointer_bits();
                    if wrap_int(v, *i, bits) != v {
                        return int_literal(wrap_int(v, *i, bits), &ty);
                    }
                }
                // A trait object of a text or a slice: where it is kept, or a copy held to the
                // end of the block (spec §7.6, T-1377).
                if self.g.trait_object(&ty).is_some() {
                    let copied =
                        storage::object_of_a_copy(self.g.table, self.g.res, self.body, e).is_some();
                    let v = self.expr(operand);
                    let v = if lends_view(&from) && (copied || !is_lvalue(&v)) {
                        let text = from.peeled_refs().clone();
                        self.held_value(&text, v).deref()
                    } else {
                        v
                    };
                    return self.cast(v, &from, &ty);
                }
                // `&Vec3` as `&Vec2`, which it begins with: the same address as the base's
                // pointer, how `Vec2::eq(self, rhs)` reaches the base's implementation (spec
                // §7.3, T-0619).
                if let (Ty::Ref { inner: have, .. }, Ty::Ref { inner: want, .. }) = (&from, &ty) {
                    if matches!((&**have, &**want), (Ty::Named { .. }, Ty::Named { .. }))
                        && self.g.mangle(have) != self.g.mangle(want)
                    {
                        let v = self.expr(operand);
                        let c = format!("{}*", self.g.c_ty(want));
                        return Expr::Cast(c, Box::new(v));
                    }
                }
                let v = self.expr(operand);
                // `xs[i] as i32` on a container whose `Index` gives a reference: the value.
                let (mut v, mut from) = self.referred(v, from);
                // Of a container of references, what the one it holds refers to (T-1527).
                while matches!(from, Ty::Ref { .. }) && !matches!(ty, Ty::Ref { .. }) {
                    if self.g.trait_object(&from).is_some() || lends_view(&from) {
                        break;
                    }
                    (v, from) = self.referred(v, from);
                }
                self.cast(v, &from, &ty)
            }
            ExprKind::Range { start, end, inclusive } => {
                let (start, end, inclusive) = (*start, *end, *inclusive);
                let c = self.g.c_ty(&ty);
                let s = start.map_or(Expr::raw("0"), |s| self.expr(s));
                let e = end.map_or(Expr::raw("0"), |e| self.expr(e));
                let inclusive = Expr::raw(if inclusive { "1" } else { "0" });
                Expr::Compound(c, vec![s, e, inclusive])
            }
            ExprKind::StructLit { ty: sym, fields } => {
                let (sym, fields) = (*sym, fields.clone());
                self.struct_lit(sym, &fields, &ty, Some(e))
            }
            ExprKind::Tuple(parts) => {
                let parts = parts.clone();
                let c = self.g.c_ty(&ty);
                let vals = self.args_in_order(&parts);
                let vals = self.settle_typed(&parts, vals);
                let part_tys = self.flat_tys(&parts);
                let vals = match &ty {
                    Ty::Tuple(tys) if tys.len() == vals.len() && tys.len() == part_tys.len() => {
                        let each = vals.into_iter().zip(&part_tys).zip(tys);
                        each.map(|((v, from), to)| self.coerce(v, from, to)).collect()
                    }
                    _ => vals,
                };
                Expr::Compound(c, vals)
            }
            ExprKind::ArrayLit(parts) => {
                let parts = parts.clone();
                let c = self.g.c_ty(&ty);
                let vals = self.args_in_order(&parts);
                let vals = self.settle_typed(&parts, vals);
                // Each element as the element type: `[&log, &loud]` of `^Writer` is two
                // trait objects, not two pointers. A pack's copies are elements of their own,
                // each of its own type: the `Expanded` node's is not theirs.
                let part_tys = self.flat_tys(&parts);
                let vals: Vec<Expr> = match &ty {
                    Ty::Array { elem, .. } | Ty::Slice { elem, .. } | Ty::ConstSlice(elem)
                        if vals.len() == part_tys.len() =>
                    {
                        let et = (**elem).clone();
                        let mut out = Vec::with_capacity(vals.len());
                        for (v, pt) in vals.into_iter().zip(&part_tys) {
                            out.push(self.coerce(v, pt, &et));
                        }
                        out
                    }
                    _ => vals,
                };
                // Typed as a slice, a variadic call's arguments: an array of its own, viewed;
                // none is no array, since C has none of length zero.
                if let Ty::Slice { elem, .. } | Ty::ConstSlice(elem) = &ty {
                    if vals.is_empty() {
                        return Expr::Compound(c, vec![Expr::raw("NULL"), Expr::raw("0")]);
                    }
                    let ec = self.g.c_ty(elem);
                    let a = self.fresh("va");
                    let n = vals.len();
                    self.push(Stmt::Decl {
                        ty: ec,
                        name: format!("{a}[{n}]"),
                        init: Some(Expr::Braces(vals)),
                    });
                    // The arguments are the call's, which views them: dropped as the
                    // statement ends, the last first, as an array is.
                    if let Some(glue) = self.g.drop_glue(elem) {
                        for i in 0..n {
                            self.stmt_drops.push((Expr::raw(format!("&{a}[{i}]")), glue.clone()));
                        }
                    }
                    return Expr::Compound(c, vec![Expr::raw(a), Expr::raw(format!("{n}"))]);
                }
                Expr::Compound(c, vec![Expr::Braces(vals)])
            }
            ExprKind::EnumVariant { owner, index } => {
                let (owner, index) = (*owner, *index);
                self.g.enum_value(owner, index)
            }
            ExprKind::UnionVariant { owner, index, payload, whole } => {
                let (owner, index, payload, whole) = (*owner, *index, payload.clone(), *whole);
                self.union_lit(owner, index, &payload, whole, &ty)
            }
            ExprKind::Call { callee, args } => {
                let (callee, args) = (callee.clone(), args.clone());
                // The call's own span, for a `#location` default it leaves out (spec §7.2).
                let span = self.body.expr(e).span;
                let outer = self.call_span.replace(span);
                let outer_call = self.call_expr.replace(e);
                let v = self.call(e, &callee, &args, &ty);
                self.call_span = outer;
                self.call_expr = outer_call;
                // Clearing a field its owner keeps an arena for resets the arena, after the
                // elements are dropped: nothing else in it is alive (T-0120).
                match &callee {
                    // The container's own: a trait's `clear`, `Wipe::clear(&mut items)`, does
                    // what its implementation says (T-1371).
                    hir::Callee::Method { recv, owner, name, .. }
                        if name == "clear"
                            && args.is_empty()
                            && self.g.res.symbol(*owner).kind != SymbolKind::Trait =>
                    {
                        match self.arena_cleared(*recv) {
                            // `clear` returns nothing: it is a statement of its own.
                            Some(r) => {
                                self.push(Stmt::Expr(v));
                                r
                            }
                            None => v,
                        }
                    }
                    _ => v,
                }
            }
            ExprKind::Move(inner) => {
                let inner = *inner;
                let ity = self.ty(inner).clone();
                if self.g.drop_glue(&ity).is_none() {
                    return self.expr(inner);
                }
                if let Some((root, path)) = self.body.part_of_temporary(inner) {
                    return self.take_part(root, inner, &path);
                }
                let p = self.expr(inner);
                if !is_lvalue(&p) {
                    return p;
                }
                // A move takes the value and leaves the place reset (spec §6.4), and no
                // longer there to be dropped (spec §6.5).
                let t = self.temp_of(&ity, p.clone());
                let c = self.g.c_ty(&ity);
                self.reset(p, &ity, &c);
                self.clear_moved_flag(inner);
                t
            }
            ExprKind::Block(_)
            | ExprKind::If { .. }
            | ExprKind::IfLet { .. }
            | ExprKind::Switch { .. }
            | ExprKind::Or { .. }
            | ExprKind::Formatted { .. } => {
                if matches!(ty, Ty::Void | Ty::Never) {
                    self.value_into(e, Dest::None);
                    return Expr::raw("0");
                }
                let c = self.g.c_ty(&ty);
                let name = self.fresh("t");
                self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
                self.made_into(e, Dest::Var(name.clone(), ty.clone()));
                Expr::raw(name)
            }
            // `or` or `if let` on a `Nullable` handle: the guard is a local of the current
            // scope, so it lives until that scope ends, past whatever reads the pointer
            // (spec §14.5).
            ExprKind::Guarded { guard, init, value } => {
                let (guard, init, value) = (*guard, *init, *value);
                let gty = self.body.local(guard).ty.clone();
                let c = self.g.c_ty(&gty);
                let name = self.names[guard.index()].clone();
                // Nothing in the block kills the handle: the guard is the handle itself,
                // reached through a pointer, and no count changes, as in the C++ output.
                // An atomic count up and down for each element was most of `parallel_rc`.
                if self.unguarded.contains(&e) {
                    if let ExprKind::Call { callee: dz_hir::Callee::Method { recv, .. }, .. } =
                        &self.body.expr(init).kind
                    {
                        let p = self.pointer_to(*recv);
                        self.push(Stmt::Decl {
                            ty: format!("{c}*"),
                            name: name.clone(),
                            init: Some(p),
                        });
                        self.names[guard.index()] = format!("{DEREF}{name}");
                        return self.expr(value);
                    }
                }
                let v = self.expr(init);
                // A `while`'s condition, or the right of an `&&` or an `or`: what is declared
                // there is gone before the block that drops it ends (T-1396).
                let around = self.scopes.iter().rposition(|s| s.lp.is_none()).unwrap_or(0);
                if self.scopes.get(around).is_some_and(|s| s.at < self.out.len()) {
                    self.names[guard.index()] = self.built_there(&gty, v, "guard", around);
                    return self.expr(value);
                }
                self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(v) });
                if let Some(glue) = self.g.drop_glue(&gty) {
                    self.drop_local(guard, Expr::raw(name).addr(), glue);
                }
                self.expr(value)
            }
            ExprKind::Return(v) => {
                let v = *v;
                self.return_value(v);
                Expr::raw("0")
            }
            ExprKind::Break(label) => {
                let label = *label;
                self.jump(label, true);
                Expr::raw("0")
            }
            ExprKind::Continue(label) => {
                let label = *label;
                self.jump(label, false);
                Expr::raw("0")
            }
            ExprKind::Len(inner) => {
                let inner = *inner;
                let it = self.ty(inner).clone();
                match it.peeled_refs() {
                    // Known from the type, and what is asked runs all the same (T-1397).
                    Ty::Array { len, .. } => {
                        self.run(inner);
                        Expr::raw(format!("{len}"))
                    }
                    // Asked only by a `parallel for … into` of the range it goes over.
                    Ty::Range(_) => {
                        let v = self.expr(inner);
                        let v = if matches!(it, Ty::Ref { .. }) { v.deref() } else { v };
                        let r = self.temp_of(it.peeled_refs(), v).text();
                        Expr::raw(super::parallel::range_passes(&r))
                    }
                    _ => {
                        let v = self.expr(inner);
                        self.viewed(v, &it).field("len")
                    }
                }
            }
            ExprKind::DataPtr(inner) => {
                let inner = *inner;
                let it = self.ty(inner).clone();
                let v = self.expr(inner);
                match it.peeled_refs() {
                    Ty::Array { .. } => {
                        if matches!(it, Ty::Ref { .. }) {
                            v.arrow("v")
                        } else {
                            v.field("v")
                        }
                    }
                    _ => self.viewed(v, &it).field("ptr"),
                }
            }
            ExprKind::TypeQuery { ty: t, query } => {
                let (t, query) = (t.clone(), *query);
                self.type_query(&t, query)
            }
            ExprKind::Reflect { ty: reflected, open } => {
                let (reflected, open) = (reflected.clone(), *open);
                self.g.reflect.readers.insert(self.fn_c_name.clone());
                self.g.reflect_expr(&reflected, open)
            }
            ExprKind::Builtin { name, args } => {
                let (name, args) = (name.clone(), args.clone());
                self.builtin(&name, &args, ex.span)
            }
            ExprKind::Intrinsic { name, .. } => {
                let name = name.clone();
                match name.as_str() {
                    "location" => self.location(ex.span).addr(),
                    // Where this body's own value goes: the placement its caller passed, or
                    // the heap where it takes none, and with regions off (spec §14.6).
                    "placement" => {
                        if self.g.takes_result(&self.body.owner) {
                            return Expr::raw(RESULT_PLACEMENT);
                        }
                        self.heap_placement()
                    }
                    "line" | "column" => {
                        let (line, col) = self.line_column(ex.span);
                        Expr::raw(format!("{}u", if name == "line" { line } else { col }))
                    }
                    "file" => {
                        let f = self.location_file.clone();
                        self.str_value(&f)
                    }
                    "function" => {
                        let f = self.function_name();
                        self.str_value(&f)
                    }
                    "module" => {
                        let m = self.g.res.module_of_file(self.body.file).unwrap_or(self.g.ws.root);
                        let m = self.g.ws.module(m).name.clone();
                        self.str_value(&m)
                    }
                    // The text of the argument as written (spec §12.7).
                    "expr_text" => {
                        let text = match &ex.kind {
                            ExprKind::Intrinsic { args, .. } => args.first().and_then(|a| {
                                let span = self.body.expr(*a).span;
                                let f = self.g.map.try_get(self.body.file)?;
                                f.text()
                                    .get(span.start as usize..span.end as usize)
                                    .map(str::to_owned)
                            }),
                            _ => None,
                        };
                        self.str_value(&text.unwrap_or_default())
                    }
                    // A file's bytes, read by the driver, in a static array (spec §12.7).
                    "load" | "load_bytes" => {
                        let path = match &ex.kind {
                            ExprKind::Intrinsic { args, .. } => {
                                args.first().map(|a| self.body.expr(*a).span)
                            }
                            _ => None,
                        };
                        let Some(path) = path else {
                            return self.unsupported(format!("`#{name}` with no path"));
                        };
                        let bytes = self.g.loaded_bytes(self.body.file, path).to_vec();
                        let n = self.g.byte_literal(&bytes);
                        if name == "load" {
                            return Expr::raw(format!("dz_str_of({n}, {})", bytes.len()));
                        }
                        let c = self.g.c_ty(&ty);
                        Expr::raw(format!("(({c}){{ (uint8_t*){n}, {} }})", bytes.len()))
                    }
                    _ => self.unsupported(format!("`#{name}`")),
                }
            }
            ExprKind::DefaultArg(index) => {
                let index = *index;
                let Some(cd) = self.call_defaults.clone() else {
                    return self.unsupported("an argument left to its default outside a call");
                };
                let found = [cd.callee, cd.from_trait].into_iter().flatten().find_map(|(b, n)| {
                    let d = b.param_defaults.get(index).copied().flatten()?;
                    Some((b, d, n))
                });
                match found {
                    Some((b, d, n)) => self.default_arg(&b, d, &format!("{n}__default{index}")),
                    None => self.unsupported("an argument left to a default that is not there"),
                }
            }
            ExprKind::Defaults => self.defaults(e, &ty),
            // A pack's copies and a spread are lowered by the list they stand in
            // (`args_in_order`); here only where no list holds them (spec §8.7).
            ExprKind::Spread { .. }
            | ExprKind::SpreadRest { .. }
            | ExprKind::Expand { .. }
            | ExprKind::Expanded(_) => self.unsupported("a pack outside a list"),
        }
    }

    pub(super) fn location(&mut self, span: dz_span::Span) -> Expr {
        let (line, col) = self.line_column(span);
        let file = self.location_file.clone();
        let function = self.function_name();
        Expr::raw(self.g.location(&self.fn_c_name, &file, &function, line, col))
    }

    pub(super) fn line_column(&self, span: dz_span::Span) -> (u32, u32) {
        self.g.map.try_get(self.body.file).map_or((0, 0), |f| {
            let l = f.location(span.start as usize);
            (l.line, l.column)
        })
    }

    /// Text known when the program is built, as a `str`.
    pub(super) fn str_value(&mut self, text: &str) -> Expr {
        let n = self.g.string_literal(text);
        Expr::raw(format!("dz_str_of({n}, {})", text.len()))
    }

    /// The Dazzle function this body is, as `#function` and a `SourceLocation` name it:
    /// `main`, `Counter::bump`, `Counter::Counter`, `Counter::drop`.
    pub(super) fn function_name(&self) -> String {
        let name = |sym: SymbolId| self.g.res.symbol(sym).name.clone();
        match &self.body.owner {
            BodyOwner::Fn(sym) => name(*sym),
            BodyOwner::Method { owner, name: m } => format!("{}::{m}", name(*owner)),
            BodyOwner::Ctor { owner, .. } => format!("{0}::{0}", name(*owner)),
            BodyOwner::Drop(owner) => format!("{}::drop", name(*owner)),
            BodyOwner::Copy(owner) => format!("{}::copy", name(*owner)),
            BodyOwner::ImplMethod { imp, name: m } => {
                let t = self.g.table.impls()[*imp as usize].trait_ref.trait_sym;
                format!("{}::{m}", name(t))
            }
            _ => String::new(),
        }
    }
}
