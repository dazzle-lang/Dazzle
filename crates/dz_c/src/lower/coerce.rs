//! A value where another type is wanted, and what a primitive's traits do.

use super::*;

/// How many optionals a type is, one in the other: 2 of a `T??`.
fn optionals(t: &Ty) -> usize {
    match t {
        Ty::Optional(inner) => 1 + optionals(inner),
        _ => 0,
    }
}

impl<'g, 'a> Lower<'g, 'a> {
    /// A closure (spec §7.8): its body a C function of its own, written before this one, and
    /// its value that function with the address of an array of its captures' addresses.
    ///
    /// The value may outlive the block it is made in, as an `if`'s does its arm, and be called
    /// as long as what it captured lives. So the array is the function's, not a C local of that
    /// block, whose storage GCC gives to others once it ends (T-1214). Two values one closure
    /// makes in a loop share it, and hold the same: what differs between passes is a local of
    /// the pass, which no closure over it outlives (`dz_flow`'s `captures_of`).
    pub(super) fn closure(&mut self, index: usize, env: &[ExprId]) -> Expr {
        let parent: &'g Body = self.body;
        let body = &parent.closures[index];
        let name = self.lift(body);
        let code = Expr::cast("void (*)(void)", Expr::raw(name));
        let env = if env.is_empty() {
            Expr::raw("NULL")
        } else {
            let inner = self.out.len() > 1;
            let mut vals = Vec::new();
            for &e in env {
                let c = self.g.c_ty(self.ty(e));
                // A capture of a local that is itself a reference, `&centre` of a `&Actor`,
                // is a `&&Actor`, which C holds as the `Actor*` (`c_ty`, T-0449): the `&`
                // lowers to the reference, and the array holds it (T-0450).
                if !lends_view(self.ty(e)) {
                    let v = self.expr(e);
                    vals.push(Expr::cast("void*", v));
                } else if let Some(place) = self.captured_place(e) {
                    let place = self.expr(place);
                    vals.push(Expr::cast("void*", place.addr()));
                } else {
                    // One that is never given another view: the array holds the address of a
                    // copy, a local beside it (T-0450).
                    let v = self.expr(e);
                    let held = self.fresh("dz_held");
                    if inner {
                        self.envs.push(Stmt::Decl { ty: c, name: held.clone(), init: None });
                        let place = Expr::raw(held.clone());
                        self.push(Stmt::Assign { place, op: "=", value: v });
                    } else {
                        self.push(Stmt::Decl { ty: c, name: held.clone(), init: Some(v) });
                    }
                    vals.push(Expr::cast("void*", Expr::raw(format!("&{held}"))));
                }
            }
            let n = self.fresh("dz_env");
            let array = |vals: Vec<Expr>| {
                let array = Expr::Compound(format!("void*[{}]", vals.len()), vals);
                Stmt::Decl { ty: "void**".to_owned(), name: n.clone(), init: Some(array) }
            };
            if inner {
                self.envs.push(array(vec![Expr::raw("NULL"); vals.len()]));
                for (i, value) in vals.into_iter().enumerate() {
                    let place = Expr::raw(format!("{n}[{i}]"));
                    self.push(Stmt::Assign { place, op: "=", value });
                }
            } else {
                self.push(array(vals));
            }
            Expr::raw(n)
        };
        Expr::Compound("dz_view_fn".into(), vec![code, env])
    }

    /// Whether `if let &x` of an optional `held` binds a local of type `bt` to where the optional
    /// keeps what it holds. What it holds may be a reference, which the binding is then: a `&` of a
    /// reference is that reference, unless C has a pointer to it, to point it elsewhere (T-1360).
    pub(super) fn binds_address(&self, bt: &Ty, held: &Ty) -> bool {
        let Ty::Ref { inner, .. } = bt else { return false };
        if lends_view(bt) || self.g.trait_object(bt).is_some() {
            return false;
        }
        match held {
            Ty::Ref { .. } => **inner == *held && !self.g.ref_to_ref(bt),
            _ => true,
        }
    }

    /// A C or C++ function as a value of type `ty`, where the two are not one function type to C:
    /// a function of Dazzle's that takes what `ty` takes and calls it as any call does, with a
    /// slice as a pointer and a length and through a C++ wrapper (spec §15.2, T-1189). Written
    /// before this one, as a closure's body is.
    pub(super) fn c_value(&mut self, e: ExprId, ty: &Ty, callee: hir::Callee) -> Expr {
        let Ty::Fn { params, ret, .. } = ty else {
            return self.unsupported("a C function used as a value");
        };
        let span = self.body.expr(e).span;
        let (value, fallible) = match &**ret {
            Ty::Fallible(value) => ((**value).clone(), true),
            other => (other.clone(), false),
        };
        let mut exprs: Vec<hir::Expr> = Vec::new();
        let mut add = |ty: Ty, kind: ExprKind| {
            exprs.push(hir::Expr { span, ty, kind });
            ExprId(exprs.len() as u32 - 1)
        };
        let mut locals = Vec::new();
        let mut given = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let local = LocalId(i as u32);
            locals.push(hir::Local {
                name: format!("a{i}"),
                ty: p.clone(),
                mutable: false,
                span,
                kind: hir::LocalKind::Param,
            });
            let read = add(p.clone(), ExprKind::Local(local));
            let plain = matches!(p, Ty::Ref { .. }) || self.g.table.copyable(p);
            given.push(if plain { read } else { add(p.clone(), ExprKind::Move(read)) });
        }
        let call = add(value.clone(), ExprKind::Call { callee, args: given });
        let whole = match &value {
            Ty::Void => call,
            _ => add(Ty::Never, ExprKind::Return(Some(call))),
        };
        let index = self.body.closures.len() + self.lifted_count;
        let body = Body {
            owner: BodyOwner::Closure { parent: Box::new(self.body.owner.clone()), index },
            file: self.body.file,
            span,
            params: (0..params.len() as u32).map(LocalId).collect(),
            param_defaults: vec![None; params.len()],
            ret: value,
            fallible,
            locals,
            exprs,
            stmts: vec![hir::Stmt { span, kind: StmtKind::Expr(whole) }],
            blocks: vec![hir::Block { span, stmts: vec![hir::StmtId(0)] }],
            root: hir::BlockId(0),
            base_init: None,
            unsafe_blocks: Vec::new(),
            clones: Vec::new(),
            method_keys: Vec::new(),
            arg_orders: Vec::new(),
            labels: Vec::new(),
            held: Vec::new(),
            made: Vec::new(),
            lifted: Vec::new(),
            pack_param: None,
            closures: Vec::new(),
            captures: 0,
            closure_kills: None,
            main_thread_need: None,
            copies: Default::default(),
        };
        Expr::raw(self.lift(&body))
    }

    /// `body` as a C function of its own, written before this one, and its name.
    fn lift(&mut self, body: &Body) -> String {
        let name = format!("{}__closure{}", self.fn_c_name, self.lifted_count);
        self.lifted_count += 1;
        let kept = super::unguarded(self.g, &[body]).pop().unwrap_or_default();
        let lowered = lower(self.g, body, &name, kept);
        self.lifted.push_str(&lowered.def);
        self.lifted.push('\n');
        if let Some((_, def)) = lowered.wrapper {
            self.lifted.push_str(&def);
            self.lifted.push('\n');
        }
        name
    }

    /// The place the capture `e` refers to, a text or a slice, where it may be given another view
    /// after the closure is made: what the closure reads is what it holds when it is called
    /// (spec §7.8, T-1280). `None` for a local that is not `mut`.
    fn captured_place(&self, e: ExprId) -> Option<ExprId> {
        let ExprKind::Ref { place, .. } = self.body.expr(e).kind else { return None };
        match self.body.expr(place).kind {
            ExprKind::Local(l) => self.body.local(l).mutable.then_some(place),
            _ => Some(place),
        }
    }

    /// `v`, of type `from`, where a `to` is wanted: a value becomes an optional holding it
    /// (spec §5.6), which C++ did by a converting constructor.
    pub(super) fn coerce(&mut self, v: Expr, from: &Ty, to: &Ty) -> Expr {
        match to {
            // A plain function where a `view fn` is wanted (spec §7.8): its pointer, with no
            // captures, which a call through the `view fn` tells apart by the null `env`.
            Ty::Fn { view: true, .. } if matches!(from, Ty::Fn { view: false, .. }) => {
                Expr::Compound(
                    "dz_view_fn".into(),
                    vec![Expr::cast("void (*)(void)", v), Expr::raw("NULL")],
                )
            }
            // An `(i32, u8)` where an `(i32?, u8)` is wanted: part by part (T-0811).
            Ty::Tuple(parts)
                if matches!(from, Ty::Tuple(given) if given.len() == parts.len())
                    && self.g.mangle(from) != self.g.mangle(to) =>
            {
                let Ty::Tuple(given) = from else { unreachable!() };
                let t = if v.is_simple() { v } else { self.temp_of(from, v) };
                let c = self.g.c_ty(to);
                let each = given.iter().zip(parts).enumerate();
                let vals = each
                    .map(|(i, (f, p))| self.coerce(t.clone().field(format!("v{i}")), f, p))
                    .collect();
                Expr::Compound(c, vals)
            }
            // A `[2]i32` where a `[2]i32?` is wanted: element by element (T-0920).
            Ty::Array { len, elem }
                if matches!(from, Ty::Array { len: given, .. } if given == len)
                    && self.g.mangle(from) != self.g.mangle(to) =>
            {
                let Ty::Array { elem: given, .. } = from else { unreachable!() };
                let t = if v.is_simple() { v } else { self.temp_of(from, v) };
                let (out, i) = (self.fresh("conv"), self.fresh("i"));
                let ty = self.g.c_ty(to);
                // None to convert: GCC warns of a loop below zero.
                if *len == 0 {
                    return Expr::Compound(ty, vec![Expr::Braces(Vec::new())]);
                }
                self.push(Stmt::Decl { ty, name: out.clone(), init: None });
                let at = |a: Expr| Expr::raw(format!("{}[{i}]", a.field("v").text()));
                let body = self.nested(|l| {
                    let value = l.coerce(at(t.clone()), given, elem);
                    l.put_in(elem, at(Expr::raw(out.clone())), value);
                });
                self.push(Stmt::For {
                    init: Box::new(Stmt::Decl {
                        ty: "size_t".into(),
                        name: i.clone(),
                        init: Some(Expr::raw("0")),
                    }),
                    cond: Expr::binary("<", Expr::raw(i.clone()), Expr::raw(format!("{len}"))),
                    step: Expr::raw(format!("{i}++")),
                    body,
                    brk: None,
                    cont: None,
                });
                Expr::raw(out)
            }
            // A reference read where the optional it refers to is wanted, `let x = xs[i]` on a
            // `List<T?>`: the value, not the reference wrapped as the next arm would (T-0729).
            Ty::Optional(_)
                if matches!(from, Ty::Ref { inner, .. }
                    if !lends_view(from) && self.g.mangle(inner) == self.g.mangle(to)) =>
            {
                v.deref()
            }
            // `T` into `T?`, including where `T` is itself optional: `List<String?>::pop`. How many
            // there are says so, not the name of what is in them: a `(&mut T)?` goes into a
            // `(&T)??` too (T-1600).
            Ty::Optional(inner)
                if !matches!(from, Ty::Optional(_) | Ty::Never | Ty::Error)
                    || matches!(from, Ty::Optional(_)) && optionals(from) <= optionals(inner) =>
            {
                let v = self.coerce(v, from, inner);
                // A function pointer is its own optional (T-0381), and so is a reference
                // (T-0573), which is never null: the C compiler is told, so that `if let`
                // on what a map's `get_mut` gave folds as the `has` it replaced did.
                if self.g.niche(inner) {
                    if !matches!(inner.as_ref(), Ty::Ref { .. }) {
                        return v;
                    }
                    let v = if v.is_simple() { v } else { self.temp_of(inner, v) };
                    self.push(Stmt::Expr(Expr::call(
                        "DZ_ASSUME",
                        vec![Expr::binary("!=", v.clone(), Expr::raw("NULL"))],
                    )));
                    return v;
                }
                let c = self.g.c_ty(to);
                Expr::Compound(
                    c,
                    vec![Expr::init(".has", Expr::raw("true")), Expr::init(".value", v)],
                )
            }
            // An array, or a reference to one, where a slice is wanted (spec §5.3).
            _ if matches!(to.peeled_refs(), Ty::Slice { .. } | Ty::ConstSlice(_))
                && matches!(from.peeled_refs(), Ty::Array { .. }) =>
            {
                let Ty::Array { len, .. } = from.peeled_refs().clone() else { unreachable!() };
                let arr = if matches!(from, Ty::Ref { .. } | Ty::Ptr { .. }) {
                    v.deref()
                } else if is_lvalue(&v) {
                    v
                } else {
                    // A temporary array lives to the end of the statement, as the call does,
                    // and is dropped then: the slice only views it.
                    let t = self.temp_of(from, v);
                    if let Some(glue) = self.g.drop_glue(from) {
                        self.stmt_drops.push((t.clone().addr(), glue));
                    }
                    t
                };
                let c = self.g.c_ty(to.peeled_refs());
                Expr::Compound(c, vec![arr.field("v"), Expr::raw(format!("{len}"))])
            }
            // `Rc<Button>` where an `Rc<UiElement>` is wanted (spec §14.5, 18.64): the same
            // words, the value's pointer now the base's, which is the same address since a
            // base's fields come first. Moved across whole, its count with it.
            Ty::Named { sym, args }
                if args.len() == 1
                    && self.g.res.symbol(*sym).module == self.g.res.prelude
                    && matches!(self.g.res.symbol(*sym).name.as_str(), "Rc" | "Weak" | "Box")
                    && matches!(from, Ty::Named { sym: f, args: fa } if f == sym && fa.len() == 1)
                    && self.g.mangle(from) != self.g.mangle(to) =>
            {
                let (fc, tc) = (self.g.c_ty(from), self.g.c_ty(to));
                let name = format!("dz_up__{fc}__{tc}");
                if self.g.helpers.insert(name.clone()) {
                    self.g.helper_protos.push_str(&format!("static {tc} {name}({fc} v);\n"));
                    self.g.helper_defs.push_str(&format!(

                        "static {tc} {name}({fc} v) {{\n    {tc} r;\n    memcpy(&r, &v, sizeof r);\n    return r;\n}}\n\n"
                    ));
                }
                Expr::call(name, vec![v])
            }
            // A pointer to an implementation where a trait object is wanted (spec §7.6).
            _ if self.g.trait_object(to).is_some()
                && self.g.trait_object(from).is_none()
                && matches!(from, Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. }) =>
            {
                self.cast(v, from, to)
            }
            // A reference read where its value is wanted, `let x = xs[i]` (spec §5.2).
            Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. } => match from {
                // A derived struct where its base is wanted: the base's fields come first in
                // it, so the pointer is the base's, cast (spec §7.3).
                Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. }
                    if matches!(
                        (pointee(from), pointee(to)),
                        (Ty::Named { .. }, Ty::Named { .. })
                    ) && self.g.trait_object(to).is_none()
                        && self.g.trait_object(from).is_none()
                        && self.g.mangle(pointee(from)) != self.g.mangle(pointee(to)) =>
                {
                    let c = self.g.c_ty(to);
                    // A C++ class's base may be anywhere in it: its wrapper moves the
                    // pointer as C++ does (T-0018).
                    if let (Ty::Named { sym: d, .. }, Ty::Named { sym: b, .. }) =
                        (pointee(from), pointee(to))
                    {
                        let (d, b) = (*d, *b);
                        if self.g.wrapped(d).is_some() && self.g.wrapped(b).is_some() {
                            let Some(up) = self.g.upcast(d, b) else {
                                return self.unsupported("a C++ class passed as its base");
                            };
                            // A class kept on the heap is reached through its box, and a base
                            // kept so through the box the runtime keeps for the base's
                            // address, which lives as long as any reference to it may: it
                            // lends the object, so nothing drops it (T-0377).
                            let object = if self.g.is_boxed(d) {
                                Expr::cast("void* const*", v).deref()
                            } else {
                                v
                            };
                            let based = Expr::call(up, vec![object]);
                            if !self.g.is_boxed(b) {
                                return Expr::Cast(c, Box::new(based));
                            }
                            let anchored = Expr::call("dz_cpp_anchor".to_owned(), vec![based]);
                            return Expr::Cast(c, Box::new(anchored));
                        }
                    }
                    Expr::Cast(c, Box::new(v))
                }
                // A `&str` or `&[]T` is the view itself, but a raw pointer to one points at
                // it: `memcpy(&mut keys[i], …)` with `str` keys (spec §5.2).
                _ if lends_view(from) && matches!(to, Ty::Ptr { .. } | Ty::OwnPtr { .. }) => {
                    if is_lvalue(&v) {
                        v.addr()
                    } else {
                        self.temp_of(from, v).addr()
                    }
                }
                // A `&mut` of a view where a `&` of it is wanted: the view, read where it is.
                Ty::Ref { .. } if lends_view(to) && is_view(from.peeled_refs()) => {
                    self.viewed(v, from)
                }
                // The element of a `let mut` list of references, `let x = xs[i]`: C has the
                // slot it is in, and the reference is what is read there (T-0915), which may be
                // to a struct derived from what is wanted: `a == b` between two `&T`, whose
                // `Eq` is a base's (T-1216).
                Ty::Ref { inner, .. }
                    if matches!(to, Ty::Ref { .. }) && self.pointers(from) > self.pointers(to) =>
                {
                    self.coerce(v.deref(), inner, to)
                }
                // The same operand where the slot is only read: C has one pointer for a `&&T`.
                Ty::Ref { inner, .. }
                    if matches!(to, Ty::Ref { .. })
                        && self.g.ref_to_ref(from)
                        && !self.g.ref_to_ref(to) =>
                {
                    self.coerce(v, inner, to)
                }
                Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. } => v,
                // A value lent where a reference is wanted, `a == b` calling `eq(&self,
                // rhs: &Self)`: its address, kept in a temporary if it has none.
                _ if matches!(to, Ty::Ref { .. })
                    && !lends_view(to)
                    && self.g.mangle(to.peeled_refs()) == self.g.mangle(from) =>
                {
                    if is_lvalue(&v) {
                        v.addr()
                    } else {
                        self.temp_of(from, v).addr()
                    }
                }
                // The same of a value derived from what is wanted, `a == Named{…}` whose `Eq`
                // is a base's: lent as itself, then as the base (T-1216).
                Ty::Named { sym, .. }
                    if matches!(to, Ty::Ref { inner, .. }
                        if matches!(**inner, Ty::Named { sym: b, .. }
                            if b != *sym && self.g.table.with_bases(*sym).contains(&b))) =>
                {
                    let at = if is_lvalue(&v) { v.addr() } else { self.temp_of(from, v).addr() };
                    self.coerce(at, &Ty::reference(false, from.clone()), to)
                }
                _ => v,
            },
            _ => match from {
                Ty::Ref { inner, .. }
                    if !lends_view(from) && self.g.mangle(inner) == self.g.mangle(to) =>
                {
                    // A copy of what may be a derived struct's base part is a base.
                    match self.is_poly_ty(to).then(|| self.g.copy_glue(to)).flatten() {
                        Some(copy) => Expr::call(copy, vec![v]),
                        None => v.deref(),
                    }
                }
                _ => v,
            },
        }
    }

    /// A value being returned. A local returned is moved out, as C++ moves it implicitly:
    /// the checker leaves the `move` unwritten there (spec §6.4).
    pub(super) fn returned(&mut self, e: ExprId) -> Expr {
        let ty = self.ty(e).clone();
        if let ExprKind::Local(l) = self.body.expr(e).kind {
            // The local built in the caller's place is already there (`nrv_local`).
            if self.nrv == Some(l) && !self.body.is_clone(e) {
                return self.expr(e);
            }
            // A local of this body is returned as it is: not moved into a temporary, reset
            // and dropped. It is handed to the caller, so its drop is left out of what the
            // `return` drops (spec §6.5, T-0618).
            let name = &self.names[l.index()];
            if !self.body.is_clone(e)
                && self.self_ptr != Some(l)
                && !name.starts_with(DEREF)
                && self.g.drop_glue(&ty).is_some()
            {
                self.returned_local = Some(Expr::raw(name.clone()).addr().text());
                return Expr::raw(name.clone());
            }
        }
        if matches!(self.body.expr(e).kind, ExprKind::Local(_))
            && !self.body.is_clone(e)
            && self.g.drop_glue(&ty).is_some()
        {
            let p = self.expr(e);
            let t = self.temp_of(&ty, p.clone());
            let c = self.g.c_ty(&ty);
            self.reset(p, &ty, &c);
            return t;
        }
        self.expr(e)
    }

    /// `Owner::NAME`, a constant declared in a type, as `ty` (spec §7.3).
    pub(super) fn assoc_const(&mut self, owner: SymbolId, name: &str, ty: &Ty) -> Expr {
        // A C++ class's `static constexpr`: its value, since C has no header to name it from
        // (spec §15.2).
        let foreign =
            self.g.table.struct_sig(owner).and_then(|s| {
                s.consts.iter().find(|c| c.name == name).and_then(|c| c.foreign.clone())
            });
        if let Some(v) = foreign {
            let c = self.g.c_ty(ty);
            return Expr::Cast(c, Box::new(Expr::raw(v)));
        }
        match self.g.assoc_const_fn(owner, name) {
            Some((f, value_ty, true)) => self.coerce(Expr::call(f, vec![]).deref(), &value_ty, ty),
            Some((f, value_ty, false)) => self.coerce(Expr::call(f, vec![]), &value_ty, ty),
            None => self.unsupported(format!("the associated constant `{name}`")),
        }
    }

    /// `hash`, `cmp` and `eq` of the prelude's traits on a value the language implements them
    /// for itself: a number, `bool`, `char`, text or an enum, which is a named integer
    /// (spec §7.4, §11.2, §14.2). `None` for anything else, or another method.
    pub(super) fn primitive_trait_call(
        &mut self,
        recv: ExprId,
        recv_ty: &Ty,
        name: &str,
        args: &[ExprId],
    ) -> Option<Expr> {
        let text = matches!(recv_ty, Ty::Str | Ty::ConstStr);
        let enum_ = matches!(recv_ty, Ty::Named { sym, .. } if self.g.is_enum(*sym));
        let scalar = matches!(recv_ty, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char) || enum_;
        if !(text || scalar) || !matches!(name, "hash" | "cmp" | "eq") {
            return None;
        }
        if name == "eq" && matches!(recv_ty, Ty::Int(_)) {
            return None;
        }
        let operands: Vec<ExprId> = std::iter::once(recv).chain(args.iter().copied()).collect();
        let vals = self.args_in_order(&operands);
        let mut vals: Vec<Expr> = vals
            .into_iter()
            .zip(&operands)
            .map(|(v, &e)| {
                let t = self.ty(e).clone();
                self.referred(v, t).0
            })
            .collect();
        if name == "hash" {
            let a = vals.swap_remove(0);
            return Some(if text {
                Expr::call("dz_hash_str", vec![a])
            } else {
                Expr::call("dz_hash_mix", vec![Expr::Cast("uint64_t".into(), Box::new(a))])
            });
        }
        if vals.len() != 2 {
            return None;
        }
        let b = vals.pop().unwrap();
        let a = vals.pop().unwrap();
        // A float's `eq` and `cmp` call NaN equal to NaN and put it last, where its
        // operators are IEEE's (spec §11.2, T-0620).
        let float = matches!(self.ty(recv).peeled_refs(), Ty::Float(_));
        if name == "eq" {
            return Some(if text {
                Expr::call("dz_str_eq", vec![a, b])
            } else if float {
                Expr::call("dz_float_eq", vec![a, b])
            } else {
                Expr::binary("==", a, b)
            });
        }
        if float {
            let cmp = Expr::call("dz_float_cmp", vec![a, b]);
            // As the `Ordering` it is, which is narrower: MSVC warns of an `int32_t` made one.
            return Some(match self.g.res.lookup(self.g.res.prelude, "Ordering") {
                Some(o) => {
                    Expr::Cast(self.g.c_ty(&Ty::Named { sym: o, args: Vec::new() }), Box::new(cmp))
                }
                None => cmp,
            });
        }
        // `cmp`: -1, 0 or 1, which is the prelude's `Ordering`; each operand read once.
        let (a, b) = if text {
            let c = Expr::call("dz_str_cmp", vec![a, b]);
            (c, Expr::raw("0"))
        } else {
            let at = self.ty(recv).peeled_refs().clone();
            let a = if a.is_simple() { a } else { self.temp_of(&at, a) };
            let b = if b.is_simple() { b } else { self.temp_of(&at, b) };
            (a, b)
        };
        let (a, b) = if text {
            let c = self.temp_of(&Ty::Int(dz_hir::ty::IntTy::I32), a);
            (c, b)
        } else {
            (a, b)
        };
        let less = Expr::binary("<", a.clone(), b.clone());
        let greater = Expr::binary("<", b, a);
        Some(Expr::binary("-", greater, less))
    }

    /// A value of `t` as what it refers to, when `t` is a reference held as a pointer: a
    /// view and a trait object are held by value already.
    pub(super) fn referred(&mut self, v: Expr, t: Ty) -> (Expr, Ty) {
        if lends_view(&t) {
            return (v, t);
        }
        // A reference to a reference is one pointer in C, so what it is read as is what the last of
        // them refers to (`ref_to_ref`, T-1599).
        let mut of = &t;
        while let Ty::Ref { inner, .. } = of {
            if !self.g.ref_to_ref(of) {
                break;
            }
            of = inner;
        }
        match of {
            Ty::Ref { inner, .. } if self.g.trait_object(of).is_none() => {
                (v.deref(), (**inner).clone())
            }
            _ => (v, t),
        }
    }

    /// Do two values of `t` compare with C's `==`?
    pub(super) fn plain_eq(&self, t: &Ty) -> bool {
        match t {
            Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char => true,
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => self.g.trait_object(t).is_none(),
            Ty::Named { sym, .. } => self.g.is_enum(*sym),
            _ => false,
        }
    }

    /// Is pointer `o`, of type `t`, not null? A trait object's handle is null when its
    /// object is.
    /// `a.x == b.x && a.y == b.y`, every field of a plain struct of integers alike, as one
    /// `memcmp` of the two, as the C++ output's `compares_whole` is: `Key::eq`, which
    /// `ecs`'s queries call for each entity they probe, compares 8 bytes in one load and one
    /// branch where field by field it is two of each. `None` for anything else.
    pub(super) fn compares_whole(&mut self, lhs: ExprId, rhs: ExprId) -> Option<Expr> {
        fn conjuncts(body: &Body, e: ExprId, out: &mut Vec<ExprId>) {
            match body.expr(e).kind {
                ExprKind::Binary { op: BinaryOp::And, lhs, rhs } => {
                    conjuncts(body, lhs, out);
                    conjuncts(body, rhs, out);
                }
                _ => out.push(e),
            }
        }
        // A local, or a field or the target of one: reading it runs nothing.
        fn is_place(body: &Body, e: ExprId) -> bool {
            match body.expr(e).kind {
                ExprKind::Local(_) => true,
                ExprKind::Deref(inner) => is_place(body, inner),
                ExprKind::Field { base, .. } => is_place(body, base),
                _ => false,
            }
        }
        fn same_place(body: &Body, a: ExprId, b: ExprId) -> bool {
            match (&body.expr(a).kind, &body.expr(b).kind) {
                (ExprKind::Local(x), ExprKind::Local(y)) => x == y,
                (ExprKind::Deref(x), ExprKind::Deref(y)) => same_place(body, *x, *y),
                (ExprKind::Field { base: x, index: i }, ExprKind::Field { base: y, index: j }) => {
                    i == j && same_place(body, *x, *y)
                }
                _ => false,
            }
        }
        let body = self.body;
        let mut leaves = Vec::new();
        conjuncts(body, lhs, &mut leaves);
        conjuncts(body, rhs, &mut leaves);
        let mut bases: Option<(ExprId, ExprId)> = None;
        let mut compared = Vec::new();
        for leaf in leaves {
            let ExprKind::Binary { op: BinaryOp::Eq, lhs, rhs } = body.expr(leaf).kind else {
                return None;
            };
            let ExprKind::Field { base: a, index } = body.expr(lhs).kind else { return None };
            let ExprKind::Field { base: b, index: other } = body.expr(rhs).kind else {
                return None;
            };
            if index != other || compared.contains(&index) {
                return None;
            }
            compared.push(index);
            match bases {
                None => bases = Some((a, b)),
                Some((x, y)) if same_place(body, a, x) && same_place(body, b, y) => {}
                Some(_) => return None,
            }
        }
        let (a, b) = bases?;
        let ty = self.ty(a).peeled_refs().clone();
        let Ty::Named { sym, args } = &ty else { return None };
        if self.ty(b).peeled_refs() != &ty {
            return None;
        }
        let s = self.g.table.struct_sig(*sym)?.clone();
        // A plain struct of the program's own: nothing else is in it, before or between.
        if s.is_union
            || s.opaque
            || s.cpp_owned
            || s.polymorphic
            || s.base.is_some()
            || self.g.foreign_c_name(*sym).is_some()
            || self.g.ws.module(self.g.res.symbol(*sym).module).foreign.is_some()
            || self.g.is_thin_impl(*sym)
            || !self.g.arena_fields(*sym).is_empty()
        {
            return None;
        }
        let fields = self.g.table.field_types(*sym, args, &s.fields);
        let first = fields.first()?.clone();
        let bytes_are_values = matches!(first, Ty::Int(_) | Ty::Bool | Ty::Char);
        if !bytes_are_values || fields.len() != compared.len() || fields.iter().any(|t| *t != first)
        {
            return None;
        }
        if !is_place(body, a) || !is_place(body, b) {
            return None;
        }
        let Ty::Int(it) = first else { return None };
        let bits = match it {
            IntTy::I8 | IntTy::U8 => 8,
            IntTy::I16 | IntTy::U16 => 16,
            IntTy::I32 | IntTy::U32 => 32,
            _ => return None,
        };
        if bits * fields.len() > 64 {
            return None;
        }
        let u = unsigned_of(it);
        let (pa, pb) = (self.pointer_to(a), self.pointer_to(b));
        let packed = |p: &Expr| -> Expr {
            let mut acc: Option<Expr> = None;
            for (i, f) in s.fields.iter().enumerate() {
                let x = Expr::cast("uint64_t", Expr::cast(u, p.clone().arrow(field_name(f))));
                let x = if i == 0 {
                    x
                } else {
                    Expr::binary("<<", x, Expr::raw(format!("{}", i * bits)))
                };
                acc = Some(match acc {
                    Some(a) => Expr::binary("|", a, x),
                    None => x,
                });
            }
            acc.unwrap_or(Expr::raw("0"))
        };
        Some(Expr::binary("==", packed(&pa), packed(&pb)))
    }

    /// `v`, a pointer of type `from`, as `to`: a `^T` is `T const*` to C (`types.rs`), so
    /// where Dazzle makes it a reference (`p or return`, a receiver), C is told.
    pub(super) fn as_reference(&mut self, v: Expr, from: &Ty, to: &Ty) -> Expr {
        // A `&` of a text or a slice is the view itself, read where the pointer says it is.
        if matches!(from, Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } if is_view(inner))
            && lends_view(to)
        {
            return v.deref();
        }
        if matches!(from, Ty::Ptr { mutable: false, .. } | Ty::OwnPtr { mutable: false, .. })
            && matches!(to, Ty::Ref { .. } | Ty::Ptr { mutable: true, .. })
            && self.g.trait_object(from).is_none()
        {
            let c = self.g.c_ty(to);
            return Expr::Cast(c, Box::new(v));
        }
        v
    }

    /// Whether place `p` is reached through a `^T`, which C reads as `const`: `p[0].value`.
    pub(super) fn through_read_only(&self, p: ExprId) -> bool {
        let read_only = |t: &Ty| matches!(t, Ty::Ptr { mutable: false, .. });
        match &self.body.expr(p).kind {
            ExprKind::Index { base, .. } | ExprKind::Field { base, .. } => {
                read_only(self.ty(*base)) || self.through_read_only(*base)
            }
            ExprKind::Deref(inner) => read_only(self.ty(*inner)) || self.through_read_only(*inner),
            _ => false,
        }
    }

    pub(super) fn non_null(&self, o: Expr, t: &Ty) -> Expr {
        let o = if self.g.trait_object(t).is_some() { o.field("data") } else { o };
        Expr::binary("!=", o, Expr::raw("NULL"))
    }
}
