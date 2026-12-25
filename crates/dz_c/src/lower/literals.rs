//! Struct and union literals.

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    /// A struct literal. `at`, the literal's own expression, is a placement site when a field
    /// it leaves out has a default that takes its struct's placement (T-0398): those defaults
    /// are built where the site is placed.
    pub(super) fn struct_lit(
        &mut self,
        sym: SymbolId,
        fields: &[Option<ExprId>],
        ty: &Ty,
        at: Option<ExprId>,
    ) -> Expr {
        let c = self.g.c_ty(ty);
        let args = match ty {
            Ty::Named { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let Some(sig) = self.g.table.struct_sig(sym) else {
            return self.unsupported("a literal of a type that is not a struct");
        };
        let names: Vec<String> = sig.fields.iter().map(field_name).collect();
        let field_tys = self.g.table.field_types(sym, &args, &sig.fields);
        // A C header's struct leaves the fields a literal does not name to C, which makes
        // them zero (spec §15.2).
        let foreign = self.g.foreign_c_name(sym).is_some() || self.g.wrapped(sym).is_some();
        let given: Vec<ExprId> = fields.iter().flatten().copied().collect();
        let left_out = |(i, f): (usize, &Option<ExprId>)| f.is_none().then_some(i);
        let after = !foreign
            && (fields.iter().enumerate().filter_map(left_out))
                .any(|i| !self.g.default_is_quiet(sym, &args, i))
            && !given.iter().all(|e| self.is_still(*e));
        let mut vals = self.as_written(&given, after).into_iter();
        let mut parts = Vec::new();
        // Where the defaults it leaves out are built, when the literal is a placed site: once,
        // before any of them.
        let placed = at.filter(|e| self.placed(*e).is_some());
        let place = match placed {
            Some(e) => {
                let p = self.call_placement(e);
                let p = if p.is_simple() { p } else { self.temp_of(&self.g.allocator_ptr(), p) };
                Some(p.text())
            }
            None => None,
        };
        // A C++ aggregate C++ does not make by zeroing it, one with a member's initialiser
        // (`int cap = 16;`), is value-initialised by its default constructor, `T()` as C++
        // writes `T{}`, and the fields the literal names are set over that (T-0375).
        let constructs = self.g.wrapped(sym).is_some()
            && matches!(self.g.wrapped_class(sym), Some(Some(l)) if l.constructs && !l.ctor_only);
        if let Some(make) = constructs.then(|| self.g.wrapper_default(sym)).flatten() {
            let mut sets = Vec::new();
            for (i, f) in fields.iter().enumerate() {
                let Some(e) = f else { continue };
                let v = vals.next().unwrap_or(Expr::raw("0"));
                let et = self.ty(*e).clone();
                sets.push((i, self.coerce(v, &et, &field_tys[i])));
            }
            let name = self.fresh("lit");
            self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
            let at = match at {
                Some(e) => self.location(self.body.expr(e).span).addr(),
                None => Expr::raw("NULL"),
            };
            self.push(Stmt::Expr(Expr::call(make, vec![Expr::raw(name.clone()).addr(), at])));
            for (i, v) in sets {
                // A class kept on the heap is a pointer to it: the field is at its offset.
                let place = match self.g.boxed_field(sym, i) {
                    None => Expr::raw(name.clone()).field(names[i].clone()),
                    Some(Some(off)) => {
                        let fc = self.g.c_ty(&field_tys[i]);
                        let obj = Expr::cast("char*", Expr::raw(name.clone()).field("dzw_obj"));
                        let at =
                            Expr::Binary("+", Box::new(obj), Box::new(Expr::raw(off.to_string())));
                        Expr::cast(format!("{fc}*"), at).deref()
                    }
                    Some(None) => {
                        return self.unsupported(format!(
                            "a literal setting the bit-field `{}` of a C++ class kept on the \
                             heap (T-0352)",
                            names[i]
                        ));
                    }
                };
                self.put_in(&field_tys[i], place, v);
            }
            return Expr::raw(name);
        }
        // A C union with a tag, or what holds one, is zeroed whole, and what the literal names is
        // set over that: C's `{ 0 }` zeroes a union's first member, and gcc 15 leaves the bytes
        // past it as they were, which a `switch` on the tag would read (spec §15.2, D-0237).
        if foreign && self.g.table.holds_tag(ty) {
            let mut sets = Vec::new();
            for (i, f) in fields.iter().enumerate() {
                let Some(e) = f else { continue };
                let v = vals.next().unwrap_or(Expr::raw("0"));
                let et = self.ty(*e).clone();
                let v = self.coerce(v, &et, &field_tys[i]);
                let v = if v.is_simple() { v } else { self.temp_of(&field_tys[i], v) };
                sets.push((i, v));
            }
            let made = self.g.default_value(ty);
            if sets.is_empty() {
                return made;
            }
            let name = self.fresh("lit");
            self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(made) });
            for (i, v) in sets {
                let member = Expr::raw(name.clone()).field(names[i].clone());
                if matches!(field_tys[i], Ty::Array { .. }) {
                    let size = Expr::raw(format!("sizeof {}", member.text()));
                    let from = vec![member.addr(), v.field("v"), size];
                    self.push(Stmt::Expr(Expr::call("memcpy", from)));
                } else {
                    self.put_in(&field_tys[i], member, v);
                }
            }
            return Expr::raw(name);
        }
        // A C header's array member is the C array itself, which Dazzle's array struct cannot
        // initialise: it is left out of the compound literal, so C zeroes it, and its value
        // is copied in after, out of the struct's `v` (spec §15.2, T-0744).
        let mut arrays = Vec::new();
        let mut defaults = match foreign {
            true => Vec::new(),
            false => fields
                .iter()
                .enumerate()
                .filter_map(left_out)
                .map(|i| {
                    let v = self.g.field_default_in(sym, &args, i, place.as_deref());
                    (v, field_tys[i].clone())
                })
                .collect(),
        };
        // C leaves a literal's initialisers in no order, so what runs in one is out of it.
        if after {
            defaults = self.defaults_held(defaults);
        }
        let mut defaults = defaults.into_iter().map(|(v, _)| v);
        for (i, f) in fields.iter().enumerate() {
            let v = match f {
                Some(e) => {
                    let v = vals.next().unwrap_or(Expr::raw("0"));
                    let et = self.ty(*e).clone();
                    self.coerce(v, &et, &field_tys[i])
                }
                None if foreign => continue,
                None => defaults.next().unwrap_or(Expr::raw("0")),
            };
            if foreign && matches!(field_tys[i], Ty::Array { .. }) {
                // In a local of its own when it is more than a name, before the literal, so
                // it is evaluated where it is written among the others.
                let v = if v.is_simple() { v } else { self.temp_of(&field_tys[i], v) };
                arrays.push((i, v));
                continue;
            }
            parts.push(Expr::init(format!(".{}", names[i]), v));
        }
        if self.g.is_poly(sym) {
            let table = self.g.poly_table(sym, &args);
            parts.push(Expr::init(".dz_vt", Expr::raw(table).addr()));
        }
        if let Some(table) = self.g.thin_table(sym) {
            parts.push(Expr::init(".dz_vt", Expr::raw(table).addr()));
        }
        if arrays.is_empty() {
            return Expr::Compound(c, parts);
        }
        let name = self.fresh("lit");
        self.push(Stmt::Decl {
            ty: c.clone(),
            name: name.clone(),
            init: Some(Expr::Compound(c, parts)),
        });
        for (i, v) in arrays {
            let member = Expr::raw(name.clone()).field(names[i].clone());
            let size = Expr::raw(format!("sizeof {}", member.text()));
            self.push(Stmt::Expr(Expr::call("memcpy", vec![member.addr(), v.field("v"), size])));
        }
        Expr::raw(name)
    }

    /// The values of a literal's fields, given in declaration order, evaluated in the order
    /// they are written (`Point{ y: say(1), x: say(2) }` says 1 first), and returned in
    /// declaration order. `defaults_follow` where a default left out runs code, which it does
    /// after them all: each is then complete before it (spec §7.3, T-1236).
    fn as_written(&mut self, given: &[ExprId], defaults_follow: bool) -> Vec<Expr> {
        let mut order: Vec<usize> = (0..given.len()).collect();
        order.sort_by_key(|&i| self.body.expr(given[i]).span.start);
        let written: Vec<ExprId> = order.iter().map(|&i| given[i]).collect();
        let vals = self.args_before(&written, defaults_follow);
        let vals = self.settle_typed(&written, vals);
        let mut out: Vec<Option<Expr>> = vec![None; given.len()];
        for (k, v) in order.into_iter().zip(vals) {
            out[k] = Some(v);
        }
        out.into_iter().map(|v| v.unwrap_or(Expr::raw("0"))).collect()
    }

    /// Whether `e`, a value written in a literal, is the same before a default left out runs as
    /// after it, and runs nothing itself: a constant, what a local of this body holds, or made
    /// of those. Such a literal is one C expression, whichever C computes first.
    fn is_still(&self, e: ExprId) -> bool {
        let body = self.body;
        let number = |t: &Ty| matches!(t, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char);
        fn args_of(t: &Ty) -> &[Ty] {
            match t {
                Ty::Named { args, .. } => args,
                _ => &[],
            }
        }
        let through =
            |e: ExprId| matches!(body.ty(e), Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. });
        match &body.expr(e).kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_)
            | ExprKind::Null
            | ExprKind::NoneOpt
            | ExprKind::FnItem { .. }
            | ExprKind::MethodItem { .. }
            | ExprKind::EnumVariant { .. } => true,
            ExprKind::Const(sym) => self.g.constant_is_quiet(&BodyOwner::Const(*sym)),
            ExprKind::AssocConst { owner, name } => {
                let of = BodyOwner::AssocConst { owner: *owner, name: name.clone() };
                self.g.constant_is_quiet(&of)
            }
            ExprKind::Local(l) => Some(*l) != self.self_ptr,
            ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } => {
                !through(*base) && self.is_still(*base)
            }
            ExprKind::Move(v) => self.is_still(*v),
            // An address, whatever is there.
            ExprKind::Ref { place, .. } => {
                let mut at = *place;
                loop {
                    match &body.expr(at).kind {
                        ExprKind::Local(_) | ExprKind::Static(_) | ExprKind::Const(_) => {
                            return true;
                        }
                        ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. }
                            if !through(*base) =>
                        {
                            at = *base;
                        }
                        ExprKind::Deref(p) => return self.is_still(*p),
                        _ => return false,
                    }
                }
            }
            ExprKind::Unary { operand, .. } | ExprKind::Cast { operand, .. } => {
                number(body.ty(*operand)) && self.is_still(*operand)
            }
            ExprKind::Binary { lhs, rhs, .. } => {
                number(body.ty(*lhs)) && self.is_still(*lhs) && self.is_still(*rhs)
            }
            ExprKind::Tuple(parts) | ExprKind::ArrayLit(parts) => {
                parts.iter().all(|p| self.is_still(*p))
            }
            ExprKind::StructLit { ty, fields } => fields.iter().enumerate().all(|(i, f)| match f {
                Some(v) => self.is_still(*v),
                None => self.g.default_is_quiet(*ty, args_of(body.ty(e)), i),
            }),
            ExprKind::UnionVariant { owner, index, payload, .. } => {
                payload.iter().enumerate().all(|(i, f)| match f {
                    Some(v) => self.is_still(*v),
                    None => {
                        let args = args_of(body.ty(e));
                        self.g.payload_default_is_quiet(*owner, args, *index, i)
                    }
                })
            }
            _ => false,
        }
    }

    /// The defaults a literal leaves out, in their order, each with its type: what one runs is
    /// complete before the next, and before the C literal they are put in.
    fn defaults_held(&mut self, defaults: Vec<(Expr, Ty)>) -> Vec<(Expr, Ty)> {
        let tys: Vec<Ty> = defaults.iter().map(|(_, t)| t.clone()).collect();
        self.defaults_in_order(defaults).into_iter().zip(tys).collect()
    }

    /// Values printed inside one C expression whose operands' order C leaves open (a
    /// compound literal): when more than one has effects, each is put in a local first, in
    /// order.
    pub(super) fn settle_typed(&mut self, ids: &[ExprId], vals: Vec<Expr>) -> Vec<Expr> {
        let effects = vals.iter().filter(|v| !v.is_simple()).count();
        if effects < 2 {
            return vals;
        }
        let tys = self.flat_tys(ids);
        let of: Vec<Option<ExprId>> = self.flat_items(ids).iter().map(item_expr).collect();
        tys.iter()
            .zip(of)
            .zip(vals)
            .map(|((t, e), v)| if v.is_simple() { v } else { self.settled(e, t, v) })
            .collect()
    }

    /// Whether `v`, the value of `e`, is an array a slice is made of, there already: the slice
    /// views it, so a temporary may hold only its address.
    pub(super) fn views_in_place(&self, e: Option<ExprId>, v: &Expr) -> bool {
        e.is_some_and(|e| self.arrays_sliced.contains(&e)) && is_lvalue(v)
    }

    /// `v`, the value of `e`, evaluated into a temporary: its address, where a slice views it.
    pub(super) fn settled(&mut self, e: Option<ExprId>, ty: &Ty, v: Expr) -> Expr {
        if self.views_in_place(e, &v) {
            self.pointer_temp(ty, v).deref()
        } else {
            self.temp_of(ty, v)
        }
    }

    /// `f(if wide { t.rows } else { ROW })` for a slice `f` takes: whichever array it is, where
    /// that is, when each outlives the branches. Any other is a value of its own. Only an
    /// argument may be one: the checker refuses it where a slice is kept.
    pub(super) fn sliced_branch(&mut self, e: ExprId) -> Option<Expr> {
        if !self.arrays_sliced.contains(&e)
            || !self.is_control(e)
            || !self.hands_on_places(e, self.body.expr(e).span)
        {
            return None;
        }
        let ty = self.ty(e).clone();
        let c = self.g.c_ty(&ty);
        let name = self.fresh("p");
        self.push(Stmt::Decl { ty: format!("{c}*"), name: name.clone(), init: None });
        let to = Ty::Ref { mutable: false, inner: ty.into() };
        self.value_into(e, Dest::Var(name.clone(), to));
        Some(Expr::raw(name).deref())
    }

    /// Whether every value `e` may be is a place that was there before `within`, the whole
    /// expression it is part of.
    fn hands_on_places(&self, e: ExprId, within: dz_span::Span) -> bool {
        let body = self.body;
        let tail = |b: BlockId| match body.block(b).stmts.last().map(|s| &body.stmt(*s).kind) {
            Some(StmtKind::Expr(e)) => self.hands_on_places(*e, within),
            _ => false,
        };
        match &body.expr(e).kind {
            ExprKind::Block(b) => tail(*b),
            ExprKind::If { then, else_branch: Some(other), .. } => tail(*then) && tail(*other),
            ExprKind::Switch { arms, default, .. } => {
                arms.iter().map(|a| a.body).chain(*default).all(tail)
            }
            ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } => {
                self.hands_on_places(*base, within)
            }
            ExprKind::Index { base, .. } if matches!(body.ty(*base), Ty::Array { .. }) => {
                self.hands_on_places(*base, within)
            }
            ExprKind::Local(l) => {
                let at = body.local(*l).span;
                at.start < within.start || at.start >= within.end
            }
            // One computed where it is named is held as a temporary (`held`).
            ExprKind::Const(_) | ExprKind::AssocConst { .. } => {
                storage::temporary_root(self.g.hir, self.g.table, body, e).is_none()
            }
            ExprKind::Static(_) | ExprKind::Deref(_) => true,
            _ => false,
        }
    }

    pub(super) fn union_lit(
        &mut self,
        owner: SymbolId,
        index: usize,
        payload: &[Option<ExprId>],
        whole: bool,
        ty: &Ty,
    ) -> Expr {
        let c = self.g.c_ty(ty);
        let args = match ty {
            Ty::Named { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let Some(ItemSig::Union { variants, .. }) = self.g.table.get(owner) else {
            return self.unsupported("a variant of a type that is not a union");
        };
        let Some(v) = variants.get(index) else { return self.unsupported("a union variant") };
        // A bare variant's payload is the fields of the struct it carries, built whole.
        // `Event::Sound(5)` and `Event::Sound(s)` give the struct itself (T-0041).
        if let Some(carried) = v.carries {
            let value = match payload {
                [Some(e)] if whole => self.as_written(&[*e], false).pop().unwrap_or(Expr::raw("0")),
                _ => self.struct_lit(carried, payload, &Ty::plain(carried), None),
            };
            return Expr::Compound(
                c,
                vec![
                    Expr::init(".tag", Expr::raw(index.to_string())),
                    Expr::init(format!(".u.v{index}"), value),
                ],
            );
        }
        let names: Vec<String> = v.fields.iter().map(field_name).collect();
        let v = v.clone();
        let field_tys = self.g.table.payload_types(owner, &args, &v);
        let given: Vec<ExprId> = payload.iter().flatten().copied().collect();
        let left_out = |(i, f): (usize, &Option<ExprId>)| f.is_none().then_some(i);
        let after = (payload.iter().enumerate().filter_map(left_out))
            .any(|i| !self.g.payload_default_is_quiet(owner, &args, index, i))
            && !given.iter().all(|e| self.is_still(*e));
        let mut vals = self.as_written(&given, after).into_iter();
        let mut defaults: Vec<(Expr, Ty)> = (payload.iter().enumerate().filter_map(left_out))
            .map(|i| (self.g.payload_default(owner, &args, index, i), field_tys[i].clone()))
            .collect();
        if after {
            defaults = self.defaults_held(defaults);
        }
        let mut defaults = defaults.into_iter().map(|(v, _)| v);
        let mut parts = vec![Expr::init(".tag", Expr::raw(index.to_string()))];
        for (i, f) in payload.iter().enumerate() {
            let v = match f {
                Some(e) => {
                    let v = vals.next().unwrap_or(Expr::raw("0"));
                    let et = self.ty(*e).clone();
                    match field_tys.get(i) {
                        Some(ft) => self.coerce(v, &et, ft),
                        None => v,
                    }
                }
                None => defaults.next().unwrap_or(Expr::raw("0")),
            };
            parts.push(Expr::init(format!(".u.v{index}.{}", names[i]), v));
        }
        Expr::Compound(c, parts)
    }
}
