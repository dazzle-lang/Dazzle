//! The signatures of a module's declarations, read before any body is (spec §17.1).

use super::*;
use crate::bounds::Given;

impl<'a> Ctx<'a> {
    /// Each variant of `owner` has a name of its own (spec §7.4, §7.5, T-0835).
    fn variants_named_once(&mut self, owner: SymbolId, variants: &[VariantSig]) {
        for (i, v) in variants.iter().enumerate() {
            let Some(first) = variants[..i].iter().find(|x| x.name == v.name) else { continue };
            let shown = self.res.symbol(owner).name.clone();
            self.diags.push(
                Diagnostic::error(
                    codes::DUPLICATE_DEFINITION,
                    format!("`{shown}` has two variants named `{}`", v.name),
                )
                .at(self.file, v.span, "declared again here")
                .with_secondary(self.file, first.span, "first declared here")
                .with_help("each variant has a name of its own; remove or rename one"),
            );
        }
    }

    /// A constant, function or variant with the name of `other`, another of them in `owner`:
    /// each is reached as `owner::name`, which would name either (spec §7.3, §7.5, T-0835).
    fn member_named_twice(&mut self, owner: SymbolId, name: &str, span: Span, other: &str) {
        let shown = self.res.symbol(owner).name.clone();
        self.error_help(
            codes::DUPLICATE_DEFINITION,
            span,
            format!("`{shown}::{name}` is declared twice"),
            format!("the name of {other} of the same type"),
            format!(
                "a type's constants, functions and variants are all reached as \
                 `{shown}::name`, so each has a name of its own; rename one (spec §7.3)"
            ),
        );
    }

    /// A field and a function member of one type with the same name (spec §7.3, T-0205):
    /// `what` is the second, at `span`, and `other` what it clashes with.
    pub(crate) fn field_method_clash(&mut self, name: &str, span: Span, what: &str, other: &str) {
        self.error_help(
            codes::FIELD_METHOD_SAME_NAME,
            span,
            format!("{what} `{name}` has the name of {other}"),
            format!("a second `{name}` in one type"),
            format!(
                "a field and a method may not share a name: inside a method a bare `{name}` \
                 would name either; rename one, a getter `{name}()` say to `get_{name}()` or \
                 the field to `m_{name}` (spec §7.3)"
            ),
        );
    }

    /// Pass 0: what names are types — one declaration's generic parameters, and the
    /// associated types a trait names but does not choose (spec §8.1, §8.5).
    ///
    /// A *method*'s own parameters are not done here. They are allocated with its
    /// signature, which is safe because nothing can name them before that signature
    /// exists — unlike a type's, which any other declaration may instantiate.
    ///
    /// **A trait's associated type is a generic parameter in disguise.** Inside the trait,
    /// `Item` is a type nobody has chosen yet, exactly like `T` inside `Buffer<T>`; the only
    /// difference is who chooses it later (§8.5). Modelling it as a `Ty::Param` means the
    /// bound checking, substitution and diagnostics built for parameters all apply to it
    /// unchanged.
    pub(super) fn collect_type_params(&mut self, item: &Item) {
        // `impl World { … }`: its methods were joined to the struct, whose parameters they
        // use (spec §7.3, D-0139).
        if matches!(&item.kind, ItemKind::Impl(i) if i.inherent) {
            return;
        }
        if let ItemKind::Impl(i) = &item.kind {
            let defs = self.declare_params(&i.generics);
            self.impl_params.insert(impls::impl_key(self.file, item, i), defs);
            return;
        }
        let Some(sym) = self.symbol_of(item) else { return };
        // Constants are recorded here too: an array length in any signature may name one,
        // and signatures come two passes later.
        if let ItemKind::Const(c) = &item.kind {
            self.const_decls.consts.insert(sym, (c.clone(), self.module, self.file));
            return;
        }
        // And what an enum's variants are, and the constants a type declares.
        if let ItemKind::Enum(e) = &item.kind {
            self.const_decls.enums.insert(sym, (e.clone(), self.module, self.file));
            return;
        }
        let members: &[Member] = match &item.kind {
            ItemKind::Struct(s) => &s.members,
            ItemKind::Union(u) => &u.methods,
            _ => &[],
        };
        for m in members {
            if let MemberKind::Const(c) = &m.kind {
                let at = (c.clone(), self.module, m.file.unwrap_or(self.file));
                self.const_decls.assoc.entry((sym, c.name.name.clone())).or_insert(at);
            }
        }
        let generics = match &item.kind {
            ItemKind::Struct(s) => &s.generics,
            ItemKind::Trait(t) => &t.generics,
            ItemKind::Union(u) => &u.generics,
            ItemKind::Fn(f) => &f.generics,
            _ => return,
        };
        // Known before any field or signature is read, since any of them may name the type
        // (spec §6.7).
        if let ItemKind::Struct(s) = &item.kind {
            if s.is_view {
                self.table.view_structs.insert(sym);
            }
        }
        // A `view` parameter may be given a view, so only something placed as a reference
        // may hold one: a `view struct`, a function, whose parameters are references'
        // places already, or a struct that is a view exactly when its `view` parameter is
        // given one, `List<view T>` (spec §6.7, T-0313).
        let holder = match &item.kind {
            ItemKind::Trait(t) => Some(("trait", t.name.name.as_str())),
            ItemKind::Union(u) => Some(("union", u.name.name.as_str())),
            _ => None,
        };
        if let Some((what, name)) = holder {
            for p in generics.params.iter().filter(|p| p.is_view) {
                let help = if what == "struct" {
                    format!(
                        "declare it `view struct {name}`, which is placed as a reference is, or \
                         drop `view` if `{}` is never given one (spec §6.7)",
                        p.name.name
                    )
                } else {
                    format!(
                        "only a function, an `impl` or a `view struct` takes a `view` \
                         parameter, and a {what} is none of them (spec §6.7)"
                    )
                };
                self.error_help(
                    codes::REF_IN_FIELD,
                    p.span,
                    format!("`{}` is a `view` parameter, so `{name}` may hold a view", p.name.name),
                    "may be given a view",
                    help,
                );
            }
        }
        if !generics.is_empty() {
            let params = self.declare_params(generics);
            self.table.type_params.insert(sym, params);
        }
        if let ItemKind::Trait(t) = &item.kind {
            let mut assoc = Vec::new();
            for m in &t.items {
                let MemberKind::TypeAlias { is_view, name, ty, .. } = &m.kind else { continue };
                // `type Item = X` on a trait chooses it for every implementer, so it is an
                // alias rather than a parameter and needs no id.
                if ty.is_some() {
                    continue;
                }
                let id = self.next_param;
                self.next_param += 1;
                assoc.push((
                    name.name.clone(),
                    ty::Param {
                        name: Arc::from(name.name.as_str()),
                        id,
                        view: *is_view,
                        pack: false,
                        reference: false,
                        bounds: None,
                    },
                ));
            }
            if !assoc.is_empty() {
                self.table.assoc_params.insert(sym, assoc);
            }
        }
    }

    /// Pass 2b: resolve `struct Button : UiElement` to the base's symbol (spec §7.3, 18.32).
    ///
    /// Only the link is made here; the base's fields are copied in afterwards by
    /// [`Ctx::flatten_bases`], which needs every link to exist first so it can work
    /// parent-first and notice a cycle instead of recursing into one.
    pub(super) fn collect_base(&mut self, item: &Item) {
        let ItemKind::Struct(s) = &item.kind else { return };
        let Some(base) = &s.base else { return };
        let Some(sym) = self.symbol_of(item) else { return };

        // A base is a plain type path, so this is `lower_type`'s work — but the errors it
        // would give ("not a type") are not the ones to give here.
        self.push_declared_params(sym);
        let ty = self.lower_path_type(base, base.span);
        self.pop_params();

        // A generic base is one instance of it, `Panel<i32>` — or, in a generic derived
        // type, one in terms of its own parameters, `Panel<T>` (T-0035). `: Panel` with no
        // arguments has been reported by the lowering, as DZ0534, and comes back an error.
        let (base_sym, base_args) = match &ty {
            Ty::Error => return,
            Ty::Named { sym: b, args } => (*b, args.clone()),
            other => {
                let shown = self.name_of(other);
                self.error_help(
                    codes::BAD_BASE,
                    base.span,
                    format!("`{shown}` cannot be a base"),
                    "not a struct",
                    "`: Base` names one struct to inherit from; a trait is implemented \
                     with `impl Trait for Type { … }` instead (spec §7.3, §7.6)",
                );
                return;
            }
        };

        let kind = self.res.symbol(base_sym).kind;
        let name = self.res.symbol(base_sym).name.clone();
        if base_sym == sym {
            self.error_help(
                codes::BAD_BASE,
                base.span,
                format!("`{name}` cannot inherit from itself"),
                "its own base",
                "a struct that contained itself would have no size (spec §7.3)",
            );
            return;
        }
        if !matches!(self.table.get(base_sym), Some(ItemSig::Struct(_)))
            || kind != SymbolKind::Struct
        {
            let what = match kind {
                SymbolKind::Trait => {
                    "a trait is implemented, not inherited from: write \
                                      `impl Trait for Type { … }` (spec §7.6)"
                }
                SymbolKind::Union => "a union is a sum type; inherit from a struct (§7.5)",
                SymbolKind::Enum => "an enum is a named integer; inherit from a struct (§7.4)",
                _ => "`: Base` names one struct to inherit from (spec §7.3)",
            };
            self.error_help(
                codes::BAD_BASE,
                base.span,
                format!("`{name}` is not a struct"),
                "not a struct",
                what,
            );
            return;
        }
        // A Dazzle struct does not inherit a C++ class (D-0148): a library's virtual
        // functions are implemented in C++ the program writes, which forwards each to a
        // Dazzle function, and the help writes that class to start from.
        if let Some(f) = self.ws.module(self.res.symbol(base_sym).module).foreign.as_ref() {
            let cpp = self.res.cpp_path(base_sym).unwrap_or_default();
            let help = match f.header.forwarders.get(cpp) {
                Some(class) => format!(
                    "write a C++ class of your own that implements it and calls a Dazzle \
                     function from each virtual function, in a C++ file the recipe's \
                     `sources` build, and import a function that makes one (spec §15.6, \
                     D-0148); to start from:\n    {}",
                    class.replace('\n', "\n    ")
                ),
                None => "derive from it in C++, in a file the recipe's `sources` build, and \
                         import that class (spec §15.6, D-0148)"
                    .to_owned(),
            };
            self.error_help(
                codes::BAD_BASE,
                base.span,
                format!("`{name}` is a C++ class, and a Dazzle struct does not inherit one"),
                "a C++ base",
                help,
            );
            return;
        }
        if let Some(ItemSig::Struct(sig)) = self.table.sigs.get_mut(&sym) {
            sig.base = Some(base_sym);
            sig.base_args = base_args;
        }
    }

    /// Whether a value of `ty`, written in the struct `sym`, holds a view whatever `sym`'s own
    /// type parameters are given: one that holds a view only as `T` does is no fault of the
    /// declaration, since `T` is a view where the instance is one.
    fn always_a_view(&self, sym: SymbolId, ty: &Ty) -> bool {
        let plain: HashMap<u32, Ty> =
            self.table.type_params(sym).iter().map(|p| (p.param.id, Ty::Int(IntTy::I32))).collect();
        self.table.stored_as_view(&self.table.subst(ty, &plain))
    }

    /// A base that holds a view makes the struct one, as a field does (spec §6.7, §7.3): its
    /// constructor would keep what it views and its caller be told nothing (T-1231).
    pub(super) fn check_base_view(&mut self, item: &Item) {
        let ItemKind::Struct(s) = &item.kind else { return };
        let (Some(base), Some(sym)) = (&s.base, self.symbol_of(item)) else { return };
        let Some(sig) = self.table.struct_sig(sym) else { return };
        let Some(base_sym) = sig.base else { return };
        let ty = Ty::Named { sym: base_sym, args: sig.base_args.clone() };
        if self.table.is_view_struct(sym) || !self.always_a_view(sym, &ty) {
            return;
        }
        let shown = self.name_of(&ty);
        let owner = self.res.symbol(sym).name.clone();
        self.error_help(
            codes::REF_IN_FIELD,
            base.span,
            format!(
                "`{owner}` cannot inherit from `{shown}`, which {}",
                self.table.stored_view_word(&ty)
            ),
            "a view lives only where a reference does",
            format!(
                "declare `{owner}` a `view struct`, which is itself placed as a reference is \
                 (spec §6.7, §7.3)"
            ),
        );
    }

    /// Pass 2c: copy each base's fields into the types that inherit them (18.32).
    ///
    /// The base's fields come first and the type's own follow, so a field index means the
    /// same thing everywhere and a `&Derived` is a `&Base` at offset zero. Walking
    /// parent-first is what lets a chain of three work from one pass: by the time a type
    /// is flattened its base already holds *its* base's fields.
    ///
    /// Only the types of the layer being checked: an earlier layer's are flattened already,
    /// and doing one again would give it its base's fields twice.
    pub(super) fn flatten_bases(&mut self, in_layer: &dyn Fn(ModuleId) -> bool) {
        let res = self.res;
        let (with_base, earlier): (Vec<SymbolId>, Vec<SymbolId>) = self
            .table
            .sigs
            .iter()
            .filter_map(|(sym, sig)| match sig {
                ItemSig::Struct(s) if s.base.is_some() => Some(*sym),
                _ => None,
            })
            .partition(|s| in_layer(res.symbol(*s).module));

        // Deterministic order: the map's iteration order is not, and a cycle's diagnostic
        // must land on the same struct every run.
        let mut with_base = with_base;
        with_base.sort_by_key(|s| s.0);

        let mut done: HashSet<SymbolId> = earlier.into_iter().collect();
        for sym in with_base {
            self.flatten_one(sym, &mut done, &mut Vec::new());
        }
    }

    /// Flatten one type, its bases first. `chain` is the path taken to get here, which is
    /// how a cycle is caught and named.
    fn flatten_one(
        &mut self,
        sym: SymbolId,
        done: &mut HashSet<SymbolId>,
        chain: &mut Vec<SymbolId>,
    ) {
        if done.contains(&sym) {
            return;
        }
        let (base, base_args) = match self.table.get(sym) {
            Some(ItemSig::Struct(s)) => (s.base, s.base_args.clone()),
            _ => return,
        };
        let Some(base) = base else {
            done.insert(sym);
            return;
        };
        if chain.contains(&sym) {
            // Break the link before reporting, so nothing downstream can walk the cycle.
            if let Some(ItemSig::Struct(s)) = self.table.sigs.get_mut(&sym) {
                s.base = None;
            }
            let names: Vec<String> = chain
                .iter()
                .chain(std::iter::once(&sym))
                .map(|s| self.res.symbol(*s).name.clone())
                .collect();
            let span = self.res.symbol(sym).span;
            let file = self.res.symbol(sym).file;
            self.diags.push(
                dz_diag::Diagnostic::error(
                    codes::BAD_BASE,
                    format!("`{}` inherits from itself", names.last().cloned().unwrap_or_default()),
                )
                .at(file, span, "this base chain comes back round")
                .with_help(format!(
                    "the chain is {} — a struct cannot contain itself (spec §7.3)",
                    names.join(" : ")
                )),
            );
            done.insert(sym);
            return;
        }
        chain.push(sym);
        self.flatten_one(base, done, chain);
        chain.pop();

        // The base may have lost its link to a cycle just above.
        let Some(ItemSig::Struct(base_sig)) = self.table.get(base) else {
            done.insert(sym);
            return;
        };
        // A generic base's fields are this type's at the base's arguments: `Panel<T>`'s
        // `value: T` is `value: i32` in `Button : Panel<i32>` (T-0035).
        let map: HashMap<u32, Ty> = self
            .table
            .type_params(base)
            .iter()
            .map(|p| p.param.id)
            .zip(base_args.iter().cloned())
            .collect();
        let base_fields: Vec<FieldSig> = base_sig
            .fields
            .iter()
            .map(|f| FieldSig {
                declared_in: Some(f.declared_in.unwrap_or(base)),
                ty: ty::substitute(&f.ty, &map),
                ..f.clone()
            })
            .collect();
        let base_polymorphic = base_sig.polymorphic;

        // A field redeclared in the derived type is an error, not a hiding: two fields of
        // one name in one type would make `self.x` mean two things (spec §7.3).
        let own: Vec<(String, Span)> = match self.table.get(sym) {
            Some(ItemSig::Struct(s)) => s.fields.iter().map(|f| (f.name.clone(), f.span)).collect(),
            _ => Vec::new(),
        };
        for (name, span) in &own {
            if let Some(b) = base_fields.iter().find(|f| &f.name == name) {
                let base_name = self.res.symbol(base).name.clone();
                let decl_in = b.declared_in.unwrap_or(base);
                let file = self.res.symbol(sym).file;
                self.diags.push(
                    dz_diag::Diagnostic::error(
                        codes::SHADOWS_BASE_MEMBER,
                        format!("field `{name}` is already inherited from `{base_name}`"),
                    )
                    .at(file, *span, "redeclared here")
                    .with_label(dz_diag::Label::secondary(
                        self.res.symbol(decl_in).file,
                        b.span,
                        "inherited from here",
                    ))
                    .with_help(
                        "a name means one thing in a type, whichever declaration it came \
                         from — rename this field, or drop it and use the base's (spec §7.3)"
                            .to_owned(),
                    ),
                );
            }
        }

        // Nor may a field and a method share a name across the chain, one inherited and the
        // other this type's own (T-0205): a bare name in a method would mean either.
        let mut base_methods: Vec<String> = Vec::new();
        let mut up = Some(base);
        while let Some(b) = up {
            let Some(ItemSig::Struct(s)) = self.table.get(b) else { break };
            base_methods.extend(s.overloads.keys().cloned());
            up = s.base;
        }
        // In declaration order, so the diagnostics are too; a second method of one name is
        // keyed `name#1` and was told already, by its first.
        let own_methods: Vec<(String, Span, Option<FileId>)> = match self.table.get(sym) {
            Some(ItemSig::Struct(s)) => s
                .method_keys
                .iter()
                .filter(|k| !k.contains('#'))
                .filter_map(|k| {
                    Some((k.clone(), s.methods.get(k)?.span, s.method_files.get(k).copied()))
                })
                .collect(),
            _ => Vec::new(),
        };
        let base_name = self.res.symbol(base).name.clone();
        let saved_file = std::mem::replace(&mut self.file, self.res.symbol(sym).file);
        for (name, span, file) in &own_methods {
            if base_fields.iter().any(|f| &f.name == name) {
                let other = format!("a field inherited from `{base_name}`");
                let written = file.unwrap_or(self.file);
                let here = std::mem::replace(&mut self.file, written);
                self.field_method_clash(name, *span, "method", &other);
                self.file = here;
            }
        }
        for (name, span) in &own {
            if base_methods.contains(name) {
                let other = format!("a method inherited from `{base_name}`");
                self.field_method_clash(name, *span, "field", &other);
            }
        }
        self.file = saved_file;

        if let Some(ItemSig::Struct(s)) = self.table.sigs.get_mut(&sym) {
            s.inherited = base_fields.len();
            let mut fields = base_fields;
            fields.append(&mut s.fields);
            s.fields = fields;
            s.polymorphic = s.polymorphic || base_polymorphic;
        }
        done.insert(sym);
    }

    /// Pass 1: bounds and trait lists (spec §7.6, §8.1).
    ///
    /// Separate from pass 0 because `struct Vec3 : Mul<f32>` has to check its argument
    /// count against `Mul`'s parameter list, and `Mul` may be declared afterwards.
    pub(super) fn collect_trait_refs(&mut self, item: &Item) {
        if matches!(&item.kind, ItemKind::Impl(i) if i.inherent) {
            return;
        }
        if let ItemKind::Impl(i) = &item.kind {
            self.impl_header(item, i);
            return;
        }
        let Some(sym) = self.symbol_of(item) else { return };
        let traits = match &item.kind {
            ItemKind::Trait(t) => t.supertraits.as_slice(),
            _ => &[][..],
        };

        // A parameter's bounds are resolved here for the same reason, and the parameters
        // themselves already exist, so this fills them in rather than reallocating.
        let generics = match &item.kind {
            ItemKind::Struct(s) => Some(&s.generics),
            ItemKind::Trait(t) => Some(&t.generics),
            ItemKind::Union(u) => Some(&u.generics),
            ItemKind::Fn(f) => Some(&f.generics),
            _ => None,
        };
        if let Some(g) = generics {
            self.push_declared_params(sym);
            self.resolve_param_bounds(sym, g);
            self.pop_params();
        }

        // Associated types, before any signature: a method may return one and be written
        // above it, and order never matters inside a declaration (spec §8.5).
        let members = match &item.kind {
            ItemKind::Struct(s) => Some(s.members.as_slice()),
            ItemKind::Trait(t) => Some(t.items.as_slice()),
            _ => None,
        };
        if let Some(members) = members {
            self.push_declared_params(sym);
            let decls = self.collect_assoc_types(members);
            self.pop_params();
            // Inside the trait's own default bodies an associated type is a parameter, and
            // what it may do is what its declaration bounds it by: `type Iter : Iterate`
            // makes `Iter` an iterator there, as `C::Iter` is one outside (spec §8.5).
            let params = self.table.assoc_params(sym).to_vec();
            for (name, param) in params {
                let Some(decl) = decls.iter().find(|d| d.name == name) else { continue };
                let me = Ty::Param(param.clone());
                let bounds: Vec<TraitRef> = decl
                    .bounds
                    .iter()
                    .map(|b| TraitRef {
                        trait_sym: b.trait_sym,
                        args: b
                            .args
                            .iter()
                            .map(|a| ty::substitute_with(a, &HashMap::new(), Some(&me)))
                            .collect(),
                        span: b.span,
                    })
                    .collect();
                if !bounds.is_empty() {
                    self.table.param_bounds.insert(param.id, bounds);
                }
            }
            if !decls.is_empty() {
                self.table.assoc_decls.insert(sym, decls);
            }
        }

        if !traits.is_empty() {
            self.push_declared_params(sym);
            // A supertrait obliges the eventual implementer, so it is applied to `Self`:
            // `trait Ord : Eq` means every `Ord` is also an `Eq`.
            let self_ty = Ty::SelfTy;
            let resolved: Vec<TraitRef> =
                traits.iter().filter_map(|t| self.trait_bound(t, &self_ty)).collect();
            self.pop_params();
            self.table.declared_traits.insert(sym, resolved);
        }
    }

    /// One declaration's associated types (spec §8.5).
    pub(crate) fn collect_assoc_types(&mut self, members: &[Member]) -> Vec<AssocType> {
        let mut out: Vec<AssocType> = Vec::new();
        for m in members {
            let MemberKind::TypeAlias { is_view, name, bounds, ty } = &m.kind else { continue };
            if out.iter().any(|a| a.name == name.name) {
                let n = name.name.clone();
                self.error(
                    codes::DUPLICATE_FIELD,
                    name.span,
                    format!("associated type `{n}` is declared twice"),
                    "duplicate associated type",
                );
            }
            // A bound is on whatever the implementer chooses, so `Self` in it means that
            // implementer: `type Item : Format`.
            self.push_params(&[]);
            if let Some(item) = self.param_in_scope(&name.name) {
                self.set_self_ty(item);
            }
            let bounds = bounds.iter().filter_map(|b| self.trait_bound(b, &Ty::SelfTy)).collect();
            self.pop_params();
            out.push(AssocType {
                name: name.name.clone(),
                ty: ty.as_ref().map(|t| self.lower_type(t)),
                bounds,
                span: name.span,
                is_view: *is_view,
            });
        }
        out
    }

    /// The bounds a parameter is declared with, applied to `on`. `ref A` is bound by
    /// `Reference` without saying so, which gives it `A::Target` and makes every use check
    /// that it was given a reference (spec §22.8).
    pub(crate) fn param_bounds(&mut self, p: &dz_ast::GenericParam, on: &Ty) -> Vec<TraitRef> {
        let mut bounds: Vec<TraitRef> =
            p.bounds.iter().filter_map(|b| self.trait_bound(b, on)).collect();
        if let (true, Some(trait_sym)) = (p.is_ref, self.table.reference_trait) {
            bounds.insert(0, TraitRef { trait_sym, args: Vec::new(), span: p.name.span });
        }
        bounds
    }

    /// Fill in the bounds and defaults of parameters pass 0 allocated.
    fn resolve_param_bounds(&mut self, sym: SymbolId, g: &Generics) {
        let mut defs = self.table.type_params.get(&sym).cloned().unwrap_or_default();
        for (def, p) in defs.iter_mut().zip(&g.params) {
            // A bound on `T` is applied to `T` itself, so `T: Mul` means `T: Mul<T>`.
            let self_ty = Ty::Param(def.param.clone());
            def.bounds = self.param_bounds(p, &self_ty);
            def.default = p.default.as_ref().map(|t| self.lower_type(t));
            self.table.param_bounds.insert(def.param.id, def.bounds.clone());
        }
        // A default meets the bounds of its own parameter. One that names `Self` does or does
        // not where the trait is applied to something (`Ctx::trait_args`).
        for (i, (def, p)) in defs.iter().zip(&g.params).enumerate() {
            let (Some(t), Some(written)) = (&def.default, &p.default) else { continue };
            if t.mentions_self() || def.param.pack {
                continue;
            }
            let mut args: Vec<Ty> = defs.iter().map(ParamDef::as_arg).collect();
            args[i] = t.clone();
            self.hold_to_bounds(sym, &args, vec![Given::whole(i, written.span)]);
        }
        self.table.type_params.insert(sym, defs);
    }

    /// The struct a bare union variant carries. A bare variant always names one; a variant
    /// with no payload is written `Point {}`, so a misspelt or missing struct is an error
    /// rather than a silently empty variant (spec §7.5, 18.45).
    fn carried_struct(&mut self, v: &dz_ast::Variant) -> Option<SymbolId> {
        let name = v.name.name.as_str();
        let found = if self.param_in_scope(name).is_some() || builtin_type(name).is_some() {
            None
        } else {
            self.res.lookup_in_file(self.module, self.file, name)
        };
        let help = format!(
            "a variant with no payload is written `{name} {{}}`; a bare `{name}` carries the \
             struct of that name (spec §7.5)"
        );
        let Some(sym) = found else {
            self.error_help(
                codes::BAD_VARIANT,
                v.name.span,
                format!("no struct named `{name}` for this variant to carry"),
                "not a struct in scope",
                help,
            );
            return None;
        };
        let symbol = self.res.symbol(sym);
        if symbol.kind != SymbolKind::Struct {
            let what = symbol.kind.describe();
            self.error_help(
                codes::BAD_VARIANT,
                v.name.span,
                format!("`{name}` is a {what}, so a variant cannot carry it"),
                format!("names a {what}"),
                help,
            );
            return None;
        }
        // A bare name has nowhere to write type arguments.
        if !self.table.type_params(sym).is_empty() {
            self.error_help(
                codes::BAD_VARIANT,
                v.name.span,
                format!("`{name}` is generic, so a bare variant cannot carry it"),
                "needs type arguments",
                format!(
                    "declare the payload as fields — `{name} {{ value: {name}<…> }}` (spec §7.5)"
                ),
            );
            return None;
        }
        Some(sym)
    }

    pub(super) fn collect_item(&mut self, item: &Item) {
        if matches!(&item.kind, ItemKind::Impl(i) if i.inherent) {
            return;
        }
        if let ItemKind::Impl(i) = &item.kind {
            self.impl_methods(item, i);
            return;
        }
        let Some(sym) = self.symbol_of(item) else {
            return;
        };
        match &item.kind {
            // Removed by the driver before this phase (spec §12.10).
            ItemKind::CfgIf(_) => {}
            ItemKind::Struct(s) => {
                // A type's parameters are in scope for every one of its members (§8.1).
                self.push_declared_params(sym);
                let sig = self.collect_struct(sym, &s.members);
                self.table.sigs.insert(sym, ItemSig::Struct(sig));
                self.pop_params();
            }
            ItemKind::Trait(t) => {
                if item.attrs.iter().any(|a| a.name.name == "not_inherited") {
                    self.table.not_inherited.insert(sym);
                }
                self.push_declared_params(sym);
                let mut bad = false;
                for m in &t.items {
                    bad |= self.refuse_in_trait(m, "a trait");
                }
                let sig = if bad {
                    // Its methods are read all the same, so that what uses them is not told too.
                    let methods = t.items.iter().filter(|m| {
                        matches!(m.kind, MemberKind::Fn(_) | MemberKind::TypeAlias { .. })
                    });
                    self.collect_struct(sym, &methods.cloned().collect::<Vec<_>>())
                } else {
                    self.collect_struct(sym, &t.items)
                };
                self.table.sigs.insert(sym, ItemSig::Trait(sig));
                self.pop_params();
            }
            ItemKind::Union(u) => {
                self.push_declared_params(sym);
                let variants: Vec<VariantSig> = u
                    .variants
                    .iter()
                    .map(|v| VariantSig {
                        name: v.name.name.clone(),
                        fields: v.fields.iter().map(|f| self.field_sig(sym, f)).collect(),
                        span: v.name.span,
                        carries: if v.has_payload { None } else { self.carried_struct(v) },
                    })
                    .collect();
                // A union is stored like any value, so its payload holds no view (§6.7).
                for (v, sig) in u.variants.iter().zip(&variants) {
                    for (f, field) in v.fields.iter().zip(&sig.fields) {
                        self.check_view_storage(&field.ty, f.ty.span, "a union's payload");
                    }
                    if let Some(carried) = sig.carries {
                        let ty = Ty::Named { sym: carried, args: Vec::new() };
                        self.check_view_storage(&ty, v.name.span, "a union's payload");
                    }
                    for (i, f) in v.fields.iter().enumerate() {
                        if v.fields[..i].iter().any(|x| x.name.name == f.name.name) {
                            self.error(
                                codes::DUPLICATE_FIELD,
                                f.name.span,
                                format!(
                                    "field `{}` of `{}` is declared twice",
                                    f.name.name, v.name.name
                                ),
                                "duplicate field",
                            );
                        }
                    }
                }
                self.variants_named_once(sym, &variants);
                let methods = self.collect_struct(sym, &u.methods);
                for v in &variants {
                    if let Some(m) = methods.methods.get(&v.name) {
                        self.member_named_twice(sym, &v.name, m.span, "a variant");
                    }
                }
                self.reserved_union_method(&methods);
                self.table.sigs.insert(sym, ItemSig::Union { variants, methods });
                self.pop_params();
            }
            ItemKind::Enum(e) => {
                let backing = match &e.backing {
                    Some(t) => match self.lower_type(t) {
                        Ty::Int(i) => i,
                        other => {
                            if !other.is_error() {
                                let shown = self.name_of(&other);
                                self.error_help(
                                    codes::TYPE_MISMATCH,
                                    t.span,
                                    format!("`{shown}` is not a valid enum backing type"),
                                    "must be an integer type",
                                    "enums are named integers (spec §7.4)",
                                );
                            }
                            IntTy::I32
                        }
                    },
                    None => IntTy::I32,
                };
                let variants: Vec<VariantSig> = e
                    .variants
                    .iter()
                    .map(|v| VariantSig {
                        name: v.name.name.clone(),
                        fields: Vec::new(),
                        span: v.name.span,
                        carries: None,
                    })
                    .collect();
                self.variants_named_once(sym, &variants);
                let values = self.variant_values(sym, e);
                let flags = item.attrs.iter().any(|a| a.name.name == "flags");
                if flags {
                    self.flags_variants_are_bits(e, &values);
                }
                let methods = self.collect_struct(sym, &e.methods);
                for v in &variants {
                    if let Some(m) = methods.methods.get(&v.name) {
                        // Told in the file its block is in.
                        let file = methods.method_files.get(&v.name).copied().unwrap_or(self.file);
                        let saved = std::mem::replace(&mut self.file, file);
                        self.member_named_twice(sym, &v.name, m.span, "a variant");
                        self.file = saved;
                    }
                }
                self.reserved_enum_method(&methods, flags);
                let methods = Box::new(methods);
                self.table.sigs.insert(
                    sym,
                    ItemSig::Enum { backing, variants, values, foreign: false, flags, methods },
                );
            }
            ItemKind::Fn(f) => {
                let sig = self.fn_sig(f, &item.attrs, item.vis, Some(sym));
                self.check_test_attribute(item, f, &sig, sym);
                self.check_main(f, &sig);
                self.table.sigs.insert(sym, ItemSig::Fn(sig));
            }
            ItemKind::Const(c) => {
                let ty = match &c.ty {
                    Some(t) => self.lower_type(t),
                    // Without an annotation the value decides, by what its literals and
                    // the constants it names make it — defaulted as a literal is (§2.5).
                    None => {
                        let (m, f) = (self.module, self.file);
                        self.const_value_type(&c.value, m, f, 0).defaulted()
                    }
                };
                self.table.sigs.insert(sym, ItemSig::Const(ty));
            }
            ItemKind::Static(s) => {
                let ty = self.lower_type(&s.ty);
                // A static lives for the whole program, which no view's tie does (§6.7).
                self.check_view_storage(&ty, s.ty.span, "a static");
                if item.attrs.iter().any(|a| a.name.name == "thread_local") {
                    self.table.thread_locals.insert(sym);
                }
                self.table.sigs.insert(sym, ItemSig::Static(ty));
            }
            ItemKind::Impl(_)
            | ItemKind::Macro(_)
            | ItemKind::MacroInvocation(_)
            | ItemKind::Error => {}
        }
    }

    /// `#[test] fn it_adds() { … }` and `#[bench] fn adding() { … }` (spec §19 M14, M15).
    ///
    /// Both are functions a runner calls with nothing and reads nothing back from: a test
    /// either returns or panics, and a benchmark is timed. Taking an argument would leave
    /// the runner deciding what to pass, returning a value would leave it deciding what
    /// the value meant, and a generic one has no single instance to call — so all three
    /// are refused here, where the declaration is, rather than at some later point.
    fn check_test_attribute(&mut self, item: &Item, f: &FnDecl, sig: &FnSig, sym: SymbolId) {
        let which =
            ["test", "bench"].into_iter().find(|w| item.attrs.iter().any(|a| a.name.name == *w));
        let Some(which) = which else { return };
        if item.attrs.iter().any(|a| a.name.name == "test")
            && item.attrs.iter().any(|a| a.name.name == "bench")
        {
            let name = f.name.name.clone();
            self.error_help(
                codes::BAD_TEST,
                f.name.span,
                format!("`{name}` is both a test and a benchmark"),
                "one or the other",
                "a test is run once and asked whether it passed; a benchmark is run many \
                 times and asked how long it took (spec §19 M14, M15)",
            );
            return;
        }

        // Fallibility is checked before the return type, so `!-> i32` is reported as the
        // fallible signature it is rather than as a non-void return.
        let bad = if !sig.params.is_empty() {
            Some((format!("a {which} takes no arguments"), "the runner has nothing to pass"))
        } else if sig.fallible {
            Some((
                format!("a {which} is not fallible"),
                "report the failure with `panic`, which is what a failing one does",
            ))
        } else if !matches!(sig.ret, Ty::Void) {
            Some((
                format!("a {which} returns nothing"),
                "the runner has nothing to do with a value",
            ))
        } else if !sig.generics.is_empty() {
            Some((format!("a {which} has no type parameters"), "there is no instance to run"))
        } else if f.body.is_none() {
            Some((format!("a {which} needs a body"), "there is nothing to run"))
        } else {
            None
        };

        if let Some((message, label)) = bad {
            let name = f.name.name.clone();
            let how = if which == "test" {
                "a test is `#[test] fn name() { … }`; it passes by returning and fails by \
                 panicking (spec §19 M14)"
            } else {
                "a benchmark is `#[bench] fn name() { … }`; the runner times its body over \
                 many iterations (spec §19 M15)"
            };
            self.error_help(
                codes::BAD_TEST,
                f.name.span,
                format!("`{name}` cannot be a {which}: {message}"),
                label,
                how,
            );
            return;
        }
        if which == "test" {
            self.table.tests.push(sym);
        } else {
            self.table.benches.push(sym);
        }
    }

    /// The root module's `main` is called with nothing, and has nobody to give a value to
    /// (spec §3.1, T-1000). It may fail: its error is written and the program ends with 1. A
    /// library's is called by C, which has nowhere to put an error. A `main` of any other
    /// module is a function like the rest.
    fn check_main(&mut self, f: &FnDecl, sig: &FnSig) {
        if f.name.name != "main" || self.module != self.ws.root {
            return;
        }
        let bad = if !sig.params.is_empty() {
            Some((
                "`main` takes no arguments",
                "nothing calls it with one",
                "the program's arguments are `Process::args()` (spec §14.4)",
            ))
        } else if !sig.generics.is_empty() {
            Some((
                "`main` has no type parameters",
                "there is no instance to run",
                "a program starts at `fn main()` (spec §3.1)",
            ))
        } else if sig.fallible && self.ws.module(self.ws.root).is_library() {
            Some((
                "a library's `main` cannot fail",
                "C calls it, and has nowhere to put an error",
                "handle the failure in it, or export a function C can ask whether the library \
                 is ready (spec §15.5)",
            ))
        } else if !matches!(sig.ret, Ty::Void | Ty::Error) {
            Some((
                "`main` returns nothing",
                "nothing reads what it returns",
                "write `fn main()`, or `fn main() !-> void` for one that can fail; \
                 `Process::exit(code)` ends the program with a code (spec §3.1)",
            ))
        } else {
            None
        };
        if let Some((message, label, help)) = bad {
            self.error_help(codes::BAD_TEST, f.name.span, message, label, help);
        }
    }

    /// `kind` is every union's own: `s.kind()` names the active variant (spec §7.5).
    fn reserved_union_method(&mut self, methods: &StructSig) {
        // Nothing inherits from a union, so there is nothing to dispatch to (spec §7.5).
        for m in methods.methods.values().filter(|m| m.dispatch != Dispatch::Static) {
            self.error_help(
                codes::RESERVED_UNION_METHOD,
                m.span,
                "a union's method cannot be `virtual` or `override`",
                "nothing inherits from a union",
                "remove `virtual` / `override` (spec §7.3, §7.5)",
            );
        }
        if let Some(m) = methods.methods.get("kind") {
            self.error_help(
                codes::RESERVED_UNION_METHOD,
                m.span,
                "a union cannot declare a method named `kind`",
                "every union already has `kind()`",
                "`s.kind()` names the active variant (spec §7.5); choose another name",
            );
        }
    }

    /// What every enum has already (spec §7.4), which a method of its own would hide.
    fn reserved_enum_method(&mut self, methods: &StructSig, flags: bool) {
        let (has, by): (&[&str], _) = match flags {
            true => (&["has", "insert", "remove"], "every `#[flags]` enum"),
            false => (&["name", "variants", "from_name", "from_value"], "every enum"),
        };
        for name in has {
            let Some(m) = methods.methods.get(*name) else { continue };
            let file = methods.method_files.get(*name).copied().unwrap_or(self.file);
            let saved = std::mem::replace(&mut self.file, file);
            self.error_help(
                codes::RESERVED_UNION_METHOD,
                m.span,
                format!("an enum cannot declare a method named `{name}`"),
                format!("{by} already has `{name}`"),
                "choose another name (spec §7.4)",
            );
            self.file = saved;
        }
    }

    fn collect_struct(&mut self, sym: SymbolId, members: &[Member]) -> StructSig {
        let mut sig = StructSig {
            // Resolved in pass 1, because a method may return one and be written above it.
            assoc_types: self.table.assoc_decls.get(&sym).cloned().unwrap_or_default(),
            ..StructSig::default()
        };
        for m in members {
            // A method from an `impl World { … }` block is read in the file it is written in,
            // through that file's imports (spec §7.3, D-0139).
            let saved_file = m.file.map(|f| std::mem::replace(&mut self.file, f));
            if let (Some(f), MemberKind::Fn(decl)) = (m.file, &m.kind) {
                let taken = sig.overloads.get(&decl.name.name).map_or(0, Vec::len);
                let key = if taken == 0 {
                    decl.name.name.clone()
                } else {
                    format!("{}#{taken}", decl.name.name)
                };
                sig.method_files.insert(key, f);
            }
            self.collect_struct_member(sym, m, &mut sig);
            if let Some(f) = saved_file {
                self.file = f;
            }
        }
        self.finish_struct_sig(sym, sig)
    }

    fn collect_struct_member(&mut self, sym: SymbolId, m: &Member, sig: &mut StructSig) {
        {
            match &m.kind {
                // Removed by the driver before this phase (spec §12.10).
                MemberKind::CfgIf(_) => {}
                MemberKind::Const(c) => {
                    let ty = match &c.ty {
                        Some(t) => self.lower_type(t),
                        None => {
                            self.error_help(
                                codes::NO_CONTEXT_FOR_LITERAL,
                                c.name.span,
                                format!("`{}` needs its type written", c.name.name),
                                "no type",
                                "a constant declared in a type writes its type: \
                                 `const Global: ^mut Allocator = …` (spec §7.3)",
                            );
                            Ty::Error
                        }
                    };
                    if sig.consts.iter().any(|x| x.name == c.name.name) {
                        self.member_named_twice(sym, &c.name.name, c.name.span, "a constant");
                    } else if sig.overloads.contains_key(&c.name.name) {
                        self.member_named_twice(sym, &c.name.name, c.name.span, "a function");
                    }
                    sig.consts.push(AssocConst {
                        name: c.name.name.clone(),
                        ty,
                        vis: m.vis,
                        span: c.name.span,
                        foreign: None,
                    });
                }
                MemberKind::Field(f) => {
                    let mut field = self.field_sig(sym, f);
                    // Visibility lives on the member, not the field node.
                    field.vis = m.vis;
                    // A view lives only where a reference does, so only a `view struct`,
                    // placed as a reference is, may hold one (spec §6.7, D-0093). A field that
                    // holds one only as a `view T` of the struct's own does is fine: the
                    // instance is a view where `T` is.
                    if !self.table.is_view_struct(sym)
                        && !matches!(field.ty, Ty::Ref { .. })   // a bare `&T` has its own message below
                        && self.always_a_view(sym, &field.ty)
                    {
                        let shown = self.name_of(&field.ty);
                        let owner = self.res.symbol(sym).name.clone();
                        let mut d = Diagnostic::error(
                            codes::REF_IN_FIELD,
                            format!(
                                "a struct field cannot hold `{shown}`, which {}",
                                self.table.stored_view_word(&field.ty)
                            ),
                        )
                        .at(
                            self.file,
                            f.ty.span,
                            "a view lives only where a reference does",
                        );
                        // Text a literal gives is usually what a `&str` field was for, and
                        // the type that holds it is there (T-0412). A suggestion, not certain:
                        // a value that is not static text would then be refused elsewhere.
                        if field.ty == Ty::Str {
                            d = d
                                .with_help(
                                    "text that never dies, a literal's or a constant's, is \
                                     `const &str`, which a field may hold (spec §5.3)",
                                )
                                .with_help(format!(
                                    "otherwise store a `String`, declare `{owner}` a `view \
                                     struct`, which is itself placed as a reference is, or keep \
                                     the text in a local (spec §6.7)"
                                ))
                                .with_suggestion(
                                    "write `const &str`",
                                    vec![Edit {
                                        file: self.file,
                                        span: f.ty.span,
                                        text: "const &str".to_owned(),
                                    }],
                                );
                        } else {
                            d = d.with_help(format!(
                                "declare `{owner}` a `view struct`, which is itself placed as a \
                                 reference is, or keep the view in a local (spec §6.7)"
                            ));
                        }
                        self.diags.push(d);
                    }
                    // A reference cannot be stored in a field (spec §5.2, §18.3). This one
                    // rule is what lets Dazzle skip lifetime analysis entirely. A `view
                    // struct` may hold one (D-0093), since it is placed as a reference is.
                    let in_view = self.table.is_view_struct(sym);
                    if let (Ty::Ref { .. }, true, Some(d)) = (&field.ty, in_view, &f.default) {
                        // Bound by the constructor or the literal, never by a default: the
                        // constructor's opening statements are where it is bound (§6.7).
                        self.error_help(
                            codes::REF_FIELD_UNBOUND,
                            d.span,
                            format!("reference field `{}` cannot have a default", field.name),
                            "a default here",
                            "a reference field is given its referent by each literal, or by \
                             the constructor's opening statements (spec §6.7)",
                        );
                    }
                    if let (Ty::Ref { .. }, false) = (&field.ty, in_view) {
                        let shown = self.name_of(&field.ty);
                        self.error_help(
                            codes::REF_IN_FIELD,
                            f.ty.span,
                            format!("a struct field cannot hold `{shown}`"),
                            "references live only on the stack",
                            "use `^T` for a stored pointer — a reference in a field could \
                             outlive what it points at, and Dazzle has no lifetimes to \
                             catch that (spec §5.2)",
                        );
                    }
                    if sig.fields.iter().any(|x| x.name == field.name) {
                        let name = field.name.clone();
                        self.error(
                            codes::DUPLICATE_FIELD,
                            f.name.span,
                            format!("field `{name}` is declared twice"),
                            "duplicate field",
                        );
                    }
                    if sig.overloads.contains_key(&field.name) {
                        self.field_method_clash(
                            &field.name,
                            f.name.span,
                            "field",
                            "a method of the same type",
                        );
                    }
                    sig.fields.push(field);
                }
                MemberKind::Fn(f) => {
                    let s = self.fn_sig(f, &m.attrs, m.vis, None);
                    // One `virtual` anywhere in the chain makes the whole type
                    // polymorphic, which decides its destructor and whether it can be
                    // memcpy'd (spec §7.3, 18.32). `flatten_bases` carries it downward.
                    if f.dispatch != Dispatch::Static {
                        sig.polymorphic = true;
                    }
                    let name = f.name.name.clone();
                    let taken = sig.overloads.get(&name).map_or(0, Vec::len);
                    if taken == 0 && sig.fields.iter().any(|x| x.name == name) {
                        self.field_method_clash(
                            &name,
                            f.name.span,
                            "method",
                            "a field of the same type",
                        );
                    }
                    if taken == 0 && sig.consts.iter().any(|x| x.name == name) {
                        self.member_named_twice(sym, &name, f.name.span, "a constant");
                    }
                    let key = if taken == 0 { name.clone() } else { format!("{name}#{taken}") };
                    sig.overloads.entry(name).or_default().push(key.clone());
                    sig.method_keys.push(key.clone());
                    sig.methods.insert(key, s);
                }
                MemberKind::Ctor(f) => {
                    let s = self.fn_sig(f, &m.attrs, m.vis, None);
                    sig.ctors.push(s);
                }
                MemberKind::Tie(t) => {
                    // `tie @[T]`: `T` is in scope while the paths' keys are lowered, as a
                    // parameter of the tie alone (spec §22.8).
                    let key = match &t.name {
                        dz_ast::TieName::Keyed(k) => {
                            let id = self.next_param;
                            self.next_param += 1;
                            Some(ParamDef {
                                param: ty::Param {
                                    id,
                                    name: Arc::from(k.name.as_str()),
                                    view: false,
                                    pack: false,
                                    reference: false,
                                    bounds: None,
                                },
                                bounds: Vec::new(),
                                default: None,
                                span: k.span,
                            })
                        }
                        _ => None,
                    };
                    if let Some(def) = &key {
                        self.push_params(std::slice::from_ref(def));
                    }
                    let keys = self.tie_keys(t.paths.iter());
                    if key.is_some() {
                        self.pop_params();
                    }
                    let tie = TieSig {
                        name: match &t.name {
                            dz_ast::TieName::Named(n) => Some(n.name.clone()),
                            dz_ast::TieName::Elements(_) | dz_ast::TieName::Keyed(_) => None,
                        },
                        paths: t.paths.clone(),
                        key: key.map(|d| d.param),
                        keys,
                        span: match &t.name {
                            dz_ast::TieName::Named(n) | dz_ast::TieName::Keyed(n) => n.span,
                            dz_ast::TieName::Elements(s) => *s,
                        },
                    };
                    if tie.key.is_some() {
                        if sig.keyed_tie.is_some() {
                            self.error_help(
                                codes::TIE_DECLARED_TWICE,
                                tie.span,
                                "a type declares `@[…]` twice".to_owned(),
                                "declared again here",
                                "a type keeps one part per type, named by one `tie @[T] = …`; \
                                 list everything it stands for there (spec §22.8)",
                            );
                        } else {
                            sig.keyed_tie = Some(tie);
                        }
                    } else {
                        sig.ties.push(tie);
                    }
                }
                // Already collected, in pass 1.
                MemberKind::TypeAlias { .. } | MemberKind::Error => {}
            }
        }
    }

    fn finish_struct_sig(&mut self, sym: SymbolId, mut sig: StructSig) -> StructSig {
        // In a struct or a union `Self` is that type, and is put in place here once for all that
        // reads the signature: a call, the generated C (T-0913). In a trait it is whatever
        // implements it, and stays.
        if self.res.symbol(sym).kind != SymbolKind::Trait {
            let own = self.self_type_of(sym);
            let special = sig.ctors.iter_mut().chain(&mut sig.copy).chain(&mut sig.drop);
            for f in sig.methods.values_mut().chain(special) {
                *f = check::instantiate_self(f, &own);
            }
            for c in &mut sig.consts {
                c.ty = ty::substitute_with(&c.ty, &HashMap::new(), Some(&own));
            }
        }
        // A tie standing for a whole field is the field's own, as fields tied together are
        // one span of validity; everything that reads a field reads this (spec §6.7).
        for t in &sig.ties {
            let Some(name) = &t.name else { continue };
            for p in t.paths.iter().filter(|p| p.steps.is_empty()) {
                if let Some(f) = sig.fields.iter_mut().find(|f| f.name == p.root.name) {
                    f.tie.get_or_insert_with(|| name.clone());
                }
            }
        }
        sig
    }

    pub(crate) fn duplicate_special(&mut self, span: Span, what: &str) {
        self.error_help(
            codes::DUPLICATE_SPECIAL_MEMBER,
            span,
            format!("`{what}` is declared twice"),
            format!("a struct may declare at most one `{what}`"),
            "the three special members are a constructor, `clone` and `drop`, and there is \
             one of each (spec §6.1)",
        );
    }
}
