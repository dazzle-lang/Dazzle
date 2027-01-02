//! A generic's type arguments held to its parameters' bounds, at a call and wherever a type is
//! named (spec §8.1).

use super::*;

/// A generic type or trait named with its arguments, whose bounds wait until every `impl` and
/// every field of its layer is known: `HashMap<Key, i32>` may be written above `impl Hash for
/// Key`, and whether a type is `Send` is read off its fields ([`Ctx::hold_to_bounds`]).
pub(crate) struct NamedGeneric {
    owner: SymbolId,
    args: Vec<Ty>,
    given: Vec<Given>,
    /// What `Self` is where it was written.
    self_ty: Option<Ty>,
    module: ModuleId,
    file: FileId,
}

/// One argument to hold to its parameter's bounds, and where it is written.
#[derive(Clone, Copy)]
pub(crate) struct Given {
    pub(crate) param: usize,
    /// Which of the types a pack was given.
    pub(crate) part: Option<usize>,
    pub(crate) span: Span,
}

impl Given {
    pub(crate) fn whole(param: usize, span: Span) -> Given {
        Given { param, part: None, span }
    }
}

/// Whether a type argument is `void`, or a pack's has one: refused with bounds or without.
fn gives_nothing(t: &Ty) -> bool {
    match t {
        Ty::Void => true,
        Ty::Tuple(parts) => parts.iter().any(|p| matches!(p, Ty::Void)),
        _ => false,
    }
}

impl Ctx<'_> {
    /// Hold `args`, which `owner` was named with, to its parameters' bounds (spec §8.1): the
    /// ones in `given`, the rest being the declaration's own. At once in a body; a signature's
    /// wait for [`Ctx::check_named_generics`].
    ///
    /// Everything that makes a type out of `owner` and arguments someone wrote, or that were
    /// inferred, comes through here, so a type that exists is one whose bounds hold, and a
    /// generic's own body, checked against those bounds, may rely on them.
    pub(crate) fn hold_to_bounds(&mut self, owner: SymbolId, args: &[Ty], given: Vec<Given>) {
        let bounded = self.table.type_params(owner).iter().any(|d| !d.bounds.is_empty())
            || !self.is_before_0_7() && args.iter().any(gives_nothing);
        // Bounds are filled in by the pass that lowers a declaration's own, so one that names
        // a declaration further down has yet to see that one's.
        if given.is_empty() || (self.bounds_known && !bounded) {
            return;
        }
        let named = NamedGeneric {
            owner,
            args: args.to_vec(),
            given,
            self_ty: self.self_tys.iter().rev().flatten().next().cloned(),
            module: self.module,
            file: self.file,
        };
        if self.bounds_known {
            self.check_named_generic(named);
        } else {
            self.named_generics.push(named);
        }
    }

    /// Check what a layer's signatures named, once its `impl`s and fields are known: `from` is
    /// the first of its implementations.
    pub(crate) fn check_named_generics(&mut self, from: usize) {
        self.bound_drop_params(from);
        self.bounds_known = true;
        for named in std::mem::take(&mut self.named_generics) {
            self.check_named_generic(named);
        }
    }

    fn check_named_generic(&mut self, named: NamedGeneric) {
        let defs = self.table.type_params(named.owner).to_vec();
        let bounded = defs.iter().any(|d| !d.bounds.is_empty());
        if defs.len() != named.args.len()
            || !(bounded || named.args.iter().any(gives_nothing) && !self.is_before_0_7())
        {
            return;
        }
        let saved = (self.module, self.file);
        (self.module, self.file) = (named.module, named.file);
        let (none, me) = (HashMap::new(), named.self_ty.as_ref());
        let args: Vec<Ty> =
            named.args.iter().map(|a| self.table.subst_with(a, &none, me)).collect();
        let solved: HashMap<u32, Ty> =
            defs.iter().map(|d| d.param.id).zip(args.iter().cloned()).collect();
        for g in named.given {
            let chosen = match (&args[g.param], g.part) {
                (Ty::Tuple(parts), Some(i)) => {
                    Ty::Tuple(parts.get(i).cloned().into_iter().collect())
                }
                (t, _) => t.clone(),
            };
            self.check_bounds(&defs[g.param], &chosen, &solved, g.span, Some(named.owner));
        }
        (self.module, self.file) = saved;
    }

    /// An `impl Drop` covers every instance and so writes no bounds (spec §6.1): its parameters
    /// have the type's own, which every instance meets.
    fn bound_drop_params(&mut self, from: usize) {
        let drop = self.prelude_trait("Drop");
        for idx in from..self.table.impls.len() {
            let imp = &self.table.impls[idx];
            let Ty::Named { sym, args } = &imp.self_ty else { continue };
            if Some(imp.trait_ref.trait_sym) != drop {
                continue;
            }
            let defs = self.table.type_params(*sym);
            let map: HashMap<u32, Ty> =
                defs.iter().map(|d| d.param.id).zip(args.iter().cloned()).collect();
            let mut found = Vec::new();
            for (d, a) in defs.iter().zip(args) {
                let p = match a {
                    Ty::Param(p) => p,
                    Ty::Tuple(parts) => match parts.as_slice() {
                        [Ty::Param(p)] if p.pack => p,
                        _ => continue,
                    },
                    _ => continue,
                };
                if d.bounds.is_empty() || !self.table.bounds_of(p).is_empty() {
                    continue;
                }
                let bounds = d.bounds.iter().map(|b| TraitRef {
                    args: b.args.iter().map(|t| ty::substitute(t, &map)).collect(),
                    ..b.clone()
                });
                found.push((p.declared(), bounds.collect::<Vec<_>>()));
            }
            self.table.param_bounds.extend(found);
        }
    }

    /// Does the type chosen for a parameter satisfy the parameter's bounds (spec §8.1)? Each
    /// one it does not is reported, and the answer is `false`.
    ///
    /// The bounds are written in terms of the parameter, so `T: Mul` is `T: Mul<T>`; when
    /// `T` is solved to `Vec3` the obligation becomes `Mul<Vec3>`, which is why the bound is
    /// substituted before it is checked, with every parameter the call solved, so a bound
    /// naming another, `B: From<A>`, is checked against what `A` was solved to.
    ///
    /// `named` is the type or trait the parameter is of, where one was named; `None` at a call.
    pub(crate) fn check_bounds(
        &mut self,
        def: &ParamDef,
        chosen: &Ty,
        solved: &HashMap<u32, Ty>,
        span: Span,
        named: Option<SymbolId>,
    ) -> bool {
        if chosen.is_wildcard() || chosen.mentions_error() {
            return true;
        }
        // The body holds, takes and gives back a `T`, and was checked once for all of them. It was
        // taken until r536, so it is in a module for 0.6, where the body may be one it goes well in.
        if matches!(chosen, Ty::Void) && !self.is_before_0_7() {
            let p = def.name();
            self.error_help(
                codes::TYPE_MISMATCH,
                span,
                format!("`{p}` is a type of values, and `void` has none"),
                format!("`{p}` would be `void` here"),
                format!(
                    "a function that returns nothing does not give a `{p}`: return something \
                     from it, a `bool` say, or have one beside this that takes a `fn()` (spec §8.1)"
                ),
            );
            return false;
        }
        if def.param.pack {
            return self.check_pack_bounds(def, chosen, solved, span, named);
        }
        // A plain parameter is never a view, so its body may store one anywhere; only a
        // `view` parameter may be given a view (spec §6.7, D-0093). A type's is
        // [`Ctx::check_view_arg`]'s.
        if named.is_none() && !def.param.view && self.table.stored_as_view(chosen) {
            let shown = self.name_of(chosen);
            let p = def.name();
            self.error_help(
                codes::REF_IN_FIELD,
                span,
                format!(
                    "`{shown}` {}, and `{p}` is not a `view` parameter",
                    self.table.stored_view_word(chosen)
                ),
                if self.table.placed_as_view(chosen) {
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
        // A pack passed on, `..T` or `..List<T>` among them, is each of its types.
        let element;
        let chosen = match chosen {
            Ty::Param(p) if p.pack => {
                element = Ty::Param(p.element());
                &element
            }
            Ty::Each(e) => &e.ty,
            t => t,
        };
        let mut ok = true;
        let mut map = solved.clone();
        map.insert(def.param.id, chosen.clone());
        let wanted = |bound: &TraitRef| TraitRef {
            trait_sym: bound.trait_sym,
            args: bound.args.iter().map(|a| ty::substitute(a, &map)).collect(),
            span: bound.span,
        };
        // What a library's `on tick` and its events ask of the state they are lent. All of them are
        // missing, or none; and what else they ask of it, `Share`, comes with them.
        let is_event = |b: &TraitRef| self.res.symbol(b.trait_sym).name.starts_with(dz_ast::EVENT);
        let mut events = def.bounds.iter().filter(|b| is_event(b));
        if events.any(|b| !self.table.implements(chosen, &wanted(b))) {
            self.no_handlers(def, chosen, span);
            return false;
        }
        for bound in &def.bounds {
            let wanted = wanted(bound);
            if self.table.implements(chosen, &wanted) {
                continue;
            }
            let t = self.name_of(chosen);
            let shown = self.trait_ref_name(&wanted);
            let p = def.name();
            // `ref A`'s bound is the language's, and nothing implements it by hand.
            if Some(bound.trait_sym) == self.table.reference_trait {
                self.error_help(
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
            let crossing = self.table.crossing_of(bound.trait_sym);
            if crossing.is_some_and(|which| self.state_not_shared(chosen, which, span, named)) {
                return false;
            }
            // A type the language provides has no module for an `impl` to live in, so the
            // way to give it a trait is a struct around it (spec §7.6).
            let help = if let Some(help) = self.unbounded_help(chosen, &shown) {
                help
            } else if let Some(why) = self.handle_not_cloned(chosen, bound.trait_sym) {
                why
            } else if let Some(base) = self.table.not_inherited_from(chosen, bound.trait_sym) {
                self.not_inherited_help(chosen, bound.trait_sym, base)
            } else if self.trait_out_of_reach(bound.trait_sym) {
                self.out_of_reach_help(bound.trait_sym)
            } else if let Some(which) = self.table.crossing_of(bound.trait_sym) {
                // Worked out from the fields, so no `impl` gives it: say what stands in the way.
                let blocker = self.table.crossing_blocker(chosen, which);
                let why = blocker
                    .as_ref()
                    .map(|b| format!("{}: ", self.describe_blocker(b)))
                    .unwrap_or_default();
                // A library's own type, which its recipe may say it of (D-0236).
                let theirs = blocker.as_ref().and_then(|b| b.ty.named()).filter(|s| {
                    self.ws.module(self.res.symbol(*s).module).foreign.is_some()
                        && matches!(which, threads::Crossing::Send)
                });
                let recipe = theirs.and_then(|s| {
                    let header =
                        &self.ws.module(self.res.symbol(s).module).foreign.as_ref()?.header;
                    let path = self.res.cpp_path(s)?;
                    let name = header
                        .decls
                        .iter()
                        .find(|d| d.cpp == path && d.kind.is_type())?
                        .qualified();
                    Some(format!(
                        "; where the library allows it, its recipe says so, `send = [\"{name}\"]` \
                         (spec §15.1)"
                    ))
                });
                let own_it = blocker.as_ref().and_then(|b| self.own_it_help(b, which));
                let recipe = own_it.or(recipe).unwrap_or_default();
                format!(
                    "{why}a type is `{shown}` exactly when everything it holds is, and a raw \
                     pointer that is not `own`, a view, an `Rc` or a value whose drop is the main \
                     thread's never is; share through a `Mutex` or an atomic instead (spec \
                     §22.2){recipe}"
                )
            } else if let Some(help) = self.by_what_it_holds(chosen, &wanted) {
                help
            } else if chosen.named().is_some() {
                format!("implement it: `impl {shown} for {t} {{ … }}` (spec §7.6)")
            } else {
                format!(
                    "`{t}` is built in, and implements only what the language gives it; wrap \
                     it in a struct that implements `{shown}` (spec §7.6)"
                )
            };
            ok = false;
            let message = format!("`{t}` does not implement `{shown}`");
            // A type written once may be read more than once: one mistake, one diagnostic.
            let told = named.is_some()
                && self.diags.iter().any(|d| {
                    d.code == Some(codes::UNSATISFIED_BOUND)
                        && d.primary_span() == Some((self.file, span))
                        && d.message == message
                });
            if told {
                continue;
            }
            let whose = named.map(|n| format!("`{}`'s ", self.res.symbol(n).name));
            self.error_help(
                codes::UNSATISFIED_BOUND,
                span,
                message,
                format!("{}`{p}` is bounded by `{shown}`", whose.unwrap_or_default()),
                help,
            );
        }
        ok
    }

    /// What to do where `t` would implement `wanted` but for something it holds.
    pub(crate) fn by_what_it_holds(&self, t: &Ty, wanted: &TraitRef) -> Option<String> {
        let (part, asked) = self.table.bound_unmet(t, wanted)?;
        let (shown, needs) = (self.name_of(&part), self.trait_ref_name(&asked));
        let how = match &part {
            Ty::Param(_) => format!(": bound it, `{shown}: {needs}` (spec §8.1)"),
            Ty::Named { .. } => format!(": `impl {needs} for {shown} {{ … }}` (spec §7.6)"),
            _ => ", which it does not (spec §7.6)".to_owned(),
        };
        Some(format!(
            "`{}` implements `{}` only where `{shown}` implements `{needs}`{how}",
            self.name_of(t),
            self.trait_ref_name(wanted)
        ))
    }

    /// Does the type chosen for a trait's associated type meet the bounds the trait declares it
    /// with, `type Item : Send` (spec §8.5)? A generic body may do with `T::Item` what those
    /// bounds say, and is checked once, so nothing after this asks again. `r` is the trait with
    /// its arguments, `declared` what it declares, and `chosen` what an implementation, or the
    /// trait itself, chose.
    pub(crate) fn check_assoc_choice(
        &mut self,
        r: &TraitRef,
        declared: &AssocType,
        chosen: &AssocType,
    ) {
        let held = |t: &&Ty| !declared.bounds.is_empty() || gives_nothing(t);
        let Some(ty) = chosen.ty.as_ref().filter(held) else { return };
        let map = subst_map(r, self.table.type_params(r.trait_sym));
        // `Self` in such a bound is the type chosen: `type Item : Mul` is `Item: Mul<Item>`.
        let bounds = declared.bounds.iter().map(|b| TraitRef {
            args: b.args.iter().map(|a| self.table.subst_with(a, &map, Some(ty))).collect(),
            ..b.clone()
        });
        let bounds = bounds.collect();
        // Named in the message alone: the bounds are of the type chosen already.
        let param = ty::Param {
            id: u32::MAX,
            name: declared.name.as_str().into(),
            view: declared.is_view,
            pack: false,
            reference: false,
            bounds: None,
        };
        let def = ParamDef { param, bounds, default: None, span: declared.span };
        self.check_bounds(&def, ty, &HashMap::new(), chosen.span, Some(r.trait_sym));
    }

    /// The help for a `std` handle given for `Clone` that may hold a type derived from its own
    /// (spec §14.5, D-0232): no `impl` a program can write would give it one.
    fn handle_not_cloned(&self, t: &Ty, bound: SymbolId) -> Option<String> {
        if self.table.copy_trait() != Some(bound) {
            return None;
        }
        self.table.may_be_cut(t, &|t| self.name_of(t))
    }

    /// The help for a type nobody has chosen yet, which is what its own bounds say and no more:
    /// the bound to add. `None` for any other type.
    fn unbounded_help(&self, t: &Ty, wanted: &str) -> Option<String> {
        let shown = self.name_of(t);
        match t {
            Ty::Param(p) if p.is_field() => Some(format!(
                "`{shown}` is each field's type in turn: bound it in the loop, `#for {}: \
                 {wanted} in …` (spec §13.6)",
                shown.trim_end_matches("::Type")
            )),
            Ty::Param(_) => Some(format!(
                "`{shown}` may be any type its own bounds allow, so bound it too: `{shown}: \
                 {wanted}` (spec §8.1)"
            )),
            Ty::Assoc(p) => Some(format!(
                "`{shown}` is whatever the implementation chooses: a bound where `{}` declares \
                 it, `type {}: {wanted}`, is what every choice then meets (spec §8.5)",
                self.res.symbol(p.trait_sym).name,
                p.name
            )),
            t if self.table.self_trait_bounds(t).is_some() => Some(format!(
                "`Self` is any type implementing `{shown}`: require it of them, `trait {shown} : \
                 {wanted}` (spec §7.6)"
            )),
            _ => None,
        }
    }

    /// A pack's bounds hold of every type it was given (spec §8.7): each is checked as a
    /// parameter of one type with the same bounds would be.
    fn check_pack_bounds(
        &mut self,
        def: &ParamDef,
        chosen: &Ty,
        solved: &HashMap<u32, Ty>,
        span: Span,
        named: Option<SymbolId>,
    ) -> bool {
        let Ty::Tuple(parts) = chosen else { return true };
        // Named as written, so a refusal says `..A`, and `view ..A` where it suggests one.
        let one = ParamDef {
            param: ty::Param {
                pack: false,
                name: format!("..{}", def.param.name).into(),
                ..def.param.clone()
            },
            bounds: def.bounds.clone(),
            default: None,
            span: def.span,
        };
        let mut ok = true;
        for p in parts {
            ok &= self.check_bounds(&one, p, solved, span, named);
        }
        ok
    }

    /// Is this trait private to another module, so this one cannot implement it? `std` keeps
    /// what an `Atomic` can hold that way (spec §22.9).
    pub(crate) fn trait_out_of_reach(&self, tr: SymbolId) -> bool {
        let s = self.res.symbol(tr);
        !dz_resolve::visible_from(s.vis, s.module, self.module)
    }

    /// The help for a bound on such a trait, in place of telling the program to implement it.
    pub(crate) fn out_of_reach_help(&self, tr: SymbolId) -> String {
        format!(
            "`{}` is private to the module that declares it, which decides what implements it; \
             use one of those types",
            self.res.symbol(tr).name
        )
    }

    /// The help for `t`, which does not inherit `base`'s implementation of a
    /// `#[not_inherited]` trait because it adds fields (spec §7.3, T-0619): the
    /// implementation to write, with the base's part through the base's own.
    pub(crate) fn not_inherited_help(&self, t: &Ty, trait_sym: SymbolId, base: SymbolId) -> String {
        let shown = self.name_of(t);
        let base_name = self.res.symbol(base).name.clone();
        let tr = self.res.symbol(trait_sym).name.clone();
        let field = t
            .named()
            .and_then(|sym| self.table.struct_sig(sym))
            .and_then(|s| s.fields.get(s.inherited))
            .map(|f| f.name.clone());
        let example = match (self.table.prelude_names_of(trait_sym), field) {
            (Some("Eq"), Some(f)) => format!(
                ": `impl Eq for {shown} {{ fn eq(&self, rhs: &{shown}) -> bool {{ return \
                 {base_name}::eq(self, rhs) && {f} == rhs.{f} }} }}`"
            ),
            _ => format!(", `impl {tr} for {shown} {{ … }}`, reaching the base's part through `{base_name}`'s"),
        };
        format!(
            "`{shown}` adds fields to `{base_name}`, so it does not inherit `{base_name}`'s \
             `{tr}`, which would ignore them (spec §7.3): write its own{example}"
        )
    }
}
