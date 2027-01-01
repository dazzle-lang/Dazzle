//! Implementations: `impl Trait for Type` (spec §7.6).
//!
//! An `impl` is the only way a trait is implemented. It may be written in the trait's
//! module or the type's — the orphan rule — which is what lets code that never saw the
//! type add behaviour to it (an editor module implementing `Inspect` for an engine's
//! structs, or for `f32`), while guaranteeing that any code which can see both the trait
//! and the type can see the one implementation that joins them.
//!
//! This file holds the signature passes for implementations and the queries every later
//! phase asks: which implementations apply to a type, whether a type implements a trait,
//! and which implementation a call reaches.

use std::collections::HashMap;

use dz_ast::dump::type_str;
use dz_ast::*;
use dz_diag::codes;
use dz_resolve::SymbolId;
use dz_span::FileId;

use crate::ty::{self, Ty};
use crate::ParamDef;
use crate::{Ctx, ImplSig, ItemSig, TraitRef, TypeTable};

/// Which `impl` one is: its file, where it starts, and `Trait for Type` as written, since all that one
/// macro invocation expands to starts where the invocation does (T-0990).
pub(crate) type ImplKey = (FileId, u32, String);

pub(crate) fn impl_key(file: FileId, item: &Item, i: &ImplDecl) -> ImplKey {
    let of = |p: &Path| type_str(&Type { span: p.span, kind: TypeKind::Path(p.clone()) });
    let what = i.trait_path.as_ref().map(of).unwrap_or_default();
    (file, item.span.start, format!("{what} for {}", type_str(&i.self_ty)))
}

// ---------------------------------------------------------------------------
// signature passes
// ---------------------------------------------------------------------------

impl Ctx<'_> {
    /// Pass 1: what the implementation is — its trait, its type, its parameters' bounds,
    /// and its associated-type choices (spec §7.6, §8.5).
    pub(crate) fn impl_header(&mut self, item: &Item, i: &ImplDecl) {
        let key = impl_key(self.file, item, i);
        let mut defs = self.impl_params.get(&key).cloned().unwrap_or_default();
        self.push_params(&defs);
        let self_ty = self.lower_type(&i.self_ty);
        self.set_self_ty(self_ty.clone());
        // A parameter that reaches the type's `view` parameter may be given a view, so the
        // implementation must treat it as one (spec §6.7): `impl<view I: Iterate> Iterate
        // for Numbered<I>`. Otherwise its body could store an `I` anywhere. A struct that is a
        // view only through its arguments may also be implemented for a plain parameter,
        // which then applies only where that argument is no view: `impl<T: Eq> Eq for
        // List<T>` makes `List<i32>` comparable and not `List<&str>` (T-0313).
        if let Ty::Named { sym, args } = &self_ty {
            let view_struct = self.table.is_view_struct(*sym);
            let wanted: Vec<bool> =
                self.table.type_params(*sym).iter().map(|p| p.param.view && view_struct).collect();
            for (arg, view) in args.iter().zip(wanted) {
                let Ty::Param(p) = arg else { continue };
                let Some(def) = defs.iter().find(|d| d.param.id == p.id) else { continue };
                if view && !p.view {
                    let name = self.res.symbol(*sym).name.clone();
                    let pn = def.name().to_owned();
                    self.error_help(
                        codes::REF_IN_FIELD,
                        def.span,
                        format!("`{pn}` reaches `{name}`'s `view` parameter, so it may be a view"),
                        "not declared `view`",
                        format!(
                            "write `impl<view {pn}: …>`, so the implementation treats a value of \
                             `{pn}` as the view it may be (spec §6.7)"
                        ),
                    );
                }
            }
        }
        for (def, p) in defs.iter_mut().zip(&i.generics.params) {
            let on = Ty::Param(def.param.clone());
            def.bounds = self.param_bounds(p, &on);
            self.table.param_bounds.insert(def.param.id, def.bounds.clone());
        }
        let trait_ref = i.trait_path.as_ref().and_then(|p| self.trait_bound(p, &self_ty));
        let mut assoc_types = self.collect_assoc_types(&i.items);
        self.pop_params();
        // `type Output = Self` means the type implemented for.
        let empty = HashMap::new();
        for a in &mut assoc_types {
            a.ty = a.ty.as_ref().map(|t| ty::substitute_with(t, &empty, Some(&self_ty)));
        }
        // An unresolved trait or type has been reported; there is nothing to register.
        let Some(trait_ref) = trait_ref else { return };
        if self_ty.is_error() {
            return;
        }
        let span = i.trait_path.as_ref().map_or(item.span, |p| p.span);
        let imp = ImplSig {
            trait_ref,
            self_ty,
            generics: defs,
            methods: HashMap::new(),
            method_order: Vec::new(),
            assoc_types,
            module: self.module,
            file: self.file,
            span,
            block_span: item.span,
            foreign: None,
        };
        // An implementation written where it may not be is reported and never registered:
        // one for every type would otherwise make every type satisfy the trait, and every
        // later question about the trait would be answered wrongly.
        if !self.impl_placement_ok(&imp) {
            return;
        }
        let idx = self.table.impls.len();
        self.impl_at.insert(key, idx);
        self.table.impls_by_head.entry(impl_head(&imp.self_ty)).or_default().push(idx);
        self.table.impls.push(imp);
    }

    /// Where an implementation may be written (spec §6.1, §7.6). Reports, and returns
    /// `false`, when it may not.
    fn impl_placement_ok(&mut self, imp: &ImplSig) -> bool {
        let trait_sym = imp.trait_ref.trait_sym;
        let trait_name = self.res.symbol(trait_sym).name.clone();
        let me = self.name_of(&imp.self_ty);
        let is_drop = Some(trait_sym) == self.prelude_trait("Drop");
        let special = is_drop || Some(trait_sym) == self.prelude_trait("Clone");
        // An event has one handler, seen to where it is written (`dz_macro::write_events`), and one a
        // library handles is handled for whatever state its program has.
        let event = trait_name.starts_with(dz_ast::EVENT);
        if let (Ty::Param(_), false) = (&imp.self_ty, event) {
            self.error_help(
                codes::ORPHAN_IMPL,
                imp.span,
                format!("`{trait_name}` cannot be implemented for every type at once"),
                "this is any type at all",
                format!(
                    "implement `{trait_name}` for each type that needs it, or for a generic \
                     type such as `List<T>` — an implementation for every type would overlap \
                     all the others (spec §7.6)"
                ),
            );
            return false;
        }
        // A method call reaches through a pointer or reference to what it points at (§5.2),
        // so an implementation on the pointer type itself could only be reached through a
        // bound, and the call there is emitted on the pointee too (T-0080). A `&T` or a
        // `&mut T` may implement a trait whose functions take no `self` (spec §7.6), which
        // is never called through a value; `check::reference_impl` holds it to that.
        if let Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } = &imp.self_ty {
            let inner = self.name_of(inner);
            self.error_help(
                codes::ORPHAN_IMPL,
                imp.span,
                format!("`{trait_name}` cannot be implemented for a pointer type"),
                format!("`{me}` is a pointer"),
                format!(
                    "a method call on `{me}` reaches through to `{inner}`, so this could never \
                     be called; implement `{trait_name}` for `{inner}`, or wrap the pointer in a \
                     struct of your own and implement it for that (spec §7.6)"
                ),
            );
            return false;
        }
        if special {
            if self.special_owner(imp).is_none() {
                let done = if is_drop { "dropped" } else { "cloned" };
                let kind = imp.self_ty.named().map(|s| self.res.symbol(s).kind);
                let help = if kind == Some(dz_resolve::SymbolKind::Union) {
                    format!(
                        "a union is {done} as the variant it holds is, each of its fields in turn: \
                         implement `{trait_name}` for a struct, and hold that in the variant \
                         (spec §7.5)"
                    )
                } else {
                    format!(
                        "how a value is {done} is part of its struct's definition, and covers \
                         every instance — `impl<T> {trait_name} for List<T>`, not one instance \
                         (spec §6.1)"
                    )
                };
                self.error_help(
                    codes::ORPHAN_IMPL,
                    imp.span,
                    format!(
                        "`{trait_name}` can only be implemented for a struct, in its own module"
                    ),
                    format!("not allowed for `{me}` here"),
                    help,
                );
                return false;
            }
            if is_drop && imp.generics.iter().any(|g| !g.bounds.is_empty()) {
                self.error_help(
                    codes::ORPHAN_IMPL,
                    imp.span,
                    "`impl Drop` applies to every instance, so its parameters take no bounds",
                    "bounded here",
                    "a destructor cannot exist for some instances and not others (spec §6.1)",
                );
                return false;
            }
            return true;
        }
        if !event && !self.impl_is_local(imp) {
            let (label, help) = if imp.trait_ref.args.is_empty() {
                (
                    "neither is declared in this module",
                    "otherwise two libraries could both implement it, and a program using \
                     both could not choose between them; to implement someone else's trait \
                     for someone else's type, wrap the type in a struct of your own \
                     (spec §7.6)",
                )
            } else {
                (
                    "neither it, the type, nor a type it is given is declared in this module",
                    "a trait taking type arguments may also be implemented where one of them \
                     is declared, as `impl ImplicitAs<Vec2> for rl::Vector2` is with `Vec2`; \
                     otherwise wrap the type in a struct of your own (spec §7.6)",
                )
            };
            self.error_help(
                codes::ORPHAN_IMPL,
                imp.span,
                format!("`impl {trait_name} for {me}` belongs with `{trait_name}` or with `{me}`"),
                label,
                help,
            );
            return false;
        }
        true
    }

    /// The orphan rule (spec §7.6): an implementation is written with its trait, or where
    /// one of the types it joins is declared — `Self`, then each of the trait's arguments,
    /// in order. So the module that declares `Vec2` may write `impl ImplicitAs<Vec2> for
    /// rl::Vector2`. Two modules could only both write one implementation if each named
    /// the other's type, which would make their dependencies a cycle (§3.2).
    ///
    /// A bare type parameter before the local type ends the search, as in Rust: `impl<T>
    /// Pair<T, Mine> for Theirs` would cover `Pair<Yours, Mine>`, which the module declaring
    /// `Yours` may also write without a cycle.
    fn impl_is_local(&self, imp: &ImplSig) -> bool {
        if self.res.symbol(imp.trait_ref.trait_sym).module == self.module {
            return true;
        }
        for t in std::iter::once(&imp.self_ty).chain(&imp.trait_ref.args) {
            if self.declared_here(t) {
                return true;
            }
            let uncovered = match t {
                Ty::Param(_) => true,
                Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } | Ty::Ref { inner, .. } => {
                    matches!(**inner, Ty::Param(_))
                }
                _ => false,
            };
            if uncovered {
                return false;
            }
        }
        false
    }

    /// Whether `t` is a type this module declares. An imported header's types count as
    /// declared by the module whose manifest carries its recipe, which is one module in any
    /// build, since two recipes for one library are an error (spec §15.1).
    fn declared_here(&self, t: &Ty) -> bool {
        let Ty::Named { sym, .. } = t else { return false };
        let home = self.res.symbol(*sym).module;
        home == self.module || self.ws.recipe_owner(home) == Some(self.module)
    }

    /// Pass 2: the implementation's method signatures, with `Self` replaced by the type.
    pub(crate) fn impl_methods(&mut self, item: &Item, i: &ImplDecl) {
        let Some(&idx) = self.impl_at.get(&impl_key(self.file, item, i)) else { return };
        let self_ty = self.table.impls[idx].self_ty.clone();
        self.push_impl_scope(idx);
        let empty = HashMap::new();
        for m in &i.items {
            self.refuse_in_trait(m, "an implementation");
            // An associated type was collected with the header; the rest are refused above.
            let MemberKind::Fn(f) = &m.kind else { continue };
            // A method of an implementation is as visible as the trait it belongs to.
            let mut s = self.fn_sig(f, &m.attrs, Vis::Public, None);
            for p in &mut s.params {
                p.ty = ty::substitute_with(&p.ty, &empty, Some(&self_ty));
            }
            s.ret = ty::substitute_with(&s.ret, &empty, Some(&self_ty));
            let name = f.name.name.clone();
            // What new code runs may change all of its value, between two ticks of the main thread,
            // and nobody writes either (spec §17.6).
            if self.prelude_trait("Reload") == Some(self.table.impls[idx].trait_ref.trait_sym) {
                s.main_thread = true;
                if !s.kills.iter().any(|k| k.steps.is_empty() && k.root.name == "self") {
                    let (span, root) = (f.name.span, dz_ast::Ident::new(f.name.span, "self"));
                    s.kills.push(dz_ast::TiePath {
                        span,
                        module: Vec::new(),
                        root,
                        steps: Vec::new(),
                    });
                }
            }
            if self.table.impls[idx].methods.contains_key(&name) {
                self.error_help(
                    codes::DUPLICATE_METHOD,
                    f.name.span,
                    format!("`{name}` is implemented twice"),
                    "declared again here",
                    "an implementation has one method per trait method (spec §7.6)",
                );
                continue;
            }
            let imp = &mut self.table.impls[idx];
            imp.method_order.push(name.clone());
            imp.methods.insert(name, s);
        }
        self.pop_params();
    }

    /// Refuse what neither a trait nor an implementation of one may declare, and say whether `m`
    /// is that. Both hold methods, functions and associated types and nothing else (spec §7.6):
    /// a constant or a field written there was taken in silence, and nothing could name it
    /// (T-1206).
    pub(crate) fn refuse_in_trait(&mut self, m: &Member, place: &str) -> bool {
        let (span, what, help) = match &m.kind {
            MemberKind::Const(c) => (
                c.name.span,
                format!("`{}` is a constant", c.name.name),
                format!(
                    "a type declares its constants in its body (spec §7.3); what each type that \
                     has the trait answers for itself is a function, `fn {}() -> …`, called on the \
                     type (spec §7.6)",
                    c.name.name.to_lowercase()
                ),
            ),
            MemberKind::Field(f) => (
                f.name.span,
                format!("`{}` is a field", f.name.name),
                "fields belong to the struct; a trait asks for a method that gives the value \
                 (spec §7.6)"
                    .to_owned(),
            ),
            // One in an `impl` was reported by the parser.
            MemberKind::Ctor(f) if place == "a trait" => (
                f.name.span,
                format!("`{}` is a constructor", f.name.name),
                "constructors belong to the struct; a trait asks for a function that makes one, \
                 `fn make() -> Self` (spec §7.6)"
                    .to_owned(),
            ),
            MemberKind::Tie(t) => (
                t.span,
                "a tie is declared by the struct whose memory it names".to_owned(),
                "write `tie` among the struct's members, beside the fields it names (spec §6.7)"
                    .to_owned(),
            ),
            MemberKind::Fn(f) if f.dispatch != Dispatch::Static => (
                f.name.span,
                format!("`{}` is `virtual` or an `override`", f.name.name),
                "those are a struct's, for the structs that inherit from it (spec §7.3): a \
                 trait's methods are already each type's own, so leave the word out"
                    .to_owned(),
            ),
            _ => return false,
        };
        let message = format!("{what}, which {place} does not hold");
        let label =
            format!("not allowed in {}", if place == "a trait" { place } else { "an `impl`" });
        self.error_help(codes::TRAIT_MEMBER_MISMATCH, span, message, label, help);
        true
    }

    /// The implementation's parameters and its associated-type choices, in scope for its
    /// members, so `fn get(&self) -> Item` resolves to whatever it chose (spec §8.5).
    pub(crate) fn push_impl_scope(&mut self, idx: usize) {
        let imp = &self.table.impls[idx];
        let mut scope: HashMap<String, Ty> = imp
            .generics
            .iter()
            .map(|d| (d.name().to_owned(), Ty::Param(d.param.clone())))
            .collect();
        for a in &imp.assoc_types {
            if let Some(t) = &a.ty {
                scope.insert(a.name.clone(), t.clone());
            }
        }
        self.self_tys.push(Some(imp.self_ty.clone()));
        self.param_scopes.push(scope);
    }

    /// `impl Drop` and `impl Copy` become their struct's destructor and copy constructor
    /// (spec §6.1). Recorded against the struct here, after every signature exists and
    /// before any body is checked, because everything about ownership reads them.
    ///
    /// Only an implementation that may be special is attached: the struct's own module, and
    /// the struct itself rather than one instance of it. One that breaks those rules is
    /// reported with the rest of the implementation's checks, in pass 3.
    ///
    /// Only the implementations from `from` on: the ones before are an earlier layer's,
    /// attached already.
    /// `impl Allocator` only for a plain struct of the implementation's own module (D-0103):
    /// a `^mut Allocator` is one word, and the table of the allocator's functions is the
    /// struct's hidden first field. A generic struct would need a table per instance, a base
    /// or a `virtual` method would take the first word, and nothing else has fields at all.
    /// After the bases are flattened, which is when a struct's base and `virtual` are known.
    ///
    /// Only the implementations from `from` on, as for [`Ctx::attach_special_impls`].
    pub(crate) fn check_allocator_impls(&mut self, from: usize) {
        let Some(allocator) = self.prelude_trait("Allocator") else { return };
        let saved = (self.file, self.module);
        for idx in from..self.table.impls.len() {
            let imp = &self.table.impls[idx];
            if imp.trait_ref.trait_sym != allocator {
                continue;
            }
            let (span, file, module) = (imp.span, imp.file, imp.module);
            let me = self.name_of(&imp.self_ty);
            let why = match &imp.self_ty {
                Ty::Named { sym, args } => {
                    let symbol = self.res.symbol(*sym);
                    if symbol.kind != dz_resolve::SymbolKind::Struct {
                        Some(format!("`{me}` is not a struct"))
                    } else if symbol.module != module {
                        // An imported header's struct, which the orphan rule lets the
                        // module carrying its recipe implement traits for.
                        Some(format!("`{me}` is declared in another module"))
                    } else if !args.is_empty() || !imp.generics.is_empty() {
                        Some(format!("`{me}` is generic"))
                    } else {
                        match self.table.struct_sig(*sym) {
                            Some(s) if s.base.is_some() => Some(format!("`{me}` has a base")),
                            Some(s) if s.polymorphic => {
                                Some(format!("`{me}` has a `virtual` method"))
                            }
                            _ => None,
                        }
                    }
                }
                _ => Some(format!("`{me}` is not a struct")),
            };
            let Some(why) = why else { continue };
            (self.file, self.module) = (file, module);
            self.error_help(
                codes::ALLOCATOR_NOT_STRUCT,
                span,
                format!("`Allocator` can only be implemented for a plain struct, and {why}"),
                "implemented here",
                "a `^mut Allocator` is one word, the allocator's address, and the table of its \
                 functions is the struct's hidden first field: implement it for a struct of \
                 this module with no type parameters, no base and no `virtual` method, and \
                 keep anything else in a field of it (spec §14, D-0103)",
            );
        }
        (self.file, self.module) = saved;
    }

    pub(crate) fn attach_special_impls(&mut self, from: usize) {
        let (Some(drop), Some(copy)) = (self.prelude_trait("Drop"), self.prelude_trait("Clone"))
        else {
            return;
        };
        let saved = (self.file, self.module);
        for idx in from..self.table.impls.len() {
            let imp = self.table.impls[idx].clone();
            let is_drop = imp.trait_ref.trait_sym == drop;
            if !is_drop && imp.trait_ref.trait_sym != copy {
                continue;
            }
            let Some(sym) = self.special_owner(&imp) else { continue };
            let method = if is_drop { "drop" } else { "clone" };
            let Some(sig) = imp.methods.get(method).cloned() else { continue };
            (self.file, self.module) = (imp.file, imp.module);
            let taken = match self.table.sigs.get(&sym) {
                Some(ItemSig::Struct(s)) => {
                    if is_drop {
                        s.drop.is_some()
                    } else {
                        s.copy.is_some()
                    }
                }
                _ => continue,
            };
            if taken {
                self.duplicate_special(imp.span, method);
                continue;
            }
            if let Some(ItemSig::Struct(s)) = self.table.sigs.get_mut(&sym) {
                if is_drop {
                    s.drop = Some(sig);
                } else {
                    s.copy = Some(sig);
                }
            }
            if is_drop {
                self.table.drop_impls.insert(sym, idx);
            } else {
                self.table.copy_impls.insert(sym, idx);
            }
        }
        (self.file, self.module) = saved;
    }

    /// The struct an `impl Drop`/`impl Copy` may attach to: a struct, in the struct's own
    /// module, applied to distinct parameters of the implementation — so it covers every
    /// instance rather than one (spec §6.1).
    pub(crate) fn special_owner(&self, imp: &ImplSig) -> Option<SymbolId> {
        let Ty::Named { sym, args } = &imp.self_ty else { return None };
        // Asked before struct signatures exist, so by the declaration's kind.
        if self.res.symbol(*sym).kind != dz_resolve::SymbolKind::Struct {
            return None;
        }
        if self.res.symbol(*sym).module != imp.module {
            return None;
        }
        let mut seen: Vec<u32> = Vec::new();
        for a in args {
            // An argument that did not resolve was reported where it is written; read it
            // as the parameter it was meant to be, or the struct would lose its `drop` and
            // be told it owns a resource it never releases (DZ0412) besides.
            if a.is_error() {
                continue;
            }
            let Ty::Param(p) = a else { return None };
            if seen.contains(&p.id) || !imp.generics.iter().any(|g| g.param.id == p.id) {
                return None;
            }
            seen.push(p.id);
        }
        Some(*sym)
    }
}

// ---------------------------------------------------------------------------
// queries
// ---------------------------------------------------------------------------

impl TypeTable {
    /// Every implementation, addressed by position (spec §7.6).
    pub fn impls(&self) -> &[ImplSig] {
        &self.impls
    }

    /// One of the prelude's traits, by name (spec §3.2).
    pub fn prelude_trait_named(&self, name: &str) -> Option<SymbolId> {
        self.prelude_names.iter().find(|(_, n)| n.as_str() == name).map(|(s, _)| *s)
    }

    /// The name of `sym`, if it is one of the prelude's traits.
    pub fn prelude_names_of(&self, sym: SymbolId) -> Option<&str> {
        self.prelude_names.get(&sym).map(String::as_str)
    }

    /// Whether `name`, which the generic implementation `idx` inherits from its trait, is made for
    /// the calls of it alone and not with every instance (T-1385).
    ///
    /// So is one whose result is a type around `Self` or what the implementation chose for the
    /// trait: `Iterable::filter` gives a `Filter<Iter>`, which is `Iterable` too, so made with each
    /// instance it would ask for a `Filter<Filter<Iter>>`, and that for a deeper one, without end.
    pub fn inherited_per_call(&self, idx: usize, name: &str) -> bool {
        let imp = &self.impls[idx];
        let of = imp.trait_ref.trait_sym;
        if imp.generics.is_empty() || imp.methods.contains_key(name) {
            return false;
        }
        let Some(sig) = self.struct_sig(of).and_then(|s| s.methods.get(name)) else {
            return false;
        };
        let chosen = |t: &Ty| {
            t.mentions_self() || self.assoc_params(of).iter().any(|(_, p)| t.mentions_param(p.id))
        };
        sig.has_body
            && !sig.is_generic()
            && matches!(&sig.ret, Ty::Named { args, .. } if args.iter().any(chosen))
    }

    /// The struct's `impl Drop`, if it has one (spec §6.1).
    pub fn drop_impl(&self, sym: SymbolId) -> Option<usize> {
        self.drop_impls.get(&sym).copied()
    }

    /// The struct's `impl Copy`, if it has one (spec §6.1).
    pub fn copy_impl(&self, sym: SymbolId) -> Option<usize> {
        self.copy_impls.get(&sym).copied()
    }

    /// An implementation that would give `ty` a method `method` but for a bound its
    /// arguments do not meet — `impl<T: Ord> Sort for List<T>` asked about `List<Plain>` —
    /// as the trait, the argument, and the bound it lacks. So "no method `sort`" can say why.
    pub fn unmet_bound_for(&self, ty: &Ty, method: &str) -> Option<(SymbolId, Ty, TraitRef)> {
        for imp in self.impls() {
            let provides = imp.methods.contains_key(method)
                || self
                    .struct_sig(imp.trait_ref.trait_sym)
                    .and_then(|s| s.methods.get(method))
                    .is_some_and(|m| m.has_body);
            if !provides {
                continue;
            }
            let params: Vec<u32> = imp.generics.iter().map(|g| g.param.id).collect();
            let mut map = HashMap::new();
            if !match_ty(&imp.self_ty, ty, &params, &mut map) {
                continue;
            }
            for g in &imp.generics {
                let Some(arg) = map.get(&g.param.id).cloned() else { continue };
                for one in bounded(g, &arg) {
                    for b in &g.bounds {
                        let wanted = subst_ref(b, &map, ty);
                        if !self.implements(&one, &wanted) {
                            return Some((imp.trait_ref.trait_sym, one, wanted));
                        }
                    }
                }
            }
        }
        None
    }

    /// An implementation giving another instance of `ty`'s generic type a method `method`
    /// — `impl<V> StrKeys<V> for HashMap<String, V>` asked about `HashMap<i32, i32>` — as
    /// the trait and the type it is implemented for. So "no method `get_str`" can say which
    /// instances have one.
    pub fn impl_for_other_instance(&self, ty: &Ty, method: &str) -> Option<(SymbolId, Ty)> {
        let Ty::Named { sym, .. } = ty else { return None };
        self.impls().iter().find_map(|imp| {
            let same_type = matches!(&imp.self_ty, Ty::Named { sym: s, .. } if s == sym);
            let provides = imp.methods.contains_key(method)
                || self
                    .struct_sig(imp.trait_ref.trait_sym)
                    .and_then(|s| s.methods.get(method))
                    .is_some_and(|m| m.has_body);
            (same_type && provides).then(|| (imp.trait_ref.trait_sym, imp.self_ty.clone()))
        })
    }

    /// Does `imp` apply to `ty`, and with what for its parameters? `impl<T: Copy> Copy for
    /// Buffer<T>` applies to `Buffer<f32>` with `T = f32`, and not to `Buffer<File>`,
    /// whose argument fails the bound.
    pub fn impl_applies(&self, imp: &ImplSig, ty: &Ty) -> Option<HashMap<u32, Ty>> {
        // Static text is text: every implementation for `str` is one for `const &str` (§5.3).
        let ty = if *ty == Ty::ConstStr { &Ty::Str } else { ty };
        let params: Vec<u32> = imp.generics.iter().map(|g| g.param.id).collect();
        let mut map = HashMap::new();
        if !match_ty(&imp.self_ty, ty, &params, &mut map) {
            return None;
        }
        for g in &imp.generics {
            let Some(arg) = map.get(&g.param.id).cloned() else { continue };
            // A plain parameter is never a view, so an implementation for one does not
            // apply where its argument is (T-0313).
            if !g.param.view && self.stored_as_view(&arg) {
                return None;
            }
            for one in bounded(g, &arg) {
                for b in &g.bounds {
                    if !self.implements(&one, &subst_ref(b, &map, ty)) {
                        return None;
                    }
                }
            }
        }
        Some(map)
    }

    /// Why no implementation of `r` applies to `t` where one is written for types of its shape: what in `t` lacks
    /// what, however deep. `List<List<Plain>>` is no `Format` for `Plain` is none.
    pub fn bound_unmet(&self, t: &Ty, r: &TraitRef) -> Option<(Ty, TraitRef)> {
        let of_trait = |i: &usize| self.impls[*i].trait_ref.trait_sym == r.trait_sym;
        let (part, wanted) =
            self.impls_that_might_apply(t).into_iter().filter(of_trait).find_map(|i| {
                let imp = &self.impls[i];
                let params: Vec<u32> = imp.generics.iter().map(|g| g.param.id).collect();
                let mut map = HashMap::new();
                if !match_ty(&imp.self_ty, t, &params, &mut map) {
                    return None;
                }
                imp.generics.iter().find_map(|g| {
                    bounded(g, map.get(&g.param.id)?).into_iter().find_map(|one| {
                        let mut asked = g.bounds.iter().map(|b| subst_ref(b, &map, t));
                        asked.find(|b| !self.implements(&one, b)).map(|b| (one, b))
                    })
                })
            })?;
        self.bound_unmet(&part, &wanted).or(Some((part, wanted)))
    }

    /// Every implementation that applies to `ty`, with the trait as seen from `ty`.
    ///
    /// A base's implementations are the derived type's too — a `Button` is `Inspect` if
    /// `UiElement` is — and a more specific `impl Inspect for Button` replaces the
    /// inherited one, which is why the chain is walked nearest-first and a trait already
    /// answered for is not answered again (spec §7.6, §7.3, 18.32).
    ///
    /// `Drop` and `Copy` are deliberately **not** inherited here. They are special
    /// members rather than ordinary traits (spec §6.1): C++ already runs a base's
    /// destructor as part of the derived one, and reporting the base's `impl Drop` as the
    /// derived type's would emit a second destructor that ran the same body twice.
    pub fn impls_for(&self, ty: &Ty) -> Vec<(usize, TraitRef, HashMap<u32, Ty>)> {
        self.impls_of(ty, |_| true)
    }

    /// [`impls_for`](Self::impls_for), of the traits `wanted` says yes to. Each
    /// implementation of another trait is passed over before asking whether it applies,
    /// which is most of the asking: instantiation resolves every operator and call this way,
    /// and was half of an editor's keystroke on the roguelike (T-0023).
    fn impls_of(
        &self,
        ty: &Ty,
        wanted: impl Fn(SymbolId) -> bool,
    ) -> Vec<(usize, TraitRef, HashMap<u32, Ty>)> {
        let wanted = |i: &usize| wanted(self.impls[*i].trait_ref.trait_sym);
        let direct: Vec<(usize, TraitRef, HashMap<u32, Ty>)> = self
            .impls_that_might_apply(ty)
            .into_iter()
            .filter(&wanted)
            .filter_map(|i| {
                let imp = &self.impls[i];
                let map = self.impl_applies(imp, ty)?;
                Some((i, subst_ref(&imp.trait_ref, &map, ty), map))
            })
            .collect();

        let Some(sym) = ty.named() else { return direct };
        let chain = self.with_bases(sym);
        if chain.len() < 2 {
            return direct;
        }

        let args = match ty {
            Ty::Named { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let mut out = direct;
        let own_fields = self.struct_sig(sym).map_or(0, |s| s.fields.len());
        for base in chain.into_iter().skip(1) {
            // A generic base is the instance this type inherits (T-0035).
            let base_ty = Ty::Named { sym: base, args: self.args_as(sym, &args, base) };
            // A trait that describes the whole value, `#[not_inherited]`, is not taken from a
            // base the type adds fields to: `Eq` on `Vec2` would call two `Vec3`s equal
            // whatever their `z` (spec §7.3, T-0619). Fields are flat, the base's first.
            let adds_fields = self.struct_sig(base).map_or(0, |s| s.fields.len()) < own_fields;
            for i in self.impls_that_might_apply(&base_ty).into_iter().filter(&wanted) {
                let imp = &self.impls[i];
                if Some(imp.trait_ref.trait_sym) == self.drop_trait
                    || Some(imp.trait_ref.trait_sym) == self.copy_trait
                    || (adds_fields && self.not_inherited.contains(&imp.trait_ref.trait_sym))
                {
                    continue;
                }
                let Some(map) = self.impl_applies(imp, &base_ty) else { continue };
                let r = subst_ref(&imp.trait_ref, &map, &base_ty);
                // A nearer implementation of the same trait at the same arguments has
                // already been found, and it is the one that applies.
                if out.iter().any(|(_, x, _)| x.trait_sym == r.trait_sym && x.args == r.args) {
                    continue;
                }
                out.push((i, r, map));
            }
        }
        out
    }

    /// The nearest base of `ty` that implements `trait_sym`, where `ty` does not inherit it
    /// because the trait is `#[not_inherited]` and `ty` adds fields to that base (spec §7.3,
    /// T-0619): what an error asking for the trait says the program writes instead.
    pub fn not_inherited_from(&self, ty: &Ty, trait_sym: SymbolId) -> Option<SymbolId> {
        if !self.not_inherited.contains(&trait_sym) {
            return None;
        }
        let sym = ty.named()?;
        let args = match ty {
            Ty::Named { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        self.with_bases(sym).into_iter().skip(1).find(|&base| {
            let base_ty = Ty::Named { sym: base, args: self.args_as(sym, &args, base) };
            !self.impls_of(&base_ty, |t| t == trait_sym).is_empty()
        })
    }

    /// The implementations whose type has `ty`'s head, and the ones for a bare parameter, in
    /// declaration order: every one [`impl_applies`](Self::impl_applies) could accept, since
    /// a type matches only a pattern with its own head or a hole (T-0187).
    fn impls_that_might_apply(&self, ty: &Ty) -> Vec<usize> {
        // `impl_applies` reads static text as text (§5.3), so its implementations are the ones.
        let ty = if *ty == Ty::ConstStr { &Ty::Str } else { ty };
        let any = self.impls_by_head.get(&None).map_or(&[][..], Vec::as_slice);
        let Some(head) = impl_head(ty) else { return any.to_vec() };
        let own = self.impls_by_head.get(&Some(head)).map_or(&[][..], Vec::as_slice);
        let mut out = own.to_vec();
        if !any.is_empty() {
            out.extend_from_slice(any);
            out.sort_unstable();
        }
        out
    }

    /// The traits `ty` implements through an `impl`.
    pub fn traits_of(&self, ty: &Ty) -> Vec<TraitRef> {
        self.impls_for(ty).into_iter().map(|(_, r, _)| r).collect()
    }

    /// The implementation of exactly `r` for `ty`.
    pub fn impl_of(&self, r: &TraitRef, ty: &Ty) -> Option<(usize, HashMap<u32, Ty>)> {
        self.impls_of(ty, |t| t == r.trait_sym)
            .into_iter()
            .find(|(_, x, _)| x.trait_sym == r.trait_sym && x.args == r.args)
            .map(|(i, _, m)| (i, m))
    }

    /// A prelude trait `t` has without an `impl`: the machine's own types' operator traits
    /// (spec §11.2), and `Eq`, `Hash` and `Ord` for an enum, which is a named integer
    /// (spec §7.4, 18.54), and `Enum`, its variants and their names (D-0130).
    pub fn builtin_implements(&self, t: &Ty, trait_name: &str, args: &[Ty]) -> bool {
        primitive_implements(t, trait_name, args)
            || (matches!(trait_name, "Eq" | "Hash" | "Ord") && self.is_enum(t))
            || (trait_name == "Enum" && self.is_dazzle_enum(t) && !self.is_flags_enum(t))
            || (trait_name == "Flags" && self.is_flags_enum(t))
    }

    /// Whether `t` is a `#[flags]` enum, whose value is any combination of its variants
    /// (spec §7.4, D-0175).
    pub fn is_flags_enum(&self, t: &Ty) -> bool {
        matches!(t, Ty::Named { sym, .. }
            if matches!(self.get(*sym), Some(ItemSig::Enum { flags: true, .. })))
    }

    /// Whether `t` is an enum declared in Dazzle, not by a C or C++ header.
    pub fn is_dazzle_enum(&self, t: &Ty) -> bool {
        matches!(t, Ty::Named { sym, .. }
            if matches!(self.get(*sym), Some(ItemSig::Enum { foreign: false, .. })))
    }

    /// Whether `t` is an enum (not a union: a union's payload is not an integer).
    pub fn is_enum(&self, t: &Ty) -> bool {
        matches!(t, Ty::Named { sym, .. } if matches!(self.get(*sym), Some(ItemSig::Enum { .. })))
    }

    /// Does `t` satisfy `r` — the question every bound asks (spec §8.1)?
    pub fn implements(&self, t: &Ty, r: &TraitRef) -> bool {
        // `Copy` is structural: every copyable type has it, declared or not (spec §8.2).
        if Some(r.trait_sym) == self.copy_trait {
            return self.copyable(t);
        }
        // So is `Reference`: every `&T` and `&mut T`, and nothing else (spec §22.8).
        if Some(r.trait_sym) == self.reference_trait {
            return matches!(t, Ty::Ref { .. });
        }
        if Some(r.trait_sym) == self.unextended_trait {
            return self.unextended(t);
        }
        // So are `Send` and `Share`, with `std`'s own implementations as exceptions (§22.2).
        match self.crossing_of(r.trait_sym) {
            Some(crate::threads::Crossing::Send) => return self.sendable(t),
            Some(crate::threads::Crossing::Share) => return self.shareable(t),
            None => {}
        }
        // A trait satisfies itself, which is what `^Trait` will need.
        if t.named() == Some(r.trait_sym) {
            return true;
        }
        // `Self` in a trait's own default body is spelled as the trait, and stands for every
        // implementer, so it also implements what the trait requires (spec §7.6, T-0242).
        if let Some(own) = self.self_trait_bounds(t) {
            return self
                .trait_closure(&own, t)
                .iter()
                .any(|x| x.trait_sym == r.trait_sym && x.args == r.args);
        }
        // The machine's own types implement the prelude's operator traits (spec §11.2).
        if let Some(name) = self.prelude_names.get(&r.trait_sym) {
            if self.builtin_implements(t, name, &r.args) {
                return true;
            }
        }
        let leads = |x| self.requires(x, r.trait_sym);
        let direct: Vec<TraitRef> = if ty::is_abstract(t) {
            // And what is implemented for every type, which only an event a library handles is.
            let every = self.impls_of(t, leads).into_iter().map(|(_, r, _)| r);
            self.abstract_bounds(t).into_iter().chain(every).collect()
        } else {
            // Only what leads to `r`: `List<List<i32>>` asked about each trait a `List` has, each
            // of which asks the same of its elements, took four times as long a level (T-1457).
            self.impls_of(t, leads).into_iter().map(|(_, r, _)| r).collect()
        };
        self.trait_closure(&direct, t)
            .iter()
            .any(|x| x.trait_sym == r.trait_sym && x.args == r.args)
    }

    /// Whether `t` is `wanted`, or a trait that requires it, by name alone (spec §7.6).
    fn requires(&self, t: SymbolId, wanted: SymbolId) -> bool {
        let mut seen = vec![t];
        let mut next = 0;
        while let Some(&t) = seen.get(next) {
            if t == wanted {
                return true;
            }
            for s in self.supertraits(t) {
                if !seen.contains(&s.trait_sym) {
                    seen.push(s.trait_sym);
                }
            }
            next += 1;
        }
        false
    }

    /// Does `t` implement `r` itself, rather than by way of a trait that requires it? What
    /// `impl Ord for S` asks of `Eq`: that `S` has an `impl Eq` of its own (spec §7.6).
    pub fn implements_directly(&self, t: &Ty, r: &TraitRef) -> bool {
        if Some(r.trait_sym) == self.copy_trait {
            return self.copyable(t);
        }
        if self.crossing_of(r.trait_sym).is_some() {
            return self.implements(t, r);
        }
        if let Some(name) = self.prelude_names.get(&r.trait_sym) {
            if self.builtin_implements(t, name, &r.args) {
                return true;
            }
        }
        if ty::is_abstract(t) {
            self.implements(t, r)
        } else {
            self.impl_of(r, t).is_some()
        }
    }

    /// Which implementation a call of `method` on `recv` reaches (spec §7.6). A type that
    /// implements one trait at several arguments — `Mul<f32>` and `Mul<Vec2>` — has one
    /// implementation per argument type, and the call's first argument picks (§18.27).
    /// Where there is no argument to pick by, as for `ImplicitAs<cstr>` and
    /// `ImplicitAs<str>`, the call's result type `ret` does.
    pub fn resolve_impl(
        &self,
        trait_sym: SymbolId,
        recv: &Ty,
        method: &str,
        arg: Option<&Ty>,
        ret: Option<&Ty>,
    ) -> Option<(usize, HashMap<u32, Ty>)> {
        let found: Vec<(usize, TraitRef, HashMap<u32, Ty>)> =
            self.impls_of(recv, |t| t == trait_sym);
        if found.len() > 1 {
            let by = |pick: &dyn Fn(&crate::FnSig) -> bool| {
                found.iter().position(|(_, r, _)| {
                    self.trait_method(r, recv, method).is_some_and(|s| pick(&s))
                })
            };
            let by_arg = arg.and_then(|arg| {
                let arg = arg.peeled().clone();
                by(&|s| s.params.first().is_some_and(|p| *p.ty.peeled() == arg))
            });
            let hit = by_arg.or_else(|| ret.and_then(|ret| by(&|s| s.ret == *ret)));
            if let Some(i) = hit {
                let (idx, _, map) = found.into_iter().nth(i)?;
                return Some((idx, map));
            }
        }
        found.into_iter().next().map(|(i, _, m)| (i, m))
    }
}

/// The types `g`'s bounds are asked of, when it was solved to `arg`: a pack's bounds hold
/// of each of its types (spec §8.7), any other parameter's of what it is.
fn bounded(g: &ParamDef, arg: &Ty) -> Vec<Ty> {
    let Ty::Tuple(parts) = arg else { return vec![arg.clone()] };
    if !g.param.pack {
        return vec![arg.clone()];
    }
    parts
        .iter()
        .map(|p| match p {
            // A pack passed on, as `Query<..A>` names it in its own implementation.
            Ty::Param(p) if p.pack => Ty::Param(p.element()),
            Ty::Each(e) => e.ty.clone(),
            other => other.clone(),
        })
        .collect()
}

/// What an implementation's type is at its outermost: a declaration, or one of the built-in
/// shapes (a pointer, a slice, `i32`…) without what is inside it. [`match_ty`] only ever
/// matches a type against a pattern with the same head, unless the pattern is a hole.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum ImplHead {
    Named(SymbolId),
    Shape(std::mem::Discriminant<Ty>),
}

/// The head `ty` is indexed under, or `None` for a bare parameter, which as a pattern is a
/// hole that matches anything.
pub(crate) fn impl_head(ty: &Ty) -> Option<ImplHead> {
    match ty {
        Ty::Param(_) => None,
        Ty::Named { sym, .. } => Some(ImplHead::Named(*sym)),
        _ => Some(ImplHead::Shape(std::mem::discriminant(ty))),
    }
}

/// A trait reference seen through an implementation's parameters and its type.
pub(crate) fn subst_ref(r: &TraitRef, map: &HashMap<u32, Ty>, self_ty: &Ty) -> TraitRef {
    TraitRef {
        trait_sym: r.trait_sym,
        args: r.args.iter().map(|a| ty::substitute_with(a, map, Some(self_ty))).collect(),
        span: r.span,
    }
}

/// Match `pat`, in which the `params` are holes, against `ty`, filling `map`. A hole seen
/// twice must match the same type both times.
fn match_ty(pat: &Ty, ty: &Ty, params: &[u32], map: &mut HashMap<u32, Ty>) -> bool {
    match (pat, ty) {
        (Ty::Param(p), _) if params.contains(&p.id) => match map.get(&p.id) {
            Some(bound) => bound == ty && dz_hir::ty::same_clauses(bound, ty),
            None => {
                map.insert(p.id, ty.clone());
                true
            }
        },
        (Ty::Named { sym: a, args: aa }, Ty::Named { sym: b, args: ba }) => {
            a == b && match_list(aa, ba, params, map)
        }
        (Ty::Optional(a), Ty::Optional(b)) => match_ty(a, b, params, map),
        (Ty::Ptr { mutable: ma, inner: a }, Ty::Ptr { mutable: mb, inner: b })
        | (Ty::OwnPtr { mutable: ma, inner: a }, Ty::OwnPtr { mutable: mb, inner: b }) => {
            ma == mb && match_ty(a, b, params, map)
        }
        (Ty::Ref { mutable: ma, inner: a }, Ty::Ref { mutable: mb, inner: b }) => {
            ma == mb && match_ty(a, b, params, map)
        }
        (Ty::Array { len: la, elem: a }, Ty::Array { len: lb, elem: b }) => {
            la == lb && match_ty(a, b, params, map)
        }
        (Ty::Slice { mutable: ma, elem: a }, Ty::Slice { mutable: mb, elem: b }) => {
            ma == mb && match_ty(a, b, params, map)
        }
        (Ty::Tuple(a), Ty::Tuple(b)) => match_list(a, b, params, map),
        _ => pat == ty && dz_hir::ty::same_clauses(pat, ty),
    }
}

/// [`match_ty`] over two lists, where a pack hole, `..A`, takes whatever lies between the
/// elements before it and those after it, as the tuple of them (spec §8.7).
fn match_list(pat: &[Ty], ty: &[Ty], params: &[u32], map: &mut HashMap<u32, Ty>) -> bool {
    let Some((at, pack)) = dz_hir::ty::pack_in(pat).filter(|(_, p)| params.contains(&p.id)) else {
        return pat.len() == ty.len()
            && pat.iter().zip(ty).all(|(x, y)| match_ty(x, y, params, map));
    };
    let after = pat.len() - at - 1;
    if ty.len() < at + after {
        return false;
    }
    let tail = ty.len() - after;
    let middle = Ty::Tuple(ty[at..tail].to_vec());
    let fits = match map.get(&pack.id) {
        Some(bound) => *bound == middle && dz_hir::ty::same_clauses(bound, &middle),
        None => {
            map.insert(pack.id, middle);
            true
        }
    };
    fits && pat[..at].iter().zip(ty).all(|(x, y)| match_ty(x, y, params, map))
        && pat[at + 1..].iter().zip(&ty[tail..]).all(|(x, y)| match_ty(x, y, params, map))
}

/// Could one type match both patterns? Every parameter is a hole on either side, so this
/// is the conservative question overlap needs: two implementations of one trait that might
/// both apply to some type are ambiguous, whichever type it turns out to be (spec §7.6).
pub(crate) fn might_overlap(a: &Ty, b: &Ty) -> bool {
    let o = |x: &Ty, y: &Ty| might_overlap(x, y);
    match (a, b) {
        (Ty::Param(_), _) | (_, Ty::Param(_)) => true,
        (Ty::Named { sym: sa, args: aa }, Ty::Named { sym: sb, args: ab }) => {
            sa == sb && lists_might_overlap(aa, ab)
        }
        (Ty::Optional(x), Ty::Optional(y)) => o(x, y),
        (Ty::Ptr { mutable: ma, inner: x }, Ty::Ptr { mutable: mb, inner: y })
        | (Ty::OwnPtr { mutable: ma, inner: x }, Ty::OwnPtr { mutable: mb, inner: y }) => {
            ma == mb && o(x, y)
        }
        (Ty::Ref { mutable: ma, inner: x }, Ty::Ref { mutable: mb, inner: y }) => {
            ma == mb && o(x, y)
        }
        (Ty::Array { len: la, elem: x }, Ty::Array { len: lb, elem: y }) => la == lb && o(x, y),
        (Ty::Slice { mutable: ma, elem: x }, Ty::Slice { mutable: mb, elem: y }) => {
            ma == mb && o(x, y)
        }
        (Ty::Tuple(x), Ty::Tuple(y)) => lists_might_overlap(x, y),
        _ => a == b,
    }
}

/// [`might_overlap`] over two lists. A pack on either side may be any length, so only
/// the elements before it are compared (spec §8.7).
fn lists_might_overlap(x: &[Ty], y: &[Ty]) -> bool {
    let pack = |l: &[Ty]| dz_hir::ty::pack_in(l).map(|(at, _)| at);
    match (pack(x), pack(y)) {
        (None, None) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| might_overlap(p, q)),
        (a, b) => {
            let front = a.unwrap_or(x.len()).min(b.unwrap_or(y.len()));
            x[..front].iter().zip(&y[..front]).all(|(p, q)| might_overlap(p, q))
        }
    }
}

/// Which of the prelude's operator traits a primitive implements (spec §11.2).
///
/// The operators themselves are built in for these types — that never changed — so this
/// only says what a *bound* may be satisfied by. An arithmetic trait is implemented with
/// `Rhs = Self` only, since there are no implicit numeric conversions (§5.1).
pub(crate) fn primitive_implements(t: &Ty, trait_name: &str, args: &[Ty]) -> bool {
    let numeric = matches!(t, Ty::Int(_) | Ty::Float(_));
    let rhs_is_self = args.first().is_none_or(|a| a == t);
    match trait_name {
        "Eq" => numeric || matches!(t, Ty::Bool | Ty::Char | Ty::Str | Ty::ConstStr),
        // Not floats: `NaN != NaN` and `0.0 == -0.0` break the promise that equal keys hash
        // equally, and a float key is almost always a mistake anyway (spec §14.2).
        "Hash" => matches!(t, Ty::Int(_) | Ty::Bool | Ty::Char | Ty::Str | Ty::ConstStr),
        // `std::math`'s, looked up by symbol so a user trait named `Float` is not these.
        "Float" => matches!(t, Ty::Float(_)),
        "Integer" => matches!(t, Ty::Int(_)),
        "Number" => numeric,
        // Text by its bytes, as `String` is: UTF-8's byte order is its code points'.
        "Ord" => numeric || matches!(t, Ty::Char | Ty::Str | Ty::ConstStr),
        // A float's `%` is `fmod`'s remainder, as Rust's is (spec §5.1, T-0730).
        "Add" | "Sub" | "Mul" | "Div" | "Rem" => numeric && rhs_is_self,
        "Neg" => matches!(t, Ty::Float(_)) || matches!(t, Ty::Int(i) if i.is_signed()),
        _ => false,
    }
}
