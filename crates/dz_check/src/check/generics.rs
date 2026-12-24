//! Calling a generic: its type arguments solved, and held to their bounds (spec §8.1, §8.4).

use super::*;

impl Body<'_, '_> {
    /// Work out a generic call's type arguments and return the concrete signature.
    ///
    /// Arguments may be written (`largest<Score>(a, b)`) or inferred from the argument
    /// types. Inference is deliberately simple — one pass, structural, no backtracking —
    /// because definition-site checking has already done the hard part: the body was
    /// verified against the bounds, so all that is left here is to pick the types and check
    /// they satisfy those bounds.
    ///
    /// `made` is a constructor's own generic type and the type wanted of the call, `Ty::Error`
    /// where none is: what the arguments leave open is read off that (D-0193). A literal
    /// argument leaves its parameter open, since it takes whatever type is wanted of it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn solve_call(
        &mut self,
        sig: &FnSig,
        seg: &PathSegment,
        args: &[Expr],
        span: Span,
        name: &str,
        handle: bool,
        made: Option<(Ty, Ty)>,
    ) -> (FnSig, Vec<Ty>) {
        let mut map: HashMap<u32, Ty> = HashMap::new();

        if !seg.generics.is_empty() {
            // A constructor of `Box`, `Rc` or `Weak` may be written of an abstract base,
            // `Weak<Shape>(&shapes)`, as its type may (T-0232). `Self` written as an argument
            // is the enclosing type, as it is anywhere else in a body: in a trait's default
            // body, `Indexed<Self>(self)` (T-0037).
            let written: Vec<Ty> = seg
                .generics
                .iter()
                .map(|t| {
                    let lowered = self.written_type_arg(t, handle);
                    self.subst(&lowered)
                })
                .collect();
            let got = written.len();
            if !self.bind_written(&sig.generics, written, &mut map) {
                let wanted = sig.generics.len();
                let pack = sig.generics.last().is_some_and(|d| d.param.pack);
                let (wanted, at_least) =
                    if pack { (wanted - 1, "at least ") } else { (wanted, "") };
                self.cx.error_help(
                    codes::WRONG_TYPE_ARG_COUNT,
                    seg.span,
                    format!(
                        "`{name}` takes {at_least}{wanted} type {}, but {got} {} given",
                        plural(wanted, "argument"),
                        if got == 1 { "was" } else { "were" }
                    ),
                    format!("expected {at_least}{wanted}, found {got}"),
                    format!(
                        "`{name}` is declared with {wanted} type {}{}",
                        plural(wanted, "parameter"),
                        if pack { " and a pack" } else { "" }
                    ),
                );
            }
        } else if sig.pack_param().is_some() || self.has_tuple_spread(args) {
            self.unify_args(sig, args, &mut map);
            if let Some((own, wanted)) = &made {
                unify(own, wanted, &mut map);
            }
        } else {
            // Each argument is checked once, without an expected type, and its type is
            // matched against the parameter's to solve for the parameters it mentions.
            // A closure is looked at last, with the types solved by then: its parameters'
            // types come from where it is passed, and its result, when it writes none, from
            // its body, `it.map(fn(x) { return x * 2 })` solving `U` (spec §7.8, §8.1).
            let is_closure = |a: &Expr| matches!(a.kind, ExprKind::Closure(_));
            let paired = paired_args(sig, args);
            let mut open = Vec::new();
            for &(a, k) in &paired {
                let p = &sig.params[k];
                if !p.ty.has_params() || is_closure(a) {
                    continue;
                }
                let mut actual = self.arg_quiet(a);
                // `bigger(xs[0], 5)`: plain data read out of a container is a value where the
                // parameter is one, as it is in a `let` (spec §8.1, §11.2, D-0178).
                if let (Ty::Param(t), Ty::Ref { inner, .. }) = (&p.ty, &actual) {
                    let element = matches!(&a.kind, ExprKind::Index { index, .. }
                        if !matches!(index.kind, ExprKind::Range { .. }));
                    if element && !t.view && self.cx.table.plain(inner) {
                        actual = (**inner).clone();
                    }
                }
                // `replace(&mut xs, List())`: a constructor whose own arguments nothing here
                // gives has them from the parameter, once the others have said what that is.
                let literal = matches!(actual, Ty::IntLit | Ty::FloatLit);
                if actual.mentions_error() || (literal && made.is_some()) {
                    open.push((k, actual));
                    continue;
                }
                unify(&p.ty, &actual.defaulted(), &mut map);
            }
            if let Some((own, wanted)) = &made {
                unify(own, wanted, &mut map);
            }
            for (k, actual) in open {
                unify(&sig.params[k].ty, &actual.defaulted(), &mut map);
            }
            for &(a, k) in &paired {
                let p = &sig.params[k];
                if !p.ty.has_params() || !is_closure(a) {
                    continue;
                }
                let want = self.cx.table.subst(&p.ty, &map);
                self.closure_ret_from_body = true;
                let actual = self.expr_quiet_as(a, &want);
                self.closure_ret_from_body = false;
                unify(&p.ty, &actual.defaulted(), &mut map);
            }
        }

        // A parameter no argument mentions cannot be inferred. Saying so here is much
        // better than the cascade of mismatches that would follow.
        for def in &sig.generics {
            if let std::collections::hash_map::Entry::Vacant(slot) = map.entry(def.param.id) {
                slot.insert(Ty::Error);
                let t = def.name();
                self.cx.error_help(
                    codes::WRONG_TYPE_ARG_COUNT,
                    span,
                    format!("cannot infer `{t}` in this call to `{name}`"),
                    format!("`{t}` is not determined by any argument"),
                    match made {
                        Some(_) => format!(
                            "write it out, `{name}<…>(…)`, or give what holds it a type, `let x: \
                             {name}<…> = {name}(…)` (spec §8.1)"
                        ),
                        None => format!("write it out: `{name}<{t}>(…)` (spec §8.1)"),
                    },
                );
            }
        }

        for def in &sig.generics {
            let chosen = map[&def.param.id].clone();
            // A type that fails its bound was reported here; the call's result is built of
            // the error type, so nothing later says it again: `Indexed(xs)` of an array is
            // one mistake, not also a loop over something that cannot be iterated
            // (invariant 6).
            if !self.check_bounds(def, &chosen, &map, span) {
                map.insert(def.param.id, Ty::Error);
            }
        }

        let solved: Vec<Ty> = sig.generics.iter().map(|d| map[&d.param.id].clone()).collect();
        let concrete = FnSig {
            params: sig
                .params
                .iter()
                .map(|p| crate::ParamSig {
                    name: p.name.clone(),
                    ty: self.cx.table.subst(&p.ty, &map),
                    has_default: p.has_default,
                    caller_default: p.caller_default.clone(),
                    c_cast: p.c_cast.clone(),
                    tie: p.tie.clone(),
                    into: p.into.clone(),
                    ty_span: p.ty_span,
                    nonnull: p.nonnull,
                    frees: p.frees,
                    span_len: p.span_len.clone(),
                })
                .collect(),
            ret: self.cx.table.subst(&sig.ret, &map),
            generics: Vec::new(),
            ..sig.clone()
        };
        (concrete, solved)
    }

    /// `n.hash<u8>()`: type arguments written on a method that can have none — a trait's,
    /// a bound's, or a number's (spec §8.1, DZ0557 refuses them in declarations).
    pub(super) fn no_method_type_args(&mut self, generics: &[Type], name: &Ident) {
        let (Some(first), Some(last)) = (generics.first(), generics.last()) else { return };
        self.cx.error_help(
            codes::WRONG_TYPE_ARG_COUNT,
            Span { start: first.span.start, end: last.span.end },
            format!("`{}` takes no type arguments", name.name),
            "not a generic method",
            "a trait's method has no type parameters of its own; remove `<…>` (spec §8.1)",
        );
    }

    /// A generic function taken as a value — `sort_by(less<i32>)`, `let f: fn(i32) -> i32 =
    /// twice` — instantiated there: its arguments written after the name, or read off the
    /// function type the context wants (spec §8.1). Empty for a function that is not
    /// generic.
    pub(super) fn fn_value_type_args(
        &mut self,
        sig: &FnSig,
        seg: &PathSegment,
        expected: Option<&Ty>,
        span: Span,
    ) -> Vec<Ty> {
        if !sig.is_generic() {
            return Vec::new();
        }
        let name = seg.name.name.clone();
        let mut map: HashMap<u32, Ty> = HashMap::new();
        if !seg.generics.is_empty() {
            let written: Vec<Ty> =
                seg.generics.iter().map(|t| self.written_type_arg(t, false)).collect();
            let got = written.len();
            if !self.bind_written(&sig.generics, written, &mut map) {
                let wanted = sig.generics.len();
                self.cx.error(
                    codes::WRONG_TYPE_ARG_COUNT,
                    seg.span,
                    format!(
                        "`{name}` takes {wanted} type {}, found {got}",
                        plural(wanted, "argument")
                    ),
                    format!("expected {wanted}"),
                );
            }
        } else if let Some(Ty::Fn { params, ret, .. }) = expected.map(|t| self.subst(t)) {
            unify_list(&value_params(sig), &params, &mut map);
            // A fallible type's result is its value's, whichever the function is (§8.1).
            let ret = match &*ret {
                Ty::Fallible(value) if !matches!(sig.ret, Ty::Fallible(_)) => (**value).clone(),
                _ => (*ret).clone(),
            };
            unify(&sig.ret, &ret, &mut map);
        }
        let mut args = Vec::with_capacity(sig.generics.len());
        for def in &sig.generics {
            let chosen = match map.get(&def.param.id) {
                Some(t) => t.clone(),
                None => {
                    let t = def.name();
                    self.cx.error_help(
                        codes::WRONG_TYPE_ARG_COUNT,
                        span,
                        format!("cannot infer `{t}` for `{name}` used as a value"),
                        format!("`{t}` is not determined here"),
                        format!("write it out: `{name}<{t}>` (spec §8.1)"),
                    );
                    Ty::Error
                }
            };
            if !self.check_bounds(def, &chosen, &map, span) {
                args.push(Ty::Error);
                continue;
            }
            args.push(chosen);
        }
        args
    }

    /// A method's own type parameters, `fn map<U>(&self, …)`, solved at the call exactly as
    /// a generic function's are: written (`b.map<f32>(…)`, `Bag::pick<u8>(…)`) or inferred
    /// from the arguments (spec §8.1). `sig` already has the type's own parameters filled in
    /// from the receiver, so only the method's remain.
    pub(super) fn solve_method(
        &mut self,
        sig: FnSig,
        seg: Option<&PathSegment>,
        args: &[Expr],
        span: Span,
        name: &str,
    ) -> (FnSig, Vec<Ty>) {
        if !sig.is_generic() {
            if let Some(seg) = seg.filter(|s| !s.generics.is_empty()) {
                self.cx.error_help(
                    codes::WRONG_TYPE_ARG_COUNT,
                    seg.span,
                    format!("`{name}` takes no type arguments"),
                    "not a generic function",
                    format!("`{name}` has no type parameters of its own; remove `<…>` (spec §8.1)"),
                );
            }
            return (sig, Vec::new());
        }
        let bare;
        let seg = match seg {
            Some(s) => s,
            None => {
                bare = PathSegment {
                    span,
                    name: Ident { name: name.to_owned(), span },
                    generics: Vec::new(),
                };
                &bare
            }
        };
        self.solve_call(&sig, seg, args, span, name, false, None)
    }

    /// Does the type chosen for a parameter satisfy the parameter's bounds (spec §8.1)? Each
    /// one it does not is reported, and the answer is `false`.
    ///
    /// The bounds are written in terms of the parameter, so `T: Mul` is `T: Mul<T>`; when
    /// `T` is solved to `Vec3` the obligation becomes `Mul<Vec3>`, which is why the bound is
    /// substituted before it is checked, with every parameter the call solved, so a bound
    /// naming another, `B: From<A>`, is checked against what `A` was solved to.
    pub(super) fn check_bounds(
        &mut self,
        def: &ParamDef,
        chosen: &Ty,
        solved: &HashMap<u32, Ty>,
        span: Span,
    ) -> bool {
        if chosen.is_wildcard() {
            return true;
        }
        if def.param.pack {
            return self.check_pack_bounds(def, chosen, solved, span);
        }
        // A plain parameter is never a view, so its body may store one anywhere; only a
        // `view` parameter may be given a view (spec §6.7, D-0093).
        if !def.param.view && self.cx.table.stored_as_view(chosen) {
            let shown = self.cx.name_of(chosen);
            let p = def.name();
            self.cx.error_help(
                codes::REF_IN_FIELD,
                span,
                format!(
                    "`{shown}` {}, and `{p}` is not a `view` parameter",
                    self.cx.table.stored_view_word(chosen)
                ),
                if self.cx.table.placed_as_view(chosen) {
                    "a view given where it could be stored"
                } else {
                    "a reference given where it could be stored"
                },
                format!(
                    "a view lives only where a reference does, and a value of `{p}` may be \
                     stored in a container or a field; keep the view in a local, or declare \
                     the parameter `view {p}` where it is only passed on (spec §6.7)"
                ),
            );
            return false;
        }
        let mut ok = true;
        let mut map = solved.clone();
        map.insert(def.param.id, chosen.clone());
        for bound in &def.bounds {
            let wanted = TraitRef {
                trait_sym: bound.trait_sym,
                args: bound.args.iter().map(|a| ty::substitute(a, &map)).collect(),
                span: bound.span,
            };
            if self.satisfies(chosen, &wanted) {
                continue;
            }
            let t = self.cx.name_of(chosen);
            let shown = self.cx.trait_ref_name(&wanted);
            let p = def.name();
            // `ref A`'s bound is the language's, and nothing implements it by hand.
            if Some(bound.trait_sym) == self.cx.table.reference_trait {
                self.cx.error_help(
                    codes::UNSATISFIED_BOUND,
                    span,
                    format!("`{p}` is a `ref` parameter, and `{t}` is not a reference"),
                    format!("`ref {p}` takes a `&T` or a `&mut T`"),
                    format!(
                        "give it `&{t}` to read or `&mut {t}` to write: the body is checked once \
                         for both, with `{p}::Target` the `{t}` (spec §22.8)"
                    ),
                );
                ok = false;
                continue;
            }
            // A type the language provides has no module for an `impl` to live in, so the
            // way to give it a trait is a struct around it (spec §7.6).
            let help = if let Some(base) = self.cx.table.not_inherited_from(chosen, bound.trait_sym)
            {
                self.not_inherited_help(chosen, bound.trait_sym, base)
            } else if self.trait_out_of_reach(bound.trait_sym) {
                self.out_of_reach_help(bound.trait_sym)
            } else if let Some(which) = self.cx.table.crossing_of(bound.trait_sym) {
                // Worked out from the fields, so no `impl` gives it: say what stands in the way.
                let why = self
                    .cx
                    .table
                    .crossing_blocker(chosen, which)
                    .map(|b| format!("{}: ", self.cx.describe_blocker(&b)))
                    .unwrap_or_default();
                format!(
                    "{why}a type is `{shown}` exactly when everything it holds is, and a raw \
                     pointer that is not `own`, a view, an `Rc` or a value whose drop is the main \
                     thread's never is; share through a `Mutex` or an atomic instead (spec §22.2)"
                )
            } else if chosen.named().is_some() {
                format!("implement it: `impl {shown} for {t} {{ … }}` (spec §7.6)")
            } else {
                format!(
                    "`{t}` is built in, and implements only what the language gives it; wrap \
                     it in a struct that implements `{shown}` (spec §7.6)"
                )
            };
            self.cx.error_help(
                codes::UNSATISFIED_BOUND,
                span,
                format!("`{t}` does not implement `{shown}`"),
                format!("`{p}` is bounded by `{shown}`"),
                help,
            );
            ok = false;
        }
        ok
    }

    /// Is this trait private to another module, so this one cannot implement it? `std` keeps
    /// what an `Atomic` can hold that way (spec §22.9).
    pub(super) fn trait_out_of_reach(&self, tr: SymbolId) -> bool {
        let s = self.cx.res.symbol(tr);
        !dz_resolve::visible_from(s.vis, s.module, self.cx.module)
    }

    /// The help for a bound on such a trait, in place of telling the program to implement it.
    pub(super) fn out_of_reach_help(&self, tr: SymbolId) -> String {
        format!(
            "`{}` is private to the module that declares it, which decides what implements it; \
             use one of those types",
            self.cx.res.symbol(tr).name
        )
    }

    /// Does `t` satisfy `wanted`, directly or through a supertrait chain (spec §7.6)?
    ///
    /// A `Ty::Param` satisfies a bound its own bounds already provide, which is what lets a
    /// generic body call another generic function: `fn a<T: Ord>` may call `fn b<U: Ord>`
    /// with its own `T`.
    pub(super) fn satisfies(&self, t: &Ty, wanted: &TraitRef) -> bool {
        self.cx.table.implements(t, wanted)
    }

    /// What `t` is known to implement: a parameter's bounds, or the traits the `impl`s that
    /// apply to it implement (spec §7.6).
    pub(super) fn declared_traits_of(&self, t: &Ty) -> Vec<TraitRef> {
        if ty::is_abstract(t) {
            self.cx.table.abstract_bounds(t)
        } else {
            self.cx.table.traits_of(t)
        }
    }

    /// The declaration a path's *owner* segment names: the item itself for `f`, and the
    /// type or module member for `Type::Variant` and `module::f`.
    /// `Head::query` where `Head` names a type (spec §5.5). `None` when `Head` is not a type,
    /// or is a type whose own member of that name should win.
    pub(super) fn path_type_query(
        &mut self,
        head: &PathSegment,
        q: &Ident,
    ) -> Option<(Ty, hir::ExprKind)> {
        let name = &head.name.name;
        let is_param = self.cx.param_in_scope(name).is_some();
        // `Self` is a declared type where it is one, and what implements the trait in a trait.
        let own = match name.as_str() {
            "Self" => self.path_symbol(&Path { span: head.span, segments: vec![head.clone()] }),
            _ => None,
        };
        let is_builtin = own.is_none() && crate::builtin_type(name).is_some();
        if !is_param && !is_builtin {
            // A declared type answers only if it has no member of that name.
            let sym = match own {
                Some(sym) => sym,
                None => self.cx.res.lookup_in_file(self.cx.module, self.cx.file, name)?,
            };
            let symbol = self.cx.res.symbol(sym);
            let is_type =
                matches!(symbol.kind, SymbolKind::Struct | SymbolKind::Union | SymbolKind::Enum);
            if !is_type
                || symbol.member(&q.name).is_some()
                || hir::TypeQuery::from_name(&q.name).is_none()
            {
                return None;
            }
        }
        let path = Path { span: head.span, segments: vec![head.clone()] };
        let ty = self.cx.lower_type(&Type { span: head.span, kind: TypeKind::Path(path) });
        let ty = self.subst(&ty);
        match hir::TypeQuery::from_name(&q.name) {
            Some(query) => Some((query.result(), hir::ExprKind::TypeQuery { ty, query })),
            // A type an error is about already, `Self::new()` outside one (invariant 6).
            None if ty == Ty::Error => Some((Ty::Error, hir::ExprKind::Error)),
            None => {
                let shown = self.cx.name_of(&ty);
                let suggestion =
                    dz_resolve::closest(&q.name, dz_resolve::TYPE_QUERIES.iter().copied());
                let mut d = Diagnostic::error(
                    codes::NO_SUCH_FIELD,
                    format!("`{shown}` has no compile-time query `{}`", q.name),
                )
                .at(self.cx.file, q.span, "unknown query");
                d = d.with_help(match suggestion {
                    Some(s) => format!("did you mean `{s}`? (spec §5.5)"),
                    None => format!(
                        "a type answers {} (spec §5.5)",
                        dz_resolve::TYPE_QUERIES
                            .iter()
                            .map(|q| format!("`{q}`"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                });
                self.cx.diags.push(d);
                Some((Ty::Error, hir::ExprKind::Error))
            }
        }
    }

    /// `typeof<T>()`: `T`'s `Type` (spec §13.1). A generic struct or union written without
    /// arguments is the generic itself, which only here may be written so.
    pub(super) fn typeof_call(
        &mut self,
        e: &Expr,
        seg: &PathSegment,
        args: &[Expr],
        span: Span,
    ) -> Checked {
        let std = self.cx.res.prelude;
        let Some(type_sym) = self.cx.res.lookup(std, "Type") else {
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };
        let off = self.cx.ws.module(self.cx.ws.root).build.type_info == dz_project::TypeInfo::None;
        if off {
            self.cx.error_help(
                codes::REFLECTION_DISABLED,
                span,
                "`typeof` needs the type table, and this build has none",
                "reflection is turned off",
                "set `type_info = \"used\"` under `[build]` in dazzle.toml (spec §13.2)",
            );
        } else if seg.generics.len() != 1 || !args.is_empty() {
            self.cx.error_help(
                codes::WRONG_ARG_COUNT,
                span,
                "`typeof` takes one type and no arguments",
                "not the form this call has",
                "write `typeof<T>()` (spec §13.1)",
            );
        } else {
            let (ty, open) = match self.open_generic(&seg.generics[0]) {
                Some(sym) => (Ty::plain(sym), true),
                None => {
                    let ty = self.cx.lower_type(&seg.generics[0]);
                    (self.subst(&ty), false)
                }
            };
            let kind = hir::ExprKind::Reflect { ty, open };
            return self.mk(e, Ty::plain(type_sym), kind);
        }
        for a in args {
            self.expr(a, None);
        }
        self.mk(e, Ty::Error, hir::ExprKind::Error)
    }

    /// The generic `typeof<List>()` names: a generic struct or union written with no
    /// arguments (spec §13.1). Anything else is a type, lowered as one anywhere is.
    fn open_generic(&self, t: &Type) -> Option<SymbolId> {
        let TypeKind::Path(path) = &t.kind else { return None };
        if path.segments.iter().any(|s| !s.generics.is_empty()) {
            return None;
        }
        let head = &path.segments.first()?.name.name;
        if path.segments.len() == 1 && self.cx.param_in_scope(head).is_some() {
            return None;
        }
        let (sym, used) = self.path_head(path)?;
        let kind = self.cx.res.symbol(sym).kind;
        let generic = used == path.segments.len()
            && matches!(kind, SymbolKind::Struct | SymbolKind::Union)
            && !self.cx.table.type_params(sym).is_empty();
        generic.then_some(sym)
    }

    /// `std`'s own `dz_type_row(index)`: the type table's entry, which is static storage
    /// (spec §13.5).
    pub(super) fn type_row_call(&mut self, e: &Expr, args: &[Expr]) -> Checked {
        let std = self.cx.res.prelude;
        let (Some(row), [index]) = (self.cx.res.lookup(std, "TypeRow"), args) else {
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };
        let want = Ty::Int(IntTy::U32);
        let c = self.expr(index, Some(&want));
        self.expect(&want, &c.ty, index.span);
        let kind = hir::ExprKind::Builtin { name: "dz_type_row".to_owned(), args: vec![c.id] };
        self.mk(e, Ty::reference(false, Ty::plain(row)), kind)
    }

    /// `sizeof(T)` / `alignof(T)`: the argument is a type, so it is lowered as one.
    pub(super) fn type_argument_query(
        &mut self,
        name: &str,
        arg: &Expr,
    ) -> Option<(Ty, hir::ExprKind)> {
        let query = match name {
            "sizeof" => hir::TypeQuery::Size,
            "alignof" => hir::TypeQuery::Align,
            _ => hir::TypeQuery::CountedAcrossThreads,
        };
        if let ExprKind::Type(t) = &arg.kind {
            let ty = self.cx.lower_type(t);
            let ty = self.subst(&ty);
            return Some((query.result(), hir::ExprKind::TypeQuery { ty, query }));
        }
        let ExprKind::Path(tp) = &arg.kind else { return None };
        // A value is not a type: `sizeof(x)` for a local `x` is a mistake worth naming,
        // since it would otherwise lower to nothing and be accepted in silence.
        if tp.segments.len() == 1 && self.local(&tp.segments[0].name.name).is_some() {
            let v = tp.segments[0].name.name.clone();
            let ty = self.local(&v).map(|l| l.ty.clone()).unwrap_or(Ty::Error);
            let ty = self.cx.name_of(&ty);
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                arg.span,
                format!("`{name}` takes a type, and `{v}` is a value"),
                "not a type",
                format!("`{v}` is a `{ty}`, so write `{name}({ty})` (spec §5.5)"),
            );
            return Some((Ty::Error, hir::ExprKind::Error));
        }
        let ty = self.cx.lower_type(&Type { span: tp.span, kind: TypeKind::Path(tp.clone()) });
        let ty = self.subst(&ty);
        Some((query.result(), hir::ExprKind::TypeQuery { ty, query }))
    }
}

/// `..xs` as an argument: parsed as a range with no start, and a spread wherever a variadic
/// parameter takes it (spec §7.2).
pub(super) fn spread(e: &Expr) -> Option<&Expr> {
    match &e.kind {
        ExprKind::Range { start: None, end: Some(inner), inclusive: false } => Some(inner),
        _ => None,
    }
}

/// What a pointer or reference points at.
pub(super) fn pointee(t: &Ty) -> Option<&Ty> {
    match t {
        Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => Some(inner),
        _ => None,
    }
}

/// Match a declaration's type against a concrete one, solving for generic parameters
/// (spec §8.1).
///
/// Structural and one-pass. Where the two shapes disagree it simply stops looking rather
/// than reporting: the argument is checked against the solved signature afterwards, and
/// that check produces a diagnostic phrased in terms of the types the user wrote. A
/// parameter already solved is not overwritten — the first argument that determines it
/// wins, and a later disagreement surfaces as an ordinary mismatch on that argument.
pub(super) fn unify(pattern: &Ty, actual: &Ty, out: &mut HashMap<u32, Ty>) {
    match (pattern, actual) {
        (Ty::Param(p), _) => {
            if !actual.is_wildcard() {
                out.entry(p.id).or_insert_with(|| actual.clone());
            }
        }
        (
            Ty::Ptr { inner: a, .. } | Ty::OwnPtr { inner: a, .. },
            Ty::Ptr { inner: b, .. } | Ty::OwnPtr { inner: b, .. },
        ) => unify(a, b, out),
        // `&T` also matches a `&mut U`, since `&mut U` may be passed where `&U` is wanted.
        (Ty::Ref { inner: a, .. }, Ty::Ref { inner: b, .. }) => unify(a, b, out),
        (Ty::Optional(a), Ty::Optional(b)) => unify(a, b, out),
        (Ty::Fallible(a), Ty::Fallible(b)) => unify(a, b, out),
        (Ty::Range(a), Ty::Range(b)) => unify(a, b, out),
        // A slice parameter also matches a fixed array, which coerces to one (§5.3).
        (Ty::Slice { elem: a, .. }, Ty::Slice { elem: b, .. } | Ty::Array { elem: b, .. }) => {
            unify(a, b, out)
        }
        // And so does a reference to one, `&names` for a `&[]T` (T-0581).
        (Ty::Slice { elem: a, .. }, Ty::Ref { inner, .. })
            if matches!(&**inner, Ty::Array { .. }) =>
        {
            if let Ty::Array { elem: b, .. } = &**inner {
                unify(a, b, out)
            }
        }
        (Ty::Array { elem: a, .. }, Ty::Array { elem: b, .. }) => unify(a, b, out),
        (Ty::Tuple(a), Ty::Tuple(b)) => unify_list(a, b, out),
        (Ty::Named { sym: a, args: xs }, Ty::Named { sym: b, args: ys }) if a == b => {
            unify_list(xs, ys, out)
        }
        (Ty::Fn { params: ps, ret: r1, .. }, Ty::Fn { params: qs, ret: r2, .. }) => {
            unify_list(ps, qs, out);
            unify(r1, r2, out);
        }
        _ => {}
    }
}

/// The parameters a function has as a value: its signature's, with a pack parameter's
/// tuple, `(..T)`, standing as the `..T` it holds, since C++ takes one argument per element
/// (spec §8.7).
pub(super) fn value_params(sig: &FnSig) -> Vec<Ty> {
    let mut out = Vec::with_capacity(sig.params.len());
    for (i, p) in sig.params.iter().enumerate() {
        match &p.ty {
            Ty::Tuple(parts) if sig.pack_param() == Some(i) => out.extend(parts.iter().cloned()),
            t => out.push(t.clone()),
        }
    }
    out
}

/// [`unify`] over two lists of types, element by element. A pack in the pattern, `..T`,
/// takes whatever the actual list has between the elements before it and those after it,
/// as the tuple of them (spec §8.7): `(i32, ..T)` against `(i32, f32, bool)` makes `T` the
/// pack `f32, bool`.
fn unify_list(ps: &[Ty], qs: &[Ty], out: &mut HashMap<u32, Ty>) {
    let Some((at, pack)) = ty::pack_in(ps) else {
        if ps.len() == qs.len() {
            for (x, y) in ps.iter().zip(qs) {
                unify(x, y, out);
            }
        }
        return;
    };
    let after = ps.len() - at - 1;
    if qs.len() < at + after {
        return;
    }
    for (x, y) in ps[..at].iter().zip(qs) {
        unify(x, y, out);
    }
    for (x, y) in ps[at + 1..].iter().zip(&qs[qs.len() - after..]) {
        unify(x, y, out);
    }
    let middle = &qs[at..qs.len() - after];
    if middle.iter().any(Ty::is_wildcard) {
        return;
    }
    // `..R` over the pack: each type of the list matched against `R`, the element solved
    // from each, `fn(..A?)` against `fn(i32?, f64?)` making `A` the pack `i32, f64`.
    if let Ty::Each(e) = &ps[at] {
        let element = e.pack.element().id;
        let mut parts = Vec::with_capacity(middle.len());
        for y in middle {
            let mut one = HashMap::new();
            unify(&e.ty, y, &mut one);
            let Some(part) = one.remove(&element) else { return };
            for (k, v) in one {
                out.entry(k).or_insert(v);
            }
            parts.push(part);
        }
        out.entry(pack.id).or_insert_with(|| Ty::Tuple(parts));
        return;
    }
    out.entry(pack.id).or_insert_with(|| Ty::Tuple(middle.to_vec()));
}

/// A trait method's signature as seen through one implementer (spec §7.6).
///
/// A trait writes `Self` for "the implementing type", so reading `Eq::eq` off a `T: Eq`
/// means `fn eq(&self, rhs: &T) -> bool`. Nothing else in the signature changes.
pub(crate) fn instantiate_self(sig: &FnSig, self_ty: &Ty) -> FnSig {
    let empty = HashMap::new();
    let sub = |t: &Ty| ty::substitute_with(t, &empty, Some(self_ty));
    FnSig {
        params: sig
            .params
            .iter()
            .map(|p| crate::ParamSig {
                name: p.name.clone(),
                ty: sub(&p.ty),
                has_default: p.has_default,
                caller_default: p.caller_default.clone(),
                c_cast: p.c_cast.clone(),
                tie: p.tie.clone(),
                into: p.into.clone(),
                ty_span: p.ty_span,
                nonnull: p.nonnull,
                frees: p.frees,
                span_len: p.span_len.clone(),
            })
            .collect(),
        ret: sub(&sig.ret),
        ..sig.clone()
    }
}
