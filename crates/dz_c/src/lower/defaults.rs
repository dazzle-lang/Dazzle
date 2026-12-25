//! Arguments and trait methods left to their defaults.

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    /// The C function of `t`'s constructor that takes no arguments, if it declares one.
    /// `let x: T` in an instance, `T` now `ty` (T-0566): built as `let x: U` is where `U` is
    /// written (`dz_check`'s `default_built`), by the constructor that needs no argument, its
    /// defaults given, or as a literal of its fields' defaults; in the placement chosen for
    /// `e`, which an instance whose type keeps no allocator leaves unused.
    pub(super) fn defaults(&mut self, e: ExprId, ty: &Ty) -> Expr {
        let Ty::Named { sym, args } = ty else {
            if !matches!(ty, Ty::Tuple(_) | Ty::Array { .. }) {
                return self.g.default_value(ty);
            }
            // Its parts are built in the placement chosen for the whole.
            let placed = self.placed(e).is_some();
            let at = placed.then(|| {
                let p = self.call_placement(e);
                if p.is_simple() { p } else { self.temp_of(&self.g.allocator_ptr(), p) }.text()
            });
            return self.g.default_built(ty, at.as_deref());
        };
        let (sym, args) = (*sym, args.clone());
        let Some(sig) = self.g.table.struct_sig(sym).cloned() else {
            return self.g.default_value(ty);
        };
        let foreign = self.g.ws.module(self.g.res.symbol(sym).module).foreign.is_some();
        if sig.is_union || foreign {
            return self.g.default_value(ty);
        }
        if let Some(index) = self.g.default_ctor(sym) {
            let member = BodyOwner::Ctor { owner: sym, index };
            let fname = self.g.member_name(sym, &args, &member, &format!("new{index}"));
            let body = self.g.member_body(sym, &args, &member);
            if let (Some(fname), Some(b)) = (fname, body) {
                // A `#location` default names where the `let` is (spec §7.2).
                let outer = self.call_span.replace(self.body.expr(e).span);
                let skip =
                    usize::from(b.params.first().is_some_and(|p| b.local(*p).name == "self"));
                let mut defaults = Vec::new();
                for (i, p) in b.params.iter().skip(skip).enumerate() {
                    let Some(d) = b.param_defaults.get(i).copied().flatten() else {
                        self.call_span = outer;
                        return self.unsupported("a constructor with no arguments that needs one");
                    };
                    let v = self.default_arg(&b, d, &format!("{fname}__default{i}"));
                    defaults.push((v, b.local(*p).ty.clone()));
                }
                self.call_span = outer;
                let mut vals = self.defaults_in_order(defaults);
                if self.g.takes_result(&b.owner) {
                    // `T__new0__made` hands on the placement it is given.
                    let made = self.value_body && self.body.owner == b.owner;
                    let p = if made { Expr::raw(RESULT_PLACEMENT) } else { self.call_placement(e) };
                    vals.push(p);
                }
                return Expr::call(fname, vals);
            }
        }
        if sig.ctors.is_empty() && !sig.no_default {
            let n = sig.fields.len();
            return self.struct_lit(sym, &vec![None; n], ty, Some(e));
        }
        self.g.default_value(ty)
    }

    /// The trait's body that has the defaults of the method `callee` calls, and their functions'
    /// name before `__default`: a trait method's defaults are the trait's where the
    /// implementation writes none of its own (spec §7.6).
    pub(super) fn trait_defaults(
        &mut self,
        callee: &hir::Callee,
    ) -> Option<(crate::BodyRef<'a>, String)> {
        match callee {
            hir::Callee::Method { owner, name, .. }
                if self.g.res.symbol(*owner).kind == SymbolKind::Trait =>
            {
                Some((*owner, name.clone()))
            }
            hir::Callee::TraitFn { trait_sym, name, .. } => Some((*trait_sym, name.clone())),
            _ => None,
        }
        .and_then(|(owner, name)| self.trait_body(owner, &name))
    }

    /// The body that has the defaults of a trait's method, its own where it has one, and their
    /// functions' name before `__default`.
    pub(super) fn trait_body(
        &mut self,
        owner: SymbolId,
        name: &str,
    ) -> Option<(crate::BodyRef<'a>, String)> {
        let hir = self.g.hir;
        let b = hir
            .find(&BodyOwner::TraitDefaults { owner, name: name.to_owned() })
            .or_else(|| hir.find(&BodyOwner::Method { owner, name: name.to_owned() }))
            .map(crate::BodyRef::from)?;
        let tname = self.g.mangle(&Ty::Named { sym: owner, args: Vec::new() });
        Some((b, format!("{tname}__{}", names::method(name))))
    }

    /// Defaults left out, each with its parameter's type, complete one before the next, as the
    /// arguments given are (spec §7.2, T-0948).
    pub(super) fn defaults_in_order(&mut self, defaults: Vec<(Expr, Ty)>) -> Vec<Expr> {
        let last = defaults.iter().rposition(|(v, _)| v.has_call()).unwrap_or(0);
        let mut out = Vec::with_capacity(defaults.len());
        for (i, (v, ty)) in defaults.into_iter().enumerate() {
            out.push(if i < last && v.has_call() { self.hold(v, &ty) } else { v });
        }
        out
    }

    /// A parameter's default, written at the call (spec §7.2): a literal or `#location` in
    /// place, anything else through a function of its own, named `fn_name`, which computes
    /// it from the callee's body as the callee's instance writes it.
    pub(super) fn default_arg(&mut self, callee: &Body, d: ExprId, fn_name: &str) -> Expr {
        let v = self.default_value(callee, d, fn_name);
        // Converted where the parameter is of another type, as a written argument is
        // (T-0811). A slice is made in the default's own function already.
        let first = callee.params.len().saturating_sub(callee.param_defaults.len());
        let at = callee.param_defaults.iter().position(|x| *x == Some(d));
        let Some(p) = at.and_then(|i| callee.params.get(first + i)) else { return v };
        let (from, to) = (callee.expr(d).ty.clone(), callee.local(*p).ty.clone());
        if !dz_check::lift::converts(&to, &from) || dz_check::lift::makes_slice(&to, &from) {
            return v;
        }
        self.coerce(v, &from, &to)
    }

    /// The default `d` as a value of its own type.
    pub(super) fn default_value(&mut self, callee: &Body, d: ExprId, fn_name: &str) -> Expr {
        let ex = callee.expr(d);
        match &ex.kind {
            // An intrinsic names where the call is, not where the default is written
            // (spec §12.7).
            ExprKind::Intrinsic { name, args } if args.is_empty() => {
                let span = self.call_span.unwrap_or(self.body.span);
                match name.as_str() {
                    "location" => self.location(span).addr(),
                    "line" | "column" => {
                        let (line, col) = self.line_column(span);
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
                    other => self.unsupported(format!("`#{other}` as a default")),
                }
            }
            ExprKind::Int(v) => int_literal(*v, &ex.ty),
            ExprKind::Float(v) => float_literal(*v, &ex.ty),
            ExprKind::Bool(b) => Expr::raw(if *b { "true" } else { "false" }),
            ExprKind::Str(s) => {
                let n = self.g.string_literal(s);
                // A C string is the literal itself, as a written argument is, and so is an
                // optional one, whose `none` is its null (T-0733).
                let c_text = |t: &Ty| matches!(t, Ty::CStr | Ty::ConstCStr | Ty::RawCStr);
                match &ex.ty {
                    t if c_text(t) => Expr::raw(n),
                    Ty::Optional(t) if c_text(t) && self.g.niche(t) => Expr::raw(n),
                    _ => Expr::raw(format!("dz_str_of({n}, {})", s.len())),
                }
            }
            ExprKind::NoneOpt => {
                let c = self.g.c_ty(&ex.ty);
                Expr::call(format!("dz_none__{c}"), vec![])
            }
            // A handle's null is its struct zeroed, as a written `null` is: C's `NULL` is a
            // pointer, which a `Box` or an `Rc` parameter is not (T-0636).
            ExprKind::Null => {
                let ty = ex.ty.clone();
                self.g.null_of(&ty)
            }
            _ => {
                if !self.g.value_fns.contains(fn_name) {
                    self.g.value_fns.insert(fn_name.to_owned());
                    let body = dz_check::lift::default_body(callee, d);
                    let what = Gen::what(&body.owner, &[]);
                    self.g.request(fn_name.to_owned(), what, body);
                }
                // The default's body is its function's, so it takes the result placement
                // that function takes (spec §14.6): nothing placed a default's value, which
                // is an argument, so it is the heap's, as for any call the compiler writes.
                let args = if self.g.takes_result(&callee.owner) {
                    vec![Expr::constant(self.g.heap_placement_text())]
                } else {
                    Vec::new()
                };
                Expr::call(fn_name.to_owned(), args)
            }
        }
    }
}
