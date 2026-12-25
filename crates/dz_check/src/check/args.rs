//! A call's arguments: by position, by name, and a variadic's (spec §7.2).

use super::*;

impl Body<'_, '_> {
    /// Check a call's arguments against a signature, returning the nodes built for them.
    pub(super) fn check_args(
        &mut self,
        sig: &FnSig,
        args: &[Expr],
        span: Span,
        name: &str,
    ) -> Vec<hir::ExprId> {
        // Every call a program writes comes here, so this is where a call that needs the
        // main thread is seen (spec §22.5).
        self.note_main_thread_call(span, sig, name);
        if let Some(at) = sig.pack_param() {
            return self.check_pack_args(sig, at, args, span, name);
        }
        if let Some(at) = sig.variadic {
            return self.check_variadic_args(sig, at, args, span, name);
        }
        if self.has_tuple_spread(args) {
            return self.check_spread_args(sig, args, span, name);
        }
        if args.iter().any(|a| matches!(a.kind, ExprKind::Named { .. })) {
            return self.check_named_call(sig, args, span, name);
        }
        let required = sig.required();
        let total = sig.params.len();
        if args.len() < required || args.len() > total {
            let got = args.len();
            let expected = if required == total {
                format!("{required} {}", plural(required, "argument"))
            } else {
                format!("{required} to {total} arguments")
            };
            self.cx.error(
                codes::WRONG_ARG_COUNT,
                span,
                format!("`{name}` expects {expected}, found {got}"),
                "wrong number of arguments",
            );
        }
        let mut ids = Vec::with_capacity(args.len());
        for (a, p) in args.iter().zip(&sig.params) {
            ids.push(self.param_arg(sig, p, a, name));
        }
        for a in args.iter().skip(sig.params.len()) {
            ids.push(self.expr(a, None).id);
        }
        ids
    }

    /// One argument `a` of a call of `name`, checked as its parameter `p` takes it.
    fn param_arg(&mut self, sig: &FnSig, p: &crate::ParamSig, a: &Expr, name: &str) -> hir::ExprId {
        // C says this pointer is never null, and may read it without looking: `null`
        // is undefined behaviour there (spec §15.2, T-0378).
        if p.nonnull && matches!(a.kind, ExprKind::Null) {
            self.cx.error_help(
                codes::NULL_TO_NONNULL,
                a.span,
                format!("`{name}` says its `{}` is never null", p.name),
                "`null` where C wants a pointer",
                "the header marks the parameter `nonnull` or `_Nonnull`, so C reads it \
                 without checking; pass a pointer to something (spec §15.2)",
            );
        }
        let want = self.subst(&p.ty);
        let id = self.argument(a, &want);
        if let Some(why) = &sig.text_unsafe {
            if matches!(want, Ty::CStr | Ty::RawCStr) && !self.static_text(a, id) {
                let lives = "A literal, a `const &cstr` or a recipe's `static_text` lives as \
                             long as the program and is safe to pass";
                let help = match why {
                    ForeignUnsafe::Unvouched { recipe } => format!(
                        "C is given a pointer to the text, and `[cpp.libs.{recipe}]` does \
                         not say whether `{name}` keeps it past the call; this text dies \
                         before the program does. Once you know, write `keeps = […]` in \
                         that recipe naming the functions that keep a pointer, `keeps = []` \
                         if none do; or wrap this call in `unsafe {{ … }}`. {lives} \
                         (spec §15.2)"
                    ),
                    ForeignUnsafe::Keeps { recipe } => format!(
                        "`[cpp.libs.{recipe}]` lists `{name}` in `keeps`: it holds the \
                         pointer to this text past the call, and the text dies before the \
                         program does. Pass text that lives as long as the program, or \
                         wrap the call in `unsafe {{ … }}` and keep the text alive as long \
                         as C uses it. {lives} (spec §15.2)"
                    ),
                };
                self.require_unsafe_because(
                    a.span,
                    &format!("passing this text to `{name}`"),
                    help,
                );
            }
        }
        id
    }

    /// A call that passes arguments by name, `draw(x: 1, y: 2, color: RED)` (spec §7.2):
    /// those by position first, then those by name in any order; a parameter with a default
    /// may be left out anywhere. The arguments are checked in the order they are written,
    /// which is the order they run in, and passed in the order of the parameters; a default
    /// left out runs after every argument given.
    fn check_named_call(
        &mut self,
        sig: &FnSig,
        args: &[Expr],
        span: Span,
        name: &str,
    ) -> Vec<hir::ExprId> {
        let total = sig.params.len();
        // Each parameter's argument: where it is written, and what it was checked as.
        let mut given: Vec<Option<(usize, hir::ExprId)>> = vec![None; total];
        let mut named_yet = false;
        let mut too_many = false;
        // A call refused for how it names or places an argument is not also told what it
        // left out: that is most often the argument it got wrong.
        let mut refused = false;
        for (w, a) in args.iter().enumerate() {
            let ExprKind::Named { name: pname, value } = &a.kind else {
                if named_yet {
                    refused = true;
                    self.cx.error_help(
                        codes::BAD_NAMED_ARG,
                        a.span,
                        "an argument without a name after one with a name",
                        "positional argument after a named one",
                        "arguments passed by position come first, then those passed by name: \
                         pass this one before them, or by name (spec §7.2)",
                    );
                    self.expr(a, None);
                } else if w >= total {
                    refused = true;
                    if !too_many {
                        too_many = true;
                        self.cx.error(
                            codes::WRONG_ARG_COUNT,
                            a.span,
                            format!(
                                "`{name}` takes {total} {}, and this passes more by position",
                                plural(total, "argument")
                            ),
                            "one too many",
                        );
                    }
                    self.expr(a, None);
                } else {
                    let id = self.param_arg(sig, &sig.params[w], a, name);
                    given[w] = Some((w, id));
                }
                continue;
            };
            named_yet = true;
            let k = sig.params.iter().position(|p| p.name == pname.name);
            if let Some(k) = k.filter(|&k| unnamed_in_c(sig, k)) {
                refused = true;
                self.cx.error_help(
                    codes::BAD_NAMED_ARG,
                    pname.span,
                    format!("`{name}`'s header gives its parameter `{}` no name", pname.name),
                    "a parameter C does not name",
                    format!(
                        "`{}` is what Dazzle calls it, so that it can be shown; pass it by \
                         position, as argument {} (spec §7.2, §15.2)",
                        pname.name,
                        k + 1
                    ),
                );
                self.expr(value, None);
                continue;
            }
            let Some(k) = k else {
                let names: Vec<String> = (0..total)
                    .filter(|&k| !sig.params[k].name.is_empty() && !unnamed_in_c(sig, k))
                    .map(|k| format!("`{}`", sig.params[k].name))
                    .collect();
                let help = if names.is_empty() {
                    format!(
                        "`{name}`'s parameters have no names: pass them by position (spec §7.2)"
                    )
                } else {
                    format!("`{name}` takes {} (spec §7.2)", names.join(", "))
                };
                refused = true;
                self.cx.error_help(
                    codes::BAD_NAMED_ARG,
                    pname.span,
                    format!("`{name}` has no parameter `{}`", pname.name),
                    "no such parameter",
                    help,
                );
                self.expr(value, None);
                continue;
            };
            let id = self.param_arg(sig, &sig.params[k], value, name);
            self.hir.mark_label(id, k, pname);
            if let Some((before, _)) = given[k] {
                refused = true;
                let by = if matches!(args[before].kind, ExprKind::Named { .. }) {
                    "already passed by name"
                } else {
                    "already passed by position"
                };
                self.cx.error(
                    codes::BAD_NAMED_ARG,
                    pname.span,
                    format!("`{}` is passed twice", pname.name),
                    by,
                );
                continue;
            }
            given[k] = Some((w, id));
        }
        let missing: Vec<String> = (0..total)
            .filter(|&k| given[k].is_none() && !sig.params[k].has_default)
            .map(|k| format!("`{}`", sig.params[k].name))
            .collect();
        if !missing.is_empty() && !refused {
            let first = sig.params[(0..total)
                .find(|&k| given[k].is_none() && !sig.params[k].has_default)
                .unwrap_or(0)]
            .name
            .clone();
            self.cx.error_help(
                codes::WRONG_ARG_COUNT,
                span,
                format!("`{name}` needs {}", missing.join(" and ")),
                format!("no `{first}`"),
                format!(
                    "{} no default: pass {} by position or by name, `{first}: …` (spec §7.2)",
                    if missing.len() == 1 { "it has" } else { "they have" },
                    if missing.len() == 1 { "it" } else { "each" },
                ),
            );
        }
        // Passed in parameter order, up to the last one given; one left out between is its
        // default, written where the call is.
        let end = given.iter().rposition(Option::is_some).map_or(0, |l| l + 1);
        let mut ids = Vec::with_capacity(end);
        let mut written: Vec<(usize, u32)> = Vec::with_capacity(end);
        for (k, g) in given.iter().enumerate().take(end) {
            match g {
                Some((w, id)) => {
                    ids.push(*id);
                    written.push((*w, k as u32));
                }
                None => {
                    let ty = self.subst(&sig.params[k].ty);
                    let kind = if sig.params[k].has_default {
                        hir::ExprKind::DefaultArg(k)
                    } else {
                        hir::ExprKind::Error
                    };
                    let ty = if sig.params[k].has_default { ty } else { Ty::Error };
                    ids.push(self.hir.expr(span, ty, kind).id);
                    written.push((usize::MAX, k as u32));
                }
            }
        }
        // The order they run in: as written, and the defaults after them, in theirs.
        written.sort_by_key(|&(w, k)| (w, k));
        let order: Vec<u32> = written.into_iter().map(|(_, k)| k).collect();
        if order.iter().enumerate().any(|(i, &k)| i as u32 != k) {
            self.hir.mark_arg_order(ids.clone(), order);
        }
        ids
    }

    /// A value stored into an `own` field, which frees what it holds: it must be a pointer
    /// nothing else owns, or two owners free it. That is `null`, the result of a function its
    /// recipe lists in `owns`, or another `own` handed over by a call, `take(&mut …)` or
    /// `replace(&mut …, …)`. Anything else, a copy of another owner or a getter's result
    /// its library still owns, needs `unsafe` (spec §6.3, T-0616).
    pub(super) fn own_store(&mut self, want: &Ty, value: &Expr, id: hir::ExprId) {
        if !matches!(want, Ty::OwnPtr { .. }) || self.owned_value(value, id) {
            return;
        }
        self.require_unsafe_because(
            value.span,
            "storing this pointer in an `own` field",
            "an `own` field frees what it holds, so it takes only a pointer nothing else owns: \
             `null`, the result of a function its recipe lists in `owns`, or another `own` \
             handed over with `take(&mut …)` or `replace(&mut …, …)`. A pointer something else \
             still owns, such as another owner's or a getter's result, would be freed twice: \
             keep it as a plain `^T`, which frees nothing, or write the store in `unsafe { … }` \
             where you take ownership yourself (spec §6.3)"
                .to_owned(),
        );
    }

    /// Whether `value`, checked as `id`, is a pointer nothing else owns (`own_store`).
    fn owned_value(&self, value: &Expr, id: hir::ExprId) -> bool {
        // What an `unsafe { … }` gives is taken on its writer's word.
        if matches!(value.kind, ExprKind::Null | ExprKind::Unsafe(_)) {
            return true;
        }
        self.owned_hir(id)
    }

    fn owned_hir(&self, id: hir::ExprId) -> bool {
        match self.hir.kind(id) {
            hir::ExprKind::Null => true,
            // A conversion the checker put in changes the pointer's type, not its owner.
            hir::ExprKind::Cast { operand, explicit: false } => self.owned_hir(*operand),
            // `take` and `replace` hand over an `own` and leave its place empty, and a C
            // function `owns` lists makes what it returns.
            hir::ExprKind::Call { callee: hir::Callee::Fn { sym, .. }, .. } => {
                let s = self.cx.res.symbol(*sym);
                let handed_over = Some(s.module) == self.cx.table.std_module
                    && matches!(s.name.as_str(), "take" | "replace")
                    && matches!(self.hir.ty(id), Ty::OwnPtr { .. });
                handed_over
                    || matches!(self.cx.table.get(*sym), Some(ItemSig::Fn(sig)) if sig.owns_result)
            }
            _ => false,
        }
    }

    /// Whether the text passed as `a`, checked as `id`, lives as long as the program: a
    /// literal, or a `const &cstr` or `const &str`, which a recipe's `static_text` returns
    /// (spec §5.3, §15.1). Text from a `String` or a `&cstr` view does not (T-0615).
    fn static_text(&self, a: &Expr, id: hir::ExprId) -> bool {
        matches!(a.kind, ExprKind::Str(_) | ExprKind::RawStr(_))
            || matches!(self.hir.ty(id), Ty::ConstCStr | Ty::ConstStr)
    }

    /// One argument, checked against its parameter's type: as it is when it is one, and
    /// otherwise converted through its type's `ImplicitAs<want>` (spec §7.2, §7.6).
    pub(super) fn argument(&mut self, a: &Expr, want: &Ty) -> hir::ExprId {
        let c = self.expr(a, Some(want));
        if let Some(converted) = self.implicit_as(&c, want, a) {
            return converted;
        }
        self.expect(want, &c.ty, a.span);
        c.id
    }

    /// A call of `fn f(a: A, xs: ..T)` (spec §7.2): the fixed arguments as usual, then every
    /// remaining argument a `T`, gathered into one array on the caller's stack that the
    /// parameter views as a `[]T`. `f(a, ..xs)` passes the slice `xs` itself instead. So the
    /// call always has exactly one argument per parameter, and nothing past checking sees a
    /// variadic call as anything but an array passed where a slice is wanted.
    fn check_variadic_args(
        &mut self,
        sig: &FnSig,
        fixed: usize,
        args: &[Expr],
        span: Span,
        name: &str,
    ) -> Vec<hir::ExprId> {
        let split = args
            .iter()
            .position(|a| matches!(a.kind, ExprKind::Named { .. }))
            .unwrap_or(args.len());
        let (args, named) = args.split_at(split);
        let mut ids = self.variadic_positional(sig, fixed, args, span, name);
        // A call already reported short of its variadic slice has no place for the rest.
        let complete = ids.len() == fixed + 1;
        self.named_args(sig, fixed, named, span, name, complete.then_some(&mut ids));
        ids
    }

    fn variadic_positional(
        &mut self,
        sig: &FnSig,
        fixed: usize,
        args: &[Expr],
        span: Span,
        name: &str,
    ) -> Vec<hir::ExprId> {
        let required = sig.params[..fixed].iter().filter(|p| !p.has_default).count();
        let supplied_fixed = args.len().min(fixed);
        if args.len() < required {
            let got = args.len();
            self.cx.error(
                codes::WRONG_ARG_COUNT,
                span,
                format!(
                    "`{name}` expects at least {required} {}, found {got}",
                    plural(required, "argument")
                ),
                "wrong number of arguments",
            );
        }
        let mut ids = Vec::with_capacity(sig.params.len());
        for (a, p) in args.iter().zip(&sig.params[..fixed]) {
            let want = self.subst(&p.ty);
            ids.push(self.argument(a, &want));
        }
        // Defaulted fixed parameters the call left out are filled in by codegen as for any
        // call; the variadic slice after them has to be passed, so a call that gives no
        // variadic arguments cannot also skip a default in front of it.
        if supplied_fixed < fixed {
            if ids.len() < required {
                return ids;
            }
            self.cx.error_help(
                codes::BAD_VARIADIC,
                span,
                format!("`{name}` needs its defaulted arguments written out here"),
                "defaults before a variadic parameter",
                "a default in front of `..` cannot be skipped: pass it, and then the variadic \
                 arguments (spec §7.2)",
            );
            return ids;
        }

        let slice_ty = self.subst(&sig.params[fixed].ty);
        let elem = match &slice_ty {
            Ty::Slice { elem, .. } => (**elem).clone(),
            _ => Ty::Error,
        };
        let rest = &args[fixed..];
        // `f(..xs)`: the caller's slice, passed as it is.
        if let [only] = rest {
            if let Some(inner) = spread(only).filter(|_| {
                self.expansion(only).is_none() && self.mixed_pack_tuples(only).is_none()
            }) {
                let c = self.expr(inner, Some(&slice_ty));
                if !c.ty.is_wildcard()
                    && !matches!(c.ty.peeled_refs(), Ty::Slice { .. } | Ty::Array { .. })
                {
                    let n = self.cx.name_of(&c.ty);
                    self.cx.error_help(
                        codes::BAD_VARIADIC,
                        only.span,
                        format!("`..` spreads a slice or an array, not `{n}`"),
                        "not a sequence",
                        "pass the values one by one, or spread a `[]T` (spec §7.2)",
                    );
                } else {
                    self.expect(&slice_ty, c.ty.peeled_refs(), inner.span);
                }
                ids.push(self.lent_array(c, inner.span));
                return ids;
            }
        }
        let mut elems = Vec::with_capacity(rest.len());
        for a in rest {
            // `..args.size()`: one element per element of a pack (spec §8.7).
            if let Some(id) = self.expand_into_slice(a, &elem) {
                elems.push(id);
                continue;
            }
            if self.refuse_mixed_packs(a, true) {
                elems.push(self.hir.expr(a.span, Ty::Error, hir::ExprKind::Error).id);
                continue;
            }
            if spread(a).is_some() {
                self.cx.error_help(
                    codes::BAD_VARIADIC,
                    a.span,
                    "a spread must be the only variadic argument",
                    "spread beside other arguments",
                    format!(
                        "`{name}(..xs)` passes a slice as it is; to add values, build the slice \
                         you want first (spec §7.2)"
                    ),
                );
                if let Some(inner) = spread(a) {
                    let _ = self.expr(inner, None);
                }
                continue;
            }
            elems.push(self.variadic_element(a, &elem));
        }
        let array_ty = if elems.is_empty() {
            slice_ty.clone()
        } else {
            Ty::Array { len: elems.len() as u64, elem: Rc::new(elem.clone()) }
        };
        let at = rest.first().map_or(span, |f| Span { start: f.span.start, end: span.end });
        ids.push(self.hir.expr(at, array_ty, hir::ExprKind::ArrayLit(elems)).id);
        ids
    }

    /// What `..xs` passes: a place holding an array is viewed, as `..xs[..]` views it, so its
    /// owner has it after the call and drops it. Passed as a value it was moved, and nothing
    /// dropped it (spec §7.2, T-1224). An array nothing holds is the statement's already.
    fn lent_array(&mut self, c: Checked, span: Span) -> hir::ExprId {
        let Ty::Array { elem, .. } = &c.ty else { return c.id };
        let place = matches!(
            self.hir.kind(c.id),
            hir::ExprKind::Local(_)
                | hir::ExprKind::Static(_)
                | hir::ExprKind::Field { .. }
                | hir::ExprKind::TupleIndex { .. }
                | hir::ExprKind::Index { .. }
                | hir::ExprKind::Deref(_)
        );
        if !place {
            return c.id;
        }
        let ty = Ty::Slice { mutable: false, elem: elem.clone() };
        let whole = hir::ExprKind::SliceRange { base: c.id, start: None, end: None };
        self.hir.expr(span, ty, whole).id
    }

    /// The arguments after a variadic call's own, which can only be passed by name —
    /// `total("a", 1, 2, scale = 10)` — since a positional one would be taken as
    /// one more variadic argument (spec §7.2). Each is pushed onto `ids` in parameter order.
    /// One left out before a later one given gets its default as a `DefaultArg`; those left
    /// out at the end are filled in by C++, as any trailing default is.
    pub(super) fn named_args(
        &mut self,
        sig: &FnSig,
        variadic: usize,
        named: &[Expr],
        span: Span,
        fname: &str,
        ids: Option<&mut Vec<hir::ExprId>>,
    ) {
        let kw = &sig.params[variadic + 1..];
        let mut given: Vec<Option<hir::ExprId>> = vec![None; kw.len()];
        for a in named {
            let ExprKind::Named { name, value } = &a.kind else {
                self.cx.error_help(
                    codes::BAD_NAMED_ARG,
                    a.span,
                    "an argument without a name after one with a name",
                    "positional argument after a named one",
                    "arguments passed by name come last — pass this one before them \
                     (spec §7.2)",
                );
                self.expr(a, None);
                continue;
            };
            let Some(k) = kw.iter().position(|p| p.name == name.name) else {
                let help = if sig.params[..=variadic].iter().any(|p| p.name == name.name) {
                    format!(
                        "`{}` comes before `{fname}`'s variadic parameter, so it is passed by \
                         position; only the parameters after it are passed by name (spec §7.2)",
                        name.name
                    )
                } else if kw.is_empty() {
                    format!("`{fname}` takes nothing by name (spec §7.2)")
                } else {
                    let names: Vec<String> = kw.iter().map(|p| format!("`{}`", p.name)).collect();
                    format!("`{fname}` takes {} by name (spec §7.2)", names.join(", "))
                };
                self.cx.error_help(
                    codes::BAD_NAMED_ARG,
                    name.span,
                    format!("`{fname}` has no parameter `{}` to pass by name", name.name),
                    "no such parameter",
                    help,
                );
                self.expr(value, None);
                continue;
            };
            let want = self.subst(&kw[k].ty);
            let c = self.argument(value, &want);
            self.hir.mark_label(c, variadic + 1 + k, name);
            if given[k].is_some() {
                self.cx.error(
                    codes::BAD_NAMED_ARG,
                    name.span,
                    format!("`{}` is passed twice", name.name),
                    "already passed",
                );
                continue;
            }
            given[k] = Some(c);
        }
        let Some(ids) = ids else { return };
        if let Some(k) = (0..kw.len()).find(|&k| given[k].is_none() && !kw[k].has_default) {
            self.cx.error_help(
                codes::BAD_NAMED_ARG,
                span,
                format!("`{fname}` needs `{}` passed by name", kw[k].name),
                format!("no `{}: …`", kw[k].name),
                format!(
                    "it comes after the variadic parameter and has no default — add `{}: …` \
                     (spec §7.2)",
                    kw[k].name
                ),
            );
            return;
        }
        let end = given.iter().rposition(Option::is_some).map_or(0, |l| l + 1);
        for (k, g) in given.iter().enumerate().take(end) {
            match g {
                Some(id) => ids.push(*id),
                None => {
                    let ty = self.subst(&kw[k].ty);
                    let index = variadic + 1 + k;
                    ids.push(self.hir.expr(span, ty, hir::ExprKind::DefaultArg(index)).id);
                }
            }
        }
    }

    /// One argument of a variadic call, checked against its element type. A value given
    /// where a read-only trait object is wanted is borrowed for the call — `log("{}", hp)`
    /// with `args: ..^Format` refers to `hp` — since arguments of different types can only
    /// share a slice through pointers (spec §7.2, §7.6).
    pub(super) fn variadic_element(&mut self, a: &Expr, elem: &Ty) -> hir::ExprId {
        let object = match elem {
            Ty::Ptr { mutable: false, inner } | Ty::Ref { mutable: false, inner } => {
                matches!(&**inner, Ty::Named { sym, .. }
                    if self.cx.res.symbol(*sym).kind == SymbolKind::Trait)
            }
            _ => false,
        };
        if object && !matches!(a.kind, ExprKind::Ref { .. }) {
            let c = self.expr(a, None);
            let is_pointer = matches!(c.ty, Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. });
            if !is_pointer && !c.ty.is_wildcard() {
                let borrowed = Ty::Ref { mutable: false, inner: Rc::new(c.ty.defaulted()) };
                let want = self.subst(elem);
                let have = self.subst(&borrowed);
                if !assignable(&want, &have) && !self.base_convertible(&want, &have) {
                    self.not_implemented_for_variadic(&want, have.peeled_refs(), a.span);
                    return c.id;
                }
                self.expect(elem, &borrowed, a.span);
                return self
                    .hir
                    .expr(
                        a.span,
                        borrowed,
                        hir::ExprKind::Ref { mutable: false, place: c.id, temporary: false },
                    )
                    .id;
            }
            self.expect(elem, &c.ty, a.span);
            return c.id;
        }
        let c = self.expr(a, Some(elem));
        self.expect(elem, &c.ty, a.span);
        c.id
    }

    /// A value given where a variadic `..&Trait` wants one of the trait's implementers,
    /// said as what is missing — `Plain` does not implement `Format` — rather than as two
    /// reference types that differ (spec §7.2, §7.6).
    fn not_implemented_for_variadic(&mut self, want: &Ty, have: &Ty, span: Span) {
        let tr = pointee(want).map(|t| self.cx.name_of(t)).unwrap_or_default();
        let shown = self.cx.name_of(have);
        let format_trait = self.cx.res.lookup(self.cx.res.prelude, "Format");
        let is_format =
            matches!(pointee(want), Some(Ty::Named { sym, .. }) if Some(*sym) == format_trait);
        let (code, help) = if is_format {
            (
                codes::NOT_FORMATTABLE,
                format!(
                    "write `impl Format for {shown}` to give it a way to be written, or format \
                     the fields you mean (spec §12.9)"
                ),
            )
        } else {
            (codes::TYPE_MISMATCH, format!("add `impl {tr} for {shown}` (spec §7.6)"))
        };
        self.cx.error_help(
            code,
            span,
            format!("`{shown}` does not implement `{tr}`"),
            format!("not a `{tr}`"),
            help,
        );
    }
}

/// Each argument of a call with the index of the parameter it is passed to: by position,
/// then by name (spec §7.2), a named one as its value. One no parameter takes is left out,
/// for checking the call to report.
pub(super) fn paired_args<'e>(sig: &FnSig, args: &'e [Expr]) -> Vec<(&'e Expr, usize)> {
    let mut out = Vec::with_capacity(args.len());
    for (i, a) in args.iter().enumerate() {
        match &a.kind {
            ExprKind::Named { name, value } => {
                if let Some(k) = sig.params.iter().position(|p| p.name == name.name) {
                    out.push((&**value, k));
                }
            }
            _ if i < sig.params.len() => out.push((a, i)),
            _ => {}
        }
    }
    out
}

/// The `_at` name of a `std` method that takes a position, for the name it had before
/// (spec §14.4, T-0649): `List::remove(i)` is `remove_at(i)`, so it cannot be read as a
/// map's `remove(key)`, which gives `none` when the key is missing.
pub(super) fn renamed_positional(owner: &str, name: &str) -> Option<&'static str> {
    Some(match (owner, name) {
        ("List", "insert") => "insert_at",
        ("List", "remove") => "remove_at",
        ("List", "swap_remove") => "swap_remove_at",
        ("List", "insert_slice") => "insert_slice_at",
        ("String", "insert") => "insert_at",
        ("String", "insert_str") => "insert_str_at",
        ("String", "remove") => "remove_at",
        _ => return None,
    })
}
