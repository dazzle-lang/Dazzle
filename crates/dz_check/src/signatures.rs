//! A function's signature.

use super::*;

impl<'a> Ctx<'a> {
    pub(super) fn field_sig(&mut self, of: SymbolId, f: &Field) -> FieldSig {
        // `Self` is the type the field is in, and nothing after this puts it in place (T-0925).
        let own = self.self_type_of(of);
        let lowered = self.lower_type(&f.ty);
        self.holds_a_value(&lowered, f.ty.span);
        let mut ty = ty::substitute_with(&lowered, &HashMap::new(), Some(&own));
        if f.is_own {
            // `own ^T` is written as a pointer; the parser records `own` separately when
            // it appears as a field modifier.
            if let Ty::Ptr { mutable, inner } = ty {
                ty = Ty::OwnPtr { mutable, inner };
            }
        }
        FieldSig {
            name: f.name.name.clone(),
            ty,
            vis: Vis::Private,
            has_default: f.default.is_some(),
            span: f.name.span,
            decl: f.span,
            foreign: false,
            // Dazzle has no bit-fields of its own; only an imported C struct brings them.
            bitfield: false,
            bit_width: 0,
            read_only: false,
            in_union: false,
            declared_in: None,
            // Filled in from the struct's `tie` declarations, once they are all read.
            tie: None,
            c_cast: None,
            c_name: None,
        }
    }

    /// A function's own parameters are in scope for its signature and its body; any
    /// enclosing type's are already on the stack (spec §8.1).
    ///
    /// `sym` is `Some` for a free function, whose parameters pass 0 already allocated;
    /// `None` for a method, which allocates its own here.
    pub(super) fn fn_sig(
        &mut self,
        f: &FnDecl,
        attrs: &[dz_ast::Attr],
        vis: Vis,
        sym: Option<SymbolId>,
    ) -> FnSig {
        let mut sig = self.fn_sig_unmarked(f, vis, sym);
        let marked = attrs.iter().find(|a| a.name.name == "main_thread");
        sig.main_thread = marked.is_some();
        sig.main_thread_span = marked.map(|a| a.span);
        sig.part_left_out = f.part_left_out;
        sig.no_return = attrs.iter().any(|a| a.name.name == "no_return");
        sig.no_heap = attrs.iter().find(|a| a.name.name == "no_heap").map(|a| a.span);
        // Only a function at module level can be a test; its caller passes its symbol. The handler
        // of a library's event is in the implementation it was made.
        sig.entry_point = f.is_event()
            || sym.is_some()
                && attrs.iter().any(|a| matches!(a.name.name.as_str(), "test" | "bench"));
        sig.any_thread = f.is_event()
            && matches!(sig.params.first().map(|p| &p.ty), Some(Ty::Ref { mutable: false, .. }));
        sig
    }

    fn fn_sig_unmarked(&mut self, f: &FnDecl, vis: Vis, sym: Option<SymbolId>) -> FnSig {
        let generics = match sym {
            Some(sym) => self.table.type_params.get(&sym).cloned().unwrap_or_default(),
            None => {
                // A method's parameters have no symbol of their own for pass 1 to fill in,
                // so their bounds are resolved here — every trait exists by the time member
                // signatures are read. Without this `fn twice<T: Copy>` lost its bound.
                let mut defs = self.declare_params(&f.generics);
                self.push_params(&defs);
                for (def, p) in defs.iter_mut().zip(&f.generics.params) {
                    let self_ty = Ty::Param(def.param.clone());
                    def.bounds = self.param_bounds(p, &self_ty);
                    def.default = p.default.as_ref().map(|t| self.lower_type(t));
                    self.table.param_bounds.insert(def.param.id, def.bounds.clone());
                }
                self.pop_params();
                defs
            }
        };
        self.push_params(&generics);
        let sig = self.fn_sig_inner(f, vis, generics);
        self.pop_params();
        sig
    }

    /// The statics `paths` start at, as written and resolved from this file: every root that
    /// is not `self` or one of `params` and names a static (spec §6.7, D-0094 point 7). A
    /// root that names nothing is left for `ties::check` to report.
    pub(super) fn tie_statics<'p>(
        &self,
        paths: impl Iterator<Item = &'p dz_ast::TiePath>,
        params: &[String],
    ) -> Vec<(Vec<String>, SymbolId)> {
        let mut out: Vec<(Vec<String>, SymbolId)> = Vec::new();
        for p in paths {
            if p.module.is_empty() && (p.root.name == "self" || params.contains(&p.root.name)) {
                continue;
            }
            let written: Vec<String> =
                p.module.iter().map(|m| m.name.clone()).chain([p.root.name.clone()]).collect();
            if out.iter().any(|(w, _)| *w == written) {
                continue;
            }
            let segments: Vec<&str> = written.iter().map(String::as_str).collect();
            if let Some((sym, used)) = self.res.path_item(self.module, self.file, &segments) {
                if used == segments.len() && self.res.symbol(sym).kind == SymbolKind::Static {
                    out.push((written, sym));
                }
            }
        }
        out
    }

    /// The type each keyed step of `paths` names, `@[A::Target]`, by its span, lowered with
    /// whatever parameters are in scope (spec §22.8).
    pub(crate) fn tie_keys<'p>(
        &mut self,
        paths: impl Iterator<Item = &'p dz_ast::TiePath>,
    ) -> Vec<(Span, Ty)> {
        let mut keys = Vec::new();
        for path in paths {
            for step in &path.steps {
                if let dz_ast::TieStep::Keyed(ty, span, _) = step {
                    // `[..List<A::Component>]`: one part for each of the pack's types (§8.7).
                    let lowered = match &ty.kind {
                        dz_ast::TypeKind::Expand(inner, per) => {
                            self.lower_expansion(inner, per.as_deref(), ty.span)
                        }
                        _ => self.lower_type(ty),
                    };
                    keys.push((*span, lowered));
                }
            }
        }
        keys
    }

    fn fn_sig_inner(&mut self, f: &FnDecl, vis: Vis, generics: Vec<ParamDef>) -> FnSig {
        let (params, variadic) = self.param_sigs(&f.params);
        let ret = f.ret.as_ref().map(|r| self.lower_type(r)).unwrap_or(Ty::Void);
        let names: Vec<String> = f.params.iter().map(|p| p.name.name.clone()).collect();
        // An `in` whose path ends at `@home` says where an owned result lives, not where a view
        // points (D-0097); the two are kept apart, and `ties::check` says which is which.
        let (ret_home, mut ret_ties): (Vec<_>, Vec<_>) =
            f.ret_ties.iter().cloned().partition(ties::ends_at_home);
        // A function that builds a view struct says which arguments fill its ties, `fn
        // merge(a: &str into @a, …) -> Merge`, and its result is in those and nothing else:
        // the `in` it would write over them, which holds its body to them as any `in` does
        // (D-0155 point 5). A constructor has no result; its body is held field by field.
        if f.ret.is_some() && f.ret_ties.is_empty() {
            ret_ties.extend(f.params.iter().filter(|p| p.into.is_some()).map(|p| {
                dz_ast::TiePath {
                    span: p.name.span,
                    module: Vec::new(),
                    root: p.name.clone(),
                    steps: Vec::new(),
                }
            }));
        }
        let sends = f.sends.iter().flat_map(|s| [&s.what, &s.to]);
        let tie_paths = f
            .kills
            .iter()
            .chain(&f.ret_ties)
            .chain(f.params.iter().flat_map(|p| &p.tie))
            .chain(sends);
        let statics = self.tie_statics(tie_paths, &names);
        let sends = f.sends.iter().flat_map(|s| [&s.what, &s.to]);
        let keyed = f
            .kills
            .iter()
            .chain(&f.ret_ties)
            .chain(&f.lends)
            .chain(f.params.iter().flat_map(|p| &p.tie))
            .chain(sends);
        let tie_keys = self.tie_keys(keyed);
        FnSig {
            tie_keys,
            // Only an imported function needs a cast at the boundary (spec §15.2).
            ret_cast: false,
            dispatch: f.dispatch,
            params,
            ret,
            fallible: f.fallible,
            takes_self: f.self_param.map(|s| s.is_mut),
            // The receiver is the only place a method says it mutates (spec §7.3, §18.34).
            is_mut: f.self_param.is_some_and(|s| s.is_mut),
            is_unsafe: f.is_unsafe,
            foreign_unsafe: None,
            text_unsafe: None,
            owns_result: false,
            statics,
            vis,
            span: f.name.span,
            generics,
            has_body: f.body.is_some(),
            variadic,
            ret_ties,
            kills: f.kills.clone(),
            kills_span: f.kills_span,
            kills_unknown: false,
            main_thread: false,
            main_thread_span: None,
            no_heap: None,
            no_return: false,
            part_left_out: false,
            entry_point: false,
            any_thread: false,
            sends: f.sends.clone(),
            sends_span: f.sends_span,
            lends: f.lends.clone(),
            lends_span: f.lends_span,
            ret_span: f.ret.as_ref().map(|r| r.span),
            ret_home,
            ret_in_span: f.ret_in_span,
        }
    }

    /// A declaration's parameters as a signature sees them, and which one is variadic.
    /// `xs: ..T` becomes a `[]T` — read-only, a view of the caller's arguments — and has no
    /// default; there is at most one, and the parameters after it are passed by name
    /// (spec §7.2). A misplaced one is reported and then treated as the slice it would be,
    /// so the body still checks.
    pub(crate) fn param_sigs(
        &mut self,
        params: &[dz_ast::Param],
    ) -> (Vec<ParamSig>, Option<usize>) {
        let mut variadic = None;
        let mut out = Vec::with_capacity(params.len());
        // Defaults are trailing (spec §7.2, T-0584): a positional parameter with none after
        // one with a default could never be passed without the earlier one. The parameters
        // after a variadic one are passed by name, in any order, so they are not held to it.
        let mut first_default: Option<&dz_ast::Param> = None;
        for p in params {
            if p.variadic {
                break;
            }
            match (&p.default, first_default) {
                (Some(_), None) => first_default = Some(p),
                (None, Some(before)) => self.error_help(
                    codes::DEFAULT_NOT_TRAILING,
                    p.name.span,
                    format!(
                        "`{}` has no default, but `{}` before it has",
                        p.name.name, before.name.name
                    ),
                    "a parameter with no default after one with a default",
                    format!(
                        "defaults are trailing, so a call can leave them out from the end: give \
                         `{}` a default, or move it before `{}` (spec §7.2)",
                        p.name.name, before.name.name
                    ),
                ),
                _ => {}
            }
        }
        for (i, p) in params.iter().enumerate() {
            // `args: ..T` where `T` is a pack takes the rest of the arguments, each of its
            // own type, and the body sees the tuple of them (spec §8.7).
            let pack = if p.variadic {
                self.pack_named(&p.ty).or_else(|| {
                    // `xs: ..T?`: one `T?` for each type of `T`, as `(..T?)` is (T-0520).
                    let mut names = Vec::new();
                    names_in_type(&p.ty, &mut names);
                    let names_pack = names
                        .iter()
                        .any(|n| matches!(self.param_in_scope(n), Some(Ty::Param(q)) if q.pack));
                    names_pack.then(|| self.lower_expansion(&p.ty, None, p.ty.span))
                })
            } else {
                None
            };
            let mut ty = match &pack {
                Some(pack) => Ty::Tuple(vec![pack.clone()]),
                None => {
                    let ty = self.lower_type(&p.ty);
                    self.holds_a_value(&ty, p.ty.span);
                    ty
                }
            };
            let mut is_variadic = false;
            if p.variadic {
                if pack.is_none() {
                    ty = Ty::Slice { mutable: false, elem: Arc::new(ty) };
                }
                if variadic.is_some() {
                    self.error_help(
                        codes::BAD_VARIADIC,
                        p.span,
                        format!("`{}` is a second variadic parameter", p.name.name),
                        "one variadic parameter already takes the rest",
                        "a function has at most one: the arguments after the fixed ones are its \
                         (spec §7.2)",
                    );
                } else if let Some(d) = &p.default {
                    self.error_help(
                        codes::BAD_VARIADIC,
                        d.span,
                        format!("`{}` cannot have a default", p.name.name),
                        "a default on a variadic parameter",
                        "leaving its arguments out already gives it none (spec §7.2)",
                    );
                } else {
                    variadic = Some(i);
                    is_variadic = true;
                }
            }
            out.push(ParamSig {
                name: p.name.name.clone(),
                ty,
                has_default: p.default.is_some() || is_variadic,
                caller_default: caller_default(p.default.as_ref()),
                c_cast: None,
                tie: p.tie.clone(),
                into: p.into.clone(),
                ty_span: Some(p.ty.span),
                nonnull: false,
                frees: false,
                span_len: None,
            });
        }
        (out, variadic)
    }
}
