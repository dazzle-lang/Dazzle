//! A function's body as a whole: its parameters, a constructor's base and fields, what it lends (spec §7.2, §7.3).

use super::*;

impl Body<'_, '_> {
    pub(super) fn function(&mut self, f: &FnDecl, sig: &FnSig) -> BlockId {
        let self_type =
            self.self_full.clone().or_else(|| self.self_ty.map(|s| self.cx.self_type_of(s)));
        self.cx.check_ties(f, sig, self_type, self.self_ty);
        self.fallible = sig.fallible;
        self.in_unsafe_fn = sig.is_unsafe;
        // Signatures are collected before any `Self` is known, so `copy(other: &Self)`
        // arrives here still spelled `Self`. Substituting at the binding is what makes
        // `other.n` resolve to the enclosing struct's field.
        self.ret = self.subst(&self.ret.clone());
        self.push();
        if let Some(is_mut) = sig.takes_self {
            self.self_mutable = is_mut;
            // `self_type_of`, not `Ty::plain`: inside `List<T>`, `self` is a `List<T>`, and a
            // bare `List` would match nothing written with its arguments (`&mut self` where
            // a `^List<T>` is wanted).
            let self_type =
                self.self_full.clone().or_else(|| self.self_ty.map(|s| self.cx.self_type_of(s)));
            if let Some(st) = self_type {
                let id = self.bind("self", st.clone(), is_mut, LocalKind::Param, f.name.span);
                self.self_local = Some(id);
                self.self_local_ty = Some(st.clone());
                // A method body sees its struct's fields unqualified (spec §7.3). They are
                // fields, not locals, so they bind to a slot that remembers the index. An
                // implementation outside the struct's module sees only the `pub` ones.
                if let Ty::Named { sym, args } = &st {
                    let privileged = self.self_ty == Some(*sym);
                    let module = self.cx.module;
                    let fields: Vec<(usize, String, Ty)> = match self.cx.table.struct_sig(*sym) {
                        Some(s) => {
                            let tys = self.cx.table.field_types(*sym, args, &s.fields);
                            s.fields
                                .iter()
                                .zip(tys)
                                .enumerate()
                                .filter(|(_, (x, _))| match x.declared_in {
                                    // The type's own field: its methods see all of them.
                                    None => privileged || x.vis == Vis::Public,
                                    // A base's. Inheriting is not the same as being the
                                    // type, so a base's `private` field stays the base's
                                    // business; `protected` is exactly what opens one up
                                    // to a derived type (spec §4, §7.3, 18.32).
                                    Some(b) => match x.vis {
                                        Vis::Public | Vis::Protected => true,
                                        Vis::Module => self.cx.res.symbol(b).module == module,
                                        Vis::Private => false,
                                    },
                                })
                                .map(|(i, (x, t))| (i, x.name.clone(), t))
                                .collect()
                        }
                        None => Vec::new(),
                    };
                    // A constructor runs on a value at its defaults, and a reference field
                    // has none, so its opening statements bind each one (spec §6.2, §6.7).
                    if self.hir.owner_is_ctor() && self.cx.table.is_view_struct(*sym) {
                        self.unbound = fields
                            .iter()
                            .filter(|(_, _, t)| matches!(t, Ty::Ref { .. }))
                            .map(|(i, n, _)| (*i, n.clone()))
                            .collect();
                        self.binding_prefix = !self.unbound.is_empty();
                    }
                    for (index, name, ty) in fields {
                        // Through `&self`, a view's `&mut` field reads as `&`: nothing
                        // reachable through a `&` is written (spec §5.2, D-0096).
                        let ty = match read_only_view(&ty) {
                            Some(read_only) if !is_mut => {
                                self.read_only_fields.push(name.clone());
                                read_only
                            }
                            _ => ty,
                        };
                        self.bind_self_field(&name, ty, is_mut, index);
                    }
                }
            }
        }
        let pack_param = sig.pack_param();
        for (i, (p, ps)) in f.params.iter().zip(&sig.params).enumerate() {
            let ty = self.subst(&ps.ty);
            // A default on a variadic parameter was reported where the signature was built;
            // checking it against the `[]T` as well would report the one mistake twice.
            let default = p.default.as_ref().filter(|_| !p.variadic).map(|default| {
                self.in_param_default = true;
                let c = self.expr(default, Some(&ty));
                self.in_param_default = false;
                self.expect(&ty, &c.ty, default.span);
                c.id
            });
            self.hir.param_default(default);
            // A parameter is read-only unless written `mut`, which lets the body write its
            // own value: step an iterator, cut a `&str` shorter (spec §7.2). A reference is
            // never pointed elsewhere, assigning to it writes through it, so `mut` on one
            // would change nothing.
            if p.is_mut && matches!(ty, Ty::Ref { .. }) {
                let n = self.cx.name_of(&ty);
                self.cx.error_help(
                    codes::MUT_REFERENCE_PARAM,
                    p.span,
                    format!("`{}` is a reference, so `mut` changes nothing", p.name.name),
                    format!("`mut` on a `{n}`"),
                    "a reference is never pointed elsewhere: assigning to it writes through it, \
                     and `&mut` in its type is what makes that possible; remove `mut` (spec §7.2)",
                );
            }
            self.note_main_thread_value(p.name.span, &ty);
            let id = self.bind(&ps.name, ty, p.is_mut, LocalKind::Param, p.name.span);
            if pack_param == Some(i) {
                self.hir.pack_param = Some(id);
            }
        }
        // A constructor's `: Base(…)`, checked here because C++ runs it before the body
        // and its arguments see the constructor's parameters — which are in scope exactly
        // now, and go out of scope at the `pop` below (spec §7.3, 18.32).
        self.base_initialiser(f);
        let root = match &f.body {
            Some(body) => self.block(body, None).id,
            None => self.hir.block(f.name.span, Vec::new()),
        };
        self.binding_prefix = false;
        if !self.unbound.is_empty() {
            let names: Vec<String> =
                self.unbound.drain(..).map(|(_, n)| format!("`{n}`")).collect();
            let owner = self.self_ty.map(|s| self.cx.res.symbol(s).name.clone());
            let first = names[0].trim_matches('`').to_owned();
            self.cx.error_help(
                codes::REF_FIELD_UNBOUND,
                f.name.span,
                format!("this constructor does not bind {} first", names.join(", ")),
                "a reference field left with nothing to refer to",
                format!(
                    "a reference has no default, so `{}`'s constructor begins by binding \
                     each reference field, before any other statement: `{first} = …` \
                     (spec §6.7)",
                    owner.unwrap_or_default()
                ),
            );
        }
        self.require_field_values(f);
        self.check_event(f, sig);
        match *self.hir.owner() {
            BodyOwner::Copy(owner) => self.note_field_defaults(f.name.span, owner),
            // One that says it has a reason to; one that does not is asked once every body is there.
            BodyOwner::Ctor { owner, .. } if sig.main_thread => {
                self.note_field_defaults(f.name.span, owner);
            }
            _ => {}
        }
        self.settle_main_thread(f, sig);
        self.lends_within_ceiling(sig);
        self.pop();
        root
    }

    /// An implementation of a trait method, or an override, may lend only what the method it
    /// implements lends: a caller through the trait or the base places by that one's clause
    /// (spec §22.12).
    fn lends_within_ceiling(&mut self, sig: &FnSig) {
        if sig.lends.is_empty() {
            return;
        }
        let theirs: Option<(FnSig, String)> = match self.hir.owner() {
            BodyOwner::ImplMethod { imp, name } => (|| {
                let imp = self.cx.table.impls().get(*imp as usize)?;
                let theirs = self.cx.table.trait_method(&imp.trait_ref, &imp.self_ty, name)?;
                let t = self.cx.res.symbol(imp.trait_ref.trait_sym).name.clone();
                Some((theirs.clone(), format!("`{t}::{name}`")))
            })(),
            BodyOwner::Method { owner, name } if sig.dispatch == Dispatch::Override => {
                let name = name.split('#').next().unwrap_or(name);
                self.cx.table.with_bases(*owner).into_iter().skip(1).find_map(|b| {
                    let bsig = self.cx.table.struct_sig(b)?;
                    let key = bsig.overloads.get(name)?.first()?;
                    let theirs = bsig.methods.get(key)?;
                    let base = self.cx.res.symbol(b).name.clone();
                    Some((theirs.clone(), format!("`{base}::{name}`")))
                })
            }
            _ => None,
        };
        let Some((theirs, which)) = theirs else { return };
        // Each clause by position: `self`, or the parameter's index, since an implementation
        // may name its parameters differently.
        let position = |s: &FnSig, p: &dz_ast::TiePath| -> Option<Option<usize>> {
            if p.root.name == "self" {
                return Some(None);
            }
            s.params.iter().position(|q| q.name == p.root.name).map(Some)
        };
        let allowed: Vec<Option<Option<usize>>> =
            theirs.lends.iter().map(|p| position(&theirs, p)).collect();
        // One clause, one mistake, however many names it has beyond the method's.
        let extra: Vec<&dz_ast::TiePath> =
            sig.lends.iter().filter(|p| !allowed.contains(&position(sig, p))).collect();
        let Some(first) = extra.first() else { return };
        let names: Vec<String> = extra.iter().map(|p| format!("`{}`", p.root_spelling())).collect();
        self.cx.error_help(
            codes::LENDS_NOT_IN_TRAIT,
            first.span,
            format!("this lends {}, and {which} does not", names.join(", ")),
            "more than the method it implements lends",
            format!(
                "a call through {which} places what it gives by that method's clause, so it \
                 would not be on the heap; write the same `lends` on {which}, or keep this \
                 one's calls apart from a `parallel` block (spec §22.12)"
            ),
        );
    }

    /// A field a constructor does not assign is built at its default, so one with neither a
    /// declared default nor a default its type can give must be assigned, at the body's top level and
    /// before any `return` (spec §6.2). A field of a type parameter counts, since the
    /// parameter may be such a type. So must a `clone`, which begins with a value at its defaults
    /// (D-0276).
    fn require_field_values(&mut self, f: &FnDecl) {
        let Some((owner, what)) = builder(self.hir.owner()) else { return };
        let Some(body) = &f.body else { return };
        let needed: Vec<String> = fields_to_give(self.cx, self.hir.owner(), owner)
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        if needed.is_empty() {
            return;
        }
        let exit = self.hir.first_return().unwrap_or(u32::MAX);
        let single = |p: &Path| match p.segments.as_slice() {
            [seg] if seg.generics.is_empty() => Some(seg.name.name.clone()),
            _ => None,
        };
        let mut assigned = HashSet::new();
        for s in body.stmts.iter().take_while(|s| s.span.start < exit) {
            let StmtKind::Assign { target, op: AssignOp::Assign, .. } = &s.kind else { continue };
            let name = match &target.kind {
                ExprKind::Path(p) => single(p).filter(|n| {
                    matches!(self.local(n).map(|l| l.slot), Some(Slot::SelfField { .. }))
                }),
                ExprKind::Field { base, name, .. } => match &base.kind {
                    ExprKind::Path(p) if single(p).as_deref() == Some("self") => {
                        Some(name.name.clone())
                    }
                    _ => None,
                },
                _ => None,
            };
            assigned.extend(name);
        }
        let missing: Vec<String> = needed
            .into_iter()
            .filter(|n| !assigned.contains(n))
            .map(|n| format!("`{n}`"))
            .collect();
        let Some(first) = missing.first().map(|n| n.trim_matches('`').to_owned()) else { return };
        self.cx.error_help(
            codes::NO_DEFAULT_TO_BUILD,
            f.name.span,
            format!("this {what} leaves {} with no value", missing.join(", ")),
            "a field whose type has no default to build here",
            format!(
                "assign it at the top of the {what}, before any `return`: `{first} = …`, \
                 or give the field a default where it is declared (spec §6.2)"
            ),
        );
    }

    /// The byte just past a constructor's `)`, found from its last parameter or its name.
    /// `None` where the text does not read as expected, as for a constructor a macro wrote,
    /// whose tokens are at the invocation (§12).
    fn after_params(&self, f: &FnDecl) -> Option<usize> {
        let text = self.cx.map.try_get(self.cx.file)?.text();
        let name = f.name.span;
        if text.get(name.start as usize..name.end as usize) != Some(f.name.name.as_str()) {
            return None;
        }
        let from = match f.params.last() {
            Some(p) => p.span.end as usize,
            None => {
                let open = name.end as usize + text[name.end as usize..].find('(')?;
                if !text[name.end as usize..open].trim().is_empty() {
                    return None;
                }
                open + 1
            }
        };
        let rest = &text[from..];
        let skipped =
            rest.len() - rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',').len();
        (rest[skipped..].starts_with(')')).then_some(from + skipped + 1)
    }

    /// Check a constructor's base initialiser, and require one where the base needs it.
    ///
    /// A base with a constructor of its own has to be built through it: C++ would
    /// otherwise default-initialise the base subobject and skip whatever that constructor
    /// establishes (spec §7.3, 18.32).
    fn base_initialiser(&mut self, f: &FnDecl) {
        let Some(owner) = self.self_ty else { return };
        // Only a constructor has one; `parse_ctor` is the only place that fills it in.
        let base = self.cx.table.struct_sig(owner).and_then(|s| s.base);

        let Some(init) = &f.base_init else {
            // Nothing written. Fine unless the base insists.
            let Some(b) = base else { return };
            let needs = self.cx.table.struct_sig(b).is_some_and(|s| !s.ctors.is_empty());
            // Only a constructor builds the base; a method of the same type must not be
            // asked to.
            if !needs || !self.hir.owner_is_ctor() {
                return;
            }
            let bname = self.cx.res.symbol(b).name.clone();
            let oname = self.cx.res.symbol(owner).name.clone();
            let mut d = dz_diag::Diagnostic::error(
                codes::MISSING_BASE_INIT,
                format!("`{oname}` must construct its base `{bname}`"),
            )
            .at(self.cx.file, f.name.span, "no base initialiser")
            .with_help(format!(
                "`{bname}` has a constructor, so it cannot be left to default — write \
                 `{oname}(…) : {bname}(…) {{ … }}` (spec §7.3)"
            ));
            // `: Base()` is certain only where the base has a constructor that takes
            // nothing, or nothing it cannot default (T-0073); any other's arguments are
            // the author's to choose.
            let nullary =
                self.cx.table.struct_sig(b).is_some_and(|s| {
                    s.ctors.iter().any(|c| c.params.iter().all(|p| p.has_default))
                });
            if let Some(at) = nullary.then(|| self.after_params(f)).flatten() {
                d = d.with_fix(
                    format!("write `: {bname}()`"),
                    vec![dz_diag::Edit {
                        file: self.cx.file,
                        span: Span::new(at, at),
                        text: format!(" : {bname}()"),
                    }],
                );
            }
            self.cx.diags.push(d);
            return;
        };

        let Some(b) = base else {
            let oname = self.cx.res.symbol(owner).name.clone();
            self.cx.error_help(
                codes::BAD_BASE,
                init.span,
                format!("`{oname}` has no base to initialise"),
                "no base to construct",
                format!(
                    "give `{oname}` a base — `struct {oname} : Base` — or drop this \
                         initialiser (spec §7.3)"
                ),
            );
            for a in &init.args {
                self.expr(a, None);
            }
            return;
        };

        // The path must name the declared base. Anything else would read as constructing
        // something this type does not contain.
        let named = self.path_symbol(&init.path);
        if named != Some(b) {
            let bname = self.cx.res.symbol(b).name.clone();
            let shown = dz_ast::dump::path_str(&init.path);
            self.cx.error_help(
                codes::BAD_BASE,
                init.path.span,
                format!("`{shown}` is not this type's base"),
                format!("its base is `{bname}`"),
                format!(
                    "a base initialiser constructs the one base the struct declares: \
                         write `: {bname}(…)` (spec §7.3)"
                ),
            );
            for a in &init.args {
                self.expr(a, None);
            }
            return;
        }

        let ctors = self.cx.table.struct_sig(b).map(|s| s.ctors.clone()).unwrap_or_default();
        if ctors.is_empty() {
            // `: Base()` on a base with no constructor is default-initialisation, which is
            // what happens anyway — allowed when it is written as such, and nothing is
            // recorded, so codegen leaves C++ to value-initialise the subobject (§6.2).
            if !init.args.is_empty() {
                let bname = self.cx.res.symbol(b).name.clone();
                self.cx.error_help(
                    codes::WRONG_ARG_COUNT,
                    init.span,
                    format!("`{bname}` has no constructor"),
                    "nothing takes these arguments",
                    format!(
                        "`{bname}`'s fields take their defaults; write `: {bname}()`, \
                             or give `{bname}` a constructor (spec §6.2, §7.3)"
                    ),
                );
            }
            for a in &init.args {
                self.expr(a, None);
            }
            return;
        }

        // Resolved by argument, as a constructor call is (spec §7.2).
        let bname = self.cx.res.symbol(b).name.clone();
        self.in_base_init = true;
        // A generic base's constructor takes its parameters at the base's arguments, which
        // are written in terms of this type's own (T-0035).
        let base_args = self.cx.table.struct_sig(owner).map(|s| s.base_args.clone());
        let base_args = base_args.unwrap_or_default();
        let ctors: Vec<FnSig> =
            ctors.iter().map(|c| self.cx.instantiate_sig(b, &base_args, c)).collect();
        let index = self.pick_ctor(&ctors, &init.args, init.span, &bname);
        let sig = ctors[index].clone();
        // Reached from a derived type, which is what `protected` allows (spec §4, §7.3).
        self.check_member_visible(b, &bname, sig.vis, sig.span, init.span, "constructor");
        let args = self.check_args(&sig, &init.args, init.span, &bname);
        self.in_base_init = false;
        let ty = Ty::Named { sym: b, args: base_args };
        let callee = hir::Callee::Ctor { owner: b, index };
        let call = self.hir.expr(init.span, ty, hir::ExprKind::Call { callee, args });
        self.hir.set_base_init(call.id);
    }
}

/// The constructor `t` is default-built through, by its index: one callable with no
/// arguments and visible from `within`'s module and type (spec §6.2, D-0115). `None` when
/// `t` has no constructors and is built from its fields' defaults; for a union; for `Box`,
/// `Rc` and `Weak`, whose default is `null`; and for a C or C++ type, which C++'s own
/// default constructor makes.
pub(super) fn default_ctor(cx: &Ctx, t: &Ty, within: Option<SymbolId>) -> Option<usize> {
    let Ty::Named { sym, .. } = t else { return None };
    let sig = cx.table.struct_sig(*sym)?;
    if sig.is_union || sig.ctors.is_empty() || cx.is_prelude_handle(*sym) {
        return None;
    }
    let symbol = cx.res.symbol(*sym);
    if cx.ws.module(symbol.module).foreign.is_some() {
        return None;
    }
    let reachable = |c: &FnSig| {
        within == Some(*sym)
            || match c.vis {
                Vis::Public => true,
                Vis::Protected => within.is_some_and(|w| cx.table.inherits_from(w, *sym)),
                Vis::Module => symbol.module == cx.module,
                Vis::Private => false,
            }
    };
    sig.ctors.iter().position(|c| c.required() == 0 && reachable(c))
}

/// Whether `t` at its default is an expression `default_built` writes: a call, a literal, or
/// a tuple with one of those in it.
pub(super) fn has_default_built(cx: &Ctx, t: &Ty, within: Option<SymbolId>) -> bool {
    match t {
        // One a pack is spliced into has as many parts as its instance says.
        Ty::Tuple(parts) if parts.iter().any(|p| ty::pack_entry(p).is_some()) => false,
        Ty::Tuple(parts) => {
            parts.iter().any(|p| matches!(p, Ty::Param(_)) || has_default_built(cx, p, within))
        }
        _ => default_ctor(cx, t, within).is_some() || default_literal(cx, t),
    }
}

/// What `body` builds a value of from its defaults, and what a message calls it: a constructor, and
/// the `clone` of an `impl Clone` (spec §6.2).
fn builder(body: &BodyOwner) -> Option<(SymbolId, &'static str)> {
    match body {
        BodyOwner::Ctor { owner, .. } => Some((*owner, "constructor")),
        BodyOwner::Copy(owner) => Some((*owner, "`clone`")),
        _ => None,
    }
}

/// The fields a constructor of `owner` must assign: each with neither a declared default nor one
/// its type can give, by index and name (spec §6.2). A base with no constructor is built from its
/// fields' defaults, so its own count too; one with a constructor is built through it.
///
/// A `clone` calls no constructor of the base, so it gives those too.
fn fields_to_give(cx: &Ctx, body: &BodyOwner, owner: SymbolId) -> Vec<(usize, String)> {
    let Some(sig) = cx.table.struct_sig(owner) else { return Vec::new() };
    let ctor = matches!(body, BodyOwner::Ctor { .. });
    let built = |s: SymbolId| ctor && cx.table.struct_sig(s).is_some_and(|s| !s.ctors.is_empty());
    let through_base = sig.base.is_some_and(built);
    let needs = |x: &crate::FieldSig| {
        if x.has_default || x.declared_in.is_some_and(|b| through_base || built(b)) {
            return false;
        }
        // A reference must be bound first of all, and is reported for itself.
        if matches!(x.ty, Ty::Ref { .. }) || cx.table.holds_reference(&x.ty) {
            return false;
        }
        let by = x.declared_in.unwrap_or(owner);
        cx.table.missing_default(cx.res, &x.ty, cx.res.symbol(by).module, Some(by)).is_some()
    };
    let fields = sig.fields.iter().enumerate();
    fields.filter(|(_, x)| needs(x)).map(|(i, x)| (i, x.name.clone())).collect()
}

/// A constructor that reads a field its type gives no default before assigning it, or uses the
/// whole of `self`, whose methods may: a function value there would be null, and an enum none of
/// its variants (spec §6.2, D-0180, D-0192). One never assigned at the body's top level is
/// reported by `require_field_values`. An assignment inside a block counts to that block's end.
pub(super) fn refuse_read_before_given(cx: &mut Ctx, body: &hir::Body) {
    enum Next {
        Expr(hir::ExprId),
        Stmt(hir::StmtId),
        Block(hir::BlockId),
        /// The value of an assignment to this field is behind us.
        Given(usize),
        /// A block has ended: what it assigned may not have been.
        Unset(Vec<(usize, String)>),
    }
    let Some((owner, builder)) = builder(&body.owner) else { return };
    let mut unset = fields_to_give(cx, &body.owner, owner);
    let Some(me) = body.locals.iter().position(|l| l.name == "self") else { return };
    let is_self =
        |e: hir::ExprId| matches!(body.expr(e).kind, hir::ExprKind::Local(l) if l.index() == me);
    let field = |e: hir::ExprId| match body.expr(e).kind {
        hir::ExprKind::Field { base, index } if is_self(base) => Some(index),
        _ => None,
    };
    let given = |s: hir::StmtId| match &body.stmt(s).kind {
        hir::StmtKind::Assign { target, op: AssignOp::Assign, value, .. } => {
            field(*target).map(|index| (index, *value))
        }
        _ => None,
    };
    let stmts = &body.block(body.root).stmts;
    unset.retain(|(i, _)| stmts.iter().any(|s| given(*s).is_some_and(|(index, _)| index == *i)));
    if unset.is_empty() {
        return;
    }
    // The last first, as `dz_hir::walk` has it.
    let mut next: Vec<Next> = stmts.iter().rev().map(|s| Next::Stmt(*s)).collect();
    while let Some(n) = next.pop() {
        let e = match n {
            Next::Given(index) => {
                unset.retain(|(i, _)| *i != index);
                continue;
            }
            Next::Unset(before) => {
                unset = before;
                continue;
            }
            Next::Block(b) => {
                next.push(Next::Unset(unset.clone()));
                next.extend(body.block(b).stmts.iter().rev().map(|s| Next::Stmt(*s)));
                continue;
            }
            Next::Stmt(s) => {
                if let Some((index, value)) = given(s) {
                    next.extend([Next::Given(index), Next::Expr(value)]);
                    continue;
                }
                match &body.stmt(s).kind {
                    hir::StmtKind::Let { init, .. } => next.extend(init.map(Next::Expr)),
                    hir::StmtKind::LetTuple { init: e, .. } | hir::StmtKind::Expr(e) => {
                        next.push(Next::Expr(*e));
                    }
                    hir::StmtKind::Assign { target, value, .. } => {
                        next.extend([Next::Expr(*value), Next::Expr(*target)]);
                    }
                    hir::StmtKind::While { cond: e, body: b, .. }
                    | hir::StmtKind::For { subject: e, body: b, .. } => {
                        next.extend([Next::Block(*b), Next::Expr(*e)]);
                    }
                    hir::StmtKind::Defer(inner) => next.push(Next::Stmt(*inner)),
                    hir::StmtKind::Parallel { calls, .. } => {
                        next.extend(calls.iter().rev().map(|c| Next::Expr(*c)));
                    }
                    hir::StmtKind::Item(_) | hir::StmtKind::Error => {}
                }
                continue;
            }
            Next::Expr(e) => e,
        };
        let early = if let Some(index) = field(e) {
            let Some((_, n)) = unset.iter().find(|(i, _)| *i == index) else { continue };
            (n.clone(), format!("`{n}` is read before this {builder} gives it a value"))
        } else if is_self(e) {
            let Some((_, n)) = unset.first() else { continue };
            (n.clone(), format!("`self` is used before this {builder} gives `{n}` a value"))
        } else {
            let blocks = dz_hir::walk::blocks_of(body, e);
            next.extend(blocks.into_iter().rev().map(Next::Block));
            next.extend(dz_hir::walk::children(body, e).into_iter().rev().map(Next::Expr));
            continue;
        };
        let (name, what) = early;
        return cx.error_help(
            codes::NO_DEFAULT_TO_BUILD,
            body.expr(e).span,
            what,
            format!("nothing is in `{name}` yet"),
            format!(
                "`{name}`'s type has no default, so nothing may read it, and no method be \
                 called, until it is assigned: move `{name} = …` above this, or give the \
                 field a default where it is declared (spec §6.2)"
            ),
        );
    }
}

impl Body<'_, '_> {
    /// The references saved in the body being checked, and in none it is in or has in it.
    pub(super) fn copies_here(&self) -> Vec<(hir::LocalId, hir::LocalId, Span)> {
        let here = self.ref_copies.iter().filter(|((at, _), ..)| *at == self.at);
        here.map(|((_, copy), from, span)| (*copy, *from, *span)).collect()
    }
}

/// DZ0927 (T-0760): `let start = i`, with `i` a `&mut` to plain data, is another reference to
/// `i`'s place (D-0035), so a write through `i` changes what `start` reads. That is the
/// program the spec gives, but a value saved and then changed through the reference it came
/// from was meant as the value as it was: a parser's `start` stayed equal to its position, and
/// every token it cut was empty. Warned of only when `start` is read after such a write; a
/// copy that is only read, or written through itself, is the reference it says it is.
pub(super) fn warn_saved_references(
    cx: &mut Ctx,
    body: &hir::Body,
    copies: &[(hir::LocalId, hir::LocalId, Span)],
) {
    // The local a place is reached from: `i`, `i.x`, `i[0]`, `*i`.
    let root = |mut e: hir::ExprId| loop {
        match &body.exprs[e.0 as usize].kind {
            hir::ExprKind::Local(l) => return Some(*l),
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::Index { base, .. }
            | hir::ExprKind::Deref(base) => e = *base,
            _ => return None,
        }
    };
    for &(copy, from, at) in copies {
        let write = body
            .stmts
            .iter()
            .filter(|s| s.span.start >= at.end)
            .filter(|s| {
                matches!(&s.kind, hir::StmtKind::Assign { target, .. } if root(*target) == Some(from))
            })
            .map(|s| s.span)
            .min_by_key(|s| s.start);
        let Some(write) = write else { continue };
        let read = body
            .exprs
            .iter()
            .filter(|e| matches!(e.kind, hir::ExprKind::Local(l) if l == copy))
            .map(|e| e.span)
            .filter(|s| s.start >= write.end)
            .min_by_key(|s| s.start);
        let Some(read) = read else { continue };
        let (name, source) =
            (&body.locals[copy.0 as usize].name, &body.locals[from.0 as usize].name);
        let inner = match &body.locals[from.0 as usize].ty {
            Ty::Ref { inner, .. } => cx.name_of(inner),
            other => cx.name_of(other),
        };
        let d = dz_diag::Diagnostic::warning(
            codes::REFERENCE_SAVED_AS_VALUE,
            format!("`{name}` is a reference to what `{source}` refers to, not a copy of it"),
        )
        .at(cx.file, at, format!("`{name}` is another `&mut {inner}`"))
        .with_label(dz_diag::Label::secondary(
            cx.file,
            write,
            format!("this changes what `{name}` reads too"),
        ))
        .with_label(dz_diag::Label::secondary(cx.file, read, "so this reads the new value"))
        .with_help(format!(
            "to keep the value as it was, write its type: `let {name}: {inner} = {source}`; \
             to mean the reference, write that: `let {name}: &mut {inner} = {source}` \
             (spec §5, D-0035)"
        ));
        cx.diags.push(d);
    }
}
