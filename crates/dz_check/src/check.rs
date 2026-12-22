//! Checking function bodies: statements, expressions, and the rules of spec §9–§11.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dz_ast::*;
use dz_diag::{codes, Diagnostic};
use dz_hir::{self as hir, BlockId, BodyOwner, LocalId, LocalKind, StmtId};
use dz_resolve::{SymbolId, SymbolKind};
use dz_span::Span;

use crate::build::{BodyBuilder, Checked, CheckedBlock};
use crate::impls::might_overlap;
use crate::ty::{self, assignable, join, FnKills, IntTy, MainThread, Ty};
use crate::{
    const_int_literal, decode_raw_string_literal, decode_string_literal, parse_float_literal,
    parse_int_literal, type_name, Ctx, FnSig, ForeignUnsafe, ImplSig, ItemSig, ParamDef, TraitRef,
};

mod packs;
mod parallel;
mod parallel_for;

pub(crate) fn item(cx: &mut Ctx, it: &Item) {
    match &it.kind {
        // Removed by the driver before this phase (spec §12.10).
        ItemKind::CfgIf(_) => {}
        // A generic body is checked **once**, here, against its bounds and nothing else —
        // not once per instantiation (spec §8.1, §8.6). Its parameters go into scope first
        // so that `T` inside it is `Ty::Param` rather than a hole.
        ItemKind::Fn(f) => {
            let sig = cx.symbol_of(it).and_then(|s| match cx.table.get(s) {
                Some(ItemSig::Fn(sig)) => Some(sig.clone()),
                _ => None,
            });
            if let (Some(sig), Some(sym)) = (sig, cx.symbol_of(it)) {
                let native = f.is_extern;
                if f.body.is_none() && !native {
                    cx.error_help(
                        codes::MISSING_BODY,
                        f.name.span,
                        format!("`{}` has no body", f.name.name),
                        "a function needs a body",
                        "only a trait's method or a `virtual` one may leave its body out (spec §7.2)",
                    );
                } else if native && (f.body.is_some() || !sig.generics.is_empty() || sig.fallible) {
                    cx.error_help(
                        codes::MISSING_BODY,
                        f.name.span,
                        format!("`{}` cannot be `extern`", f.name.name),
                        "an `extern fn` is a plain declaration",
                        "an `extern fn` has no body, no type parameters and is not \
                         fallible; its body is the compiler's C++ (spec §7.2)",
                    );
                }
                cx.push_params(&sig.generics);
                function_body(cx, None, BodyOwner::Fn(sym), f, &sig, None);
                cx.pop_params();
            }
        }
        ItemKind::Struct(s) => {
            let Some(sym) = cx.symbol_of(it) else { return };
            cx.push_declared_params(sym);
            check_members(cx, sym, &s.members);
            report_duplicate_methods(cx, sym);
            check_overrides(cx, sym);
            cx.pop_params();
        }
        // `impl World { … }`: its methods were joined to the struct, and are checked as
        // its members, each in its own file (spec §7.3, D-0139).
        ItemKind::Impl(i) if i.inherent => {}
        ItemKind::Impl(i) => check_impl(cx, it, i),
        ItemKind::Enum(e) => check_enum(cx, it, e),
        ItemKind::Const(c) => {
            let Some(sym) = cx.symbol_of(it) else { return };
            let declared = match cx.table.get(sym) {
                Some(ItemSig::Const(t)) => t.clone(),
                _ => Ty::Error,
            };
            let mut body = Body::new(cx, None, Ty::Void, BodyOwner::Const(sym), c.value.span);
            let checked = body.expr(&c.value, Some(&declared));
            if !declared.is_error() {
                body.expect(&declared, &checked.ty, c.value.span);
                // The slice is made in the constant's own function, as a field's default's is.
                if crate::lift::makes_slice(&declared, &checked.ty) {
                    body.hir.set_ret(declared);
                }
            }
            body.finish_value(c.value.span, checked);
        }
        ItemKind::Static(s) => {
            let Some(sym) = cx.symbol_of(it) else { return };
            let declared = match cx.table.get(sym) {
                Some(ItemSig::Static(t)) => t.clone(),
                _ => Ty::Error,
            };
            let mut body = Body::new(cx, None, Ty::Void, BodyOwner::Static(sym), s.value.span);
            let checked = body.expr(&s.value, Some(&declared));
            if !declared.is_error() {
                body.expect(&declared, &checked.ty, s.value.span);
                // Built before `main`, in an order C++ does not promise across files, so
                // nothing in it may run code that could read another static (spec §7.7).
                if !body.is_static_initialiser(checked.id) {
                    body.cx.error_help(
                        codes::STATIC_INITIALISER,
                        s.value.span,
                        format!("`{}` must be built from constants", s.name.name),
                        "computed when the program starts",
                        "a `static` starts as a literal, a `const`, `null`, `none`, a struct, \
                         array or variant literal of those, or a constructor called with them, \
                         `List<T>()`; fill it in from `main` if it needs more (spec §7.7)",
                    );
                }
            }
            body.finish_value(s.value.span, checked);
        }
        // A trait's default methods are checked once, here, with `Self` standing for
        // whichever type inherits them (spec §7.6, §8.1). They used to be skipped outright,
        // so a mistake in one surfaced only when an implementer's copy reached C++.
        // Implementers get a concrete copy at monomorphization; the trait is never emitted.
        ItemKind::Trait(t) => {
            let Some(sym) = cx.symbol_of(it) else { return };
            cx.push_declared_params(sym);
            let keys = cx.table.struct_sig(sym).map(|s| s.method_keys.clone()).unwrap_or_default();
            let fns = t.items.iter().filter_map(|m| match &m.kind {
                MemberKind::Fn(f) => Some(f),
                _ => None,
            });
            for (f, key) in fns.zip(keys) {
                if f.body.is_none() {
                    // Required of every implementer. Its default arguments are still the
                    // trait's, and a trait object's handle declares them (spec §7.6).
                    let has_defaults = f.params.iter().any(|p| p.default.is_some());
                    // With no body, nothing below checks its signature's ties (spec §6.7).
                    if !has_defaults {
                        let sig =
                            cx.table.struct_sig(sym).and_then(|s| s.methods.get(&key)).cloned();
                        if let Some(sig) = sig {
                            let self_type = cx.self_type_of(sym);
                            cx.check_ties(f, &sig, Some(self_type), Some(sym));
                        }
                    }
                    if has_defaults {
                        let sig =
                            cx.table.struct_sig(sym).and_then(|s| s.methods.get(&key)).cloned();
                        if let Some(sig) = sig {
                            let owner = BodyOwner::TraitDefaults { owner: sym, name: key };
                            cx.push_params(&sig.generics);
                            function_body(cx, Some(sym), owner, f, &sig, None);
                            cx.pop_params();
                        }
                    }
                    continue;
                }
                let sig = cx.table.struct_sig(sym).and_then(|s| s.methods.get(&key)).cloned();
                if let Some(sig) = sig {
                    let owner = BodyOwner::Method { owner: sym, name: key };
                    cx.push_params(&sig.generics);
                    function_body(cx, Some(sym), owner, f, &sig, None);
                    cx.pop_params();
                }
            }
            report_duplicate_methods(cx, sym);
            cx.pop_params();
        }
        // Payload types are checked during signature collection; a union's methods are
        // checked here, as a struct's are (spec §7.5).
        ItemKind::Union(u) => {
            let Some(sym) = cx.symbol_of(it) else { return };
            cx.push_declared_params(sym);
            // A payload field's default is checked against the field's type, as a struct
            // field's is (spec §7.5, T-0237): it was accepted unchecked and never applied.
            for (vi, v) in u.variants.iter().enumerate() {
                for (fi, f) in v.fields.iter().enumerate() {
                    let Some(default) = &f.default else { continue };
                    let expected = match cx.table.get(sym) {
                        Some(ItemSig::Union { variants, .. }) => variants
                            .get(vi)
                            .and_then(|sig| sig.fields.get(fi))
                            .map(|field| field.ty.clone())
                            .unwrap_or(Ty::Error),
                        _ => Ty::Error,
                    };
                    let owner = BodyOwner::PayloadDefault { owner: sym, variant: vi, index: fi };
                    let mut body = Body::new(cx, Some(sym), Ty::Void, owner, default.span);
                    let checked = body.expr(default, Some(&expected));
                    body.expect(&expected, &checked.ty, default.span);
                    body.finish_value(default.span, checked);
                }
            }
            check_members(cx, sym, &u.methods);
            report_duplicate_methods(cx, sym);
            cx.pop_params();
        }
        // A macro is expanded before checking, and its declaration is checked where it is
        // collected (spec §12.11).
        ItemKind::Macro(_) | ItemKind::MacroInvocation(_) | ItemKind::Error => {}
    }
}

/// Check one function's body, or, for the editor, put back what checking the same text
/// under the same interface made before ([`crate::reuse`], T-0023). Every function body
/// goes through here, so nothing else needs to know the bodies can be kept.
fn function_body(
    cx: &mut Ctx,
    privileged: Option<SymbolId>,
    owner: BodyOwner,
    f: &FnDecl,
    sig: &FnSig,
    self_full: Option<Ty>,
) {
    let file = cx.file;
    let key = cx.reuse.as_ref().and_then(|_| crate::reuse::key(cx.map, file, &owner, f));
    if let Some((key, extent)) = &key {
        if let Some((body, diags, optionals)) =
            cx.reuse.as_mut().and_then(|r| r.reuse(key, file, *extent))
        {
            cx.hir.push(body);
            cx.diags.extend(diags);
            cx.written_optionals.extend(optionals);
            return;
        }
    }
    let (diags_from, optionals_from) = (cx.diags.len(), cx.written_optionals.len());
    // `let k = 7` then `take(k)` wanting a `u64`: `k` is a `u64`. A body is checked in one
    // pass, so one whose literal-typed bindings meet such a use is checked again, each
    // literal as the type its first use wants (spec §2.5, T-0475). A binding typed so can
    // type another, `let b = 0` compared with it, so a few passes at most.
    let mut types: HashMap<(u32, u32), (Ty, Span)> = HashMap::new();
    for pass in 0.. {
        let mut body = Body::new(cx, privileged, sig.ret.clone(), owner.clone(), f.name.span);
        body.self_full = self_full.clone();
        body.literal_types = types.clone();
        let root = body.function(f, sig);
        let found = body.finish(root);
        let fresh: Vec<_> = found.into_iter().filter(|(k, _)| !types.contains_key(k)).collect();
        if fresh.is_empty() || pass == 3 {
            break;
        }
        cx.diags.truncate(diags_from);
        cx.written_optionals.truncate(optionals_from);
        cx.hir.pop();
        types.extend(fresh);
    }
    if let (Some((key, extent)), Some(made)) = (key, cx.hir.last()) {
        let diags: Vec<Diagnostic> = cx.diags.iter().skip(diags_from).cloned().collect();
        let optionals = &cx.written_optionals[optionals_from..];
        if let Some(r) = cx.reuse.as_mut() {
            r.keep(key, file, extent, made, &diags, optionals);
        }
    }
}

/// A method with type parameters of its own where it cannot have them (DZ0557). Reported at
/// its first parameter, once; the method is otherwise checked as written.
fn refuse_generic_method(cx: &mut Ctx, f: &FnDecl, why: &str) {
    let Some(first) = f.generics.params.first() else { return };
    cx.error_help(
        codes::GENERIC_METHOD_NOT_ALLOWED,
        first.name.span,
        format!("`{}` cannot have type parameters of its own", f.name.name),
        "a type parameter of the method",
        why,
    );
}

/// An implementation, `impl Trait for Type` (spec §7.6): where it may be written, whether it
/// overlaps another, whether it implements what its trait asks, and its method bodies.
///
/// Checked where the implementation is written, so a missing method or a mismatched
/// signature is reported at the `impl`, never at some later use.
fn check_impl(cx: &mut Ctx, it: &Item, i: &ImplDecl) {
    let Some(&idx) = cx.impl_at.get(&(cx.file, it.span.start)) else { return };
    let imp = cx.table.impls()[idx].clone();
    let trait_sym = imp.trait_ref.trait_sym;
    let trait_name = cx.res.symbol(trait_sym).name.clone();
    let me = cx.name_of(&imp.self_ty);
    let drop_trait = cx.prelude_trait("Drop");
    let copy_trait = cx.prelude_trait("Clone");
    let special = Some(trait_sym) == drop_trait || Some(trait_sym) == copy_trait;

    // `Send` and `Share` come from a type's fields; an exception is a promise that nothing
    // else checks, which only `std` makes, as it writes its containers' `kills` (spec §22.2).
    if cx.table.crossing_of(trait_sym).is_some() && !cx.ws.module(cx.module).embedded {
        cx.error_help(
            codes::CROSSING_IMPL_OUTSIDE_STD,
            imp.span,
            format!("`{trait_name}` cannot be implemented outside the standard library"),
            format!("`{me}` is `{trait_name}` exactly when its fields are"),
            format!(
                "the compiler works out `{trait_name}` from a type's fields, so a type has it \
                 by holding what has it; to share a value between threads, hold it in a \
                 `Mutex` or an atomic (spec §22.2)"
            ),
        );
    }

    // `Enum` is every Dazzle enum's, with no `impl`, and nothing else's: a struct or a union is
    // not a set of named numbers, and an enum's own functions are written by codegen (D-0130).
    if cx.prelude_trait("Flags") == Some(trait_sym) {
        cx.error_help(
            codes::ENUM_IMPL,
            imp.span,
            "`Flags` cannot be implemented",
            "every `#[flags]` enum has `Flags` already, and nothing else can",
            "write `#[flags]` on an enum whose variants are bits to give it `has`, `insert` \
             and `remove` (spec §7.4)",
        );
    }
    if cx.prelude_trait("Enum") == Some(trait_sym) {
        cx.error_help(
            codes::ENUM_IMPL,
            imp.span,
            "`Enum` cannot be implemented",
            "every enum has `Enum` already, and nothing else can",
            "an enum's `from_value`, `from_name`, `variants` and `name` come with it; for \
             another type, write those functions in its body (spec §7.4)",
        );
    }

    // `impl<T> Describe<T> for Widget`: a call finds an implementation by its receiver, and
    // instantiates it at what the receiver's type solves its parameters to. One that only
    // the trait's arguments mention is left unsolved, and its C++ did not compile
    // (invariant 7). Refused until a call can solve it from the trait's arguments (T-0271).
    if !imp.self_ty.mentions_error() {
        let unsolved = imp.generics.iter().find(|g| {
            let map = HashMap::from([(g.param.id, Ty::Error)]);
            !cx.table.subst(&imp.self_ty, &map).mentions_error()
        });
        if let Some(g) = unsolved {
            let p = g.param.name.to_string();
            cx.error_help(
                codes::CODEGEN_UNSUPPORTED,
                g.span,
                format!("`{p}` is a parameter of this implementation that `{me}` does not mention"),
                format!("`{me}` does not say what `{p}` is"),
                format!(
                    "an implementation is instantiated at what its type's arguments are, so each \
                     of its parameters has to appear in the type it is for, as in `impl<{p}> \
                     {trait_name}<{p}> for Wrapper<{p}>`; one written only in the trait's \
                     arguments is not supported yet (spec §7.6, T-0271)"
                ),
            );
        }
    }

    // One implementation of a trait per type and arguments, or a call could not choose.
    // Reported at the later one. `Drop` and `Copy` have their own "declared twice".
    if !special {
        for j in 0..idx {
            let other = &cx.table.impls()[j];
            let same_args = other.trait_ref.args.len() == imp.trait_ref.args.len()
                && other
                    .trait_ref
                    .args
                    .iter()
                    .zip(&imp.trait_ref.args)
                    .all(|(a, b)| might_overlap(a, b));
            if other.trait_ref.trait_sym == trait_sym
                && same_args
                && might_overlap(&other.self_ty, &imp.self_ty)
            {
                let (ofile, ospan) = (other.file, other.span);
                cx.diags.push(
                    Diagnostic::error(
                        codes::OVERLAPPING_IMPL,
                        format!("`{trait_name}` is implemented twice for `{me}`"),
                    )
                    .at(cx.file, imp.span, "a second implementation")
                    .with_label(dz_diag::Label::secondary(ofile, ospan, "the first"))
                    .with_help(
                        "a type has one implementation of a trait for each set of arguments, \
                         or a call could not know which to use (spec §7.6)",
                    ),
                );
                break;
            }
        }
    }

    check_impl_conformance(cx, &imp, &trait_name, &me);
    reference_impl(cx, &imp, &trait_name, &me);

    // `impl Ord for S` promises an `Eq` as well, since every `Ord` is an `Eq` (spec §7.6).
    let map = imp.trait_ref.subst_map(cx.table.type_params(trait_sym));
    for s in cx.table.supertraits(trait_sym).to_vec() {
        let s = TraitRef {
            trait_sym: s.trait_sym,
            args: s.args.iter().map(|a| ty::substitute_with(a, &map, Some(&imp.self_ty))).collect(),
            span: s.span,
        };
        if !cx.table.implements_directly(&imp.self_ty, &s) {
            let sup = cx.trait_ref_name(&s);
            cx.error_help(
                codes::UNSATISFIED_BOUND,
                imp.span,
                format!("`{me}` implements `{trait_name}` but not `{sup}`, which it requires"),
                format!("`{trait_name}` requires `{sup}`"),
                format!("add `impl {sup} for {me} {{ … }}` (spec §7.6)"),
            );
        }
    }

    // The bodies. A method sees the type's private members only when the implementation
    // is in the type's own module (spec §4, §7.6).
    let privileged = match &imp.self_ty {
        Ty::Named { sym, .. } if cx.res.symbol(*sym).module == cx.module => Some(*sym),
        _ => None,
    };
    let special_owner = if special { cx.special_owner(&imp) } else { None };

    // A trait's method written for a struct is one of its methods, so it may not share a
    // field's name, inherited fields included (spec §7.3, T-0488): `(self.before)(a, b)` in a
    // method `before` once called the method, not the field, and recursed until the stack
    // overflowed. Only the methods written here: a trait's default stays the trait's.
    if let Ty::Named { sym, .. } = &imp.self_ty {
        let fields: Vec<String> = match cx.table.get(*sym) {
            Some(ItemSig::Struct(s)) => s.fields.iter().map(|f| f.name.clone()).collect(),
            _ => Vec::new(),
        };
        for m in &i.items {
            let MemberKind::Fn(f) = &m.kind else { continue };
            if fields.contains(&f.name.name) {
                let other = format!("a field of `{me}`");
                cx.field_method_clash(&f.name.name, f.name.span, "method", &other);
            }
        }
    }

    cx.push_impl_scope(idx);
    for m in &i.items {
        let MemberKind::Fn(f) = &m.kind else { continue };
        let Some(sig) = imp.methods.get(&f.name.name).cloned() else { continue };
        if f.body.is_none() {
            cx.error_help(
                codes::TRAIT_MEMBER_MISMATCH,
                f.name.span,
                format!("`{}` has no body", f.name.name),
                "an implementation must supply it",
                "only the trait's own declaration may leave a method without a body (spec §7.6)",
            );
            continue;
        }
        // `Drop` and `Copy` are the struct's destructor and copy constructor, and are
        // owned as such, so ownership analysis and codegen find them where they always did.
        let owner = match special_owner {
            Some(sym) if Some(trait_sym) == drop_trait && f.name.name == "drop" => {
                BodyOwner::Drop(sym)
            }
            Some(sym) if Some(trait_sym) == copy_trait && f.name.name == "clone" => {
                BodyOwner::Copy(sym)
            }
            _ => BodyOwner::ImplMethod { imp: idx as u32, name: f.name.name.clone() },
        };
        cx.push_params(&sig.generics);
        function_body(cx, privileged, owner, f, &sig, Some(imp.self_ty.clone()));
        cx.pop_params();
    }
    cx.pop_params();
}

/// A trait implemented for a `&T` or a `&mut T` declares no function that takes `self`
/// (spec §7.6): a method call on a reference reaches through to what it points at, so such
/// a method could never be called, or would be a second place a call could mean.
fn reference_impl(cx: &mut Ctx, imp: &ImplSig, trait_name: &str, me: &str) {
    let Ty::Ref { inner, .. } = &imp.self_ty else { return };
    let Some(spec) = cx.table.struct_sig(imp.trait_ref.trait_sym) else { return };
    let takes_self = |k: &&String| spec.methods.get(*k).is_some_and(|m| m.takes_self.is_some());
    let Some(method) = spec.method_keys.iter().find(takes_self).cloned() else { return };
    let inner = cx.name_of(inner);
    cx.error_help(
        codes::ORPHAN_IMPL,
        imp.span,
        format!("`{trait_name}` cannot be implemented for a reference type"),
        format!("`{trait_name}::{method}` takes `self`"),
        format!(
            "a method call on `{me}` reaches through to `{inner}`, so `{method}` could not be \
             called; a reference implements only traits whose functions take no `self`, so \
             implement `{trait_name}` for `{inner}`, or wrap the reference in a `view struct` \
             and implement it for that (spec §7.6)"
        ),
    );
}

/// Does an implementation supply what its trait asks (spec §7.6, §8.5)? Every method the
/// trait gives no default for, with the declared signature; nothing the trait does not
/// declare; and every associated type the trait leaves to the implementer.
fn check_impl_conformance(cx: &mut Ctx, imp: &ImplSig, trait_name: &str, me: &str) {
    let r = &imp.trait_ref;
    let Some(spec) = cx.table.struct_sig(r.trait_sym).cloned() else { return };
    for method in &spec.method_keys {
        // Read through this implementation, so `Mul<f32>` asks for `fn mul(&self, rhs:
        // f32)` rather than for `Rhs` (spec §11.2).
        let Some(want) = cx.table.trait_method(r, &imp.self_ty, method) else { continue };
        match imp.methods.get(method) {
            None if spec.methods[method].has_body => {}
            None => {
                let shown = signature_of(cx, method, &want);
                // The signature is already known exactly, so the diagnostic carries the
                // stub as an edit (spec §17.4). The body panics rather than returning a
                // default: a stub that silently answers `0` is a bug waiting to be found
                // at run time, and one that refuses to compile is a note to finish it.
                // A method with a return type therefore still reports `DZ0405` until it
                // is written — `panic` is not one of the divergent forms that satisfy
                // definite return (§10.5).
                let stub = vec![
                    format!("{shown} {{"),
                    "    panic!(\"not implemented\")".to_owned(),
                    "}".to_owned(),
                ];
                let mut d = Diagnostic::error(
                    codes::MISSING_TRAIT_MEMBER,
                    format!("`impl {trait_name} for {me}` does not implement `{method}`"),
                )
                .at(cx.file, imp.span, format!("`{trait_name}` requires `{method}`"))
                .with_help(format!("add `{shown}` (spec §7.6)"));
                if let Some(edit) = cx.insert_inside_braces(imp.block_span, &stub) {
                    d = d.with_fix(format!("implement `{method}`"), vec![edit]);
                }
                cx.diags.push(d);
            }
            Some(got) => {
                if let Some(why) = signature_differs(cx, &want, got) {
                    let shown = signature_of(cx, method, &want);
                    cx.diags.push(
                        Diagnostic::error(
                            codes::TRAIT_MEMBER_MISMATCH,
                            format!("`{method}` does not match `{trait_name}::{method}`"),
                        )
                        .at(cx.file, got.span, why)
                        .with_help(format!("`{trait_name}` declares `{shown}`")),
                    );
                } else {
                    clauses_within_trait(cx, method, trait_name, &want, got);
                }
            }
        }
    }
    for name in &imp.method_order {
        if spec.methods.contains_key(name) {
            continue;
        }
        let span = imp.methods[name].span;
        // One a required trait declares belongs in that trait's own implementation:
        // `convert` is `As<T>`'s, not `ImplicitAs<T>`'s.
        let required = cx.table.trait_closure(std::slice::from_ref(r), &imp.self_ty);
        let theirs = required.iter().find(|t| {
            cx.table.struct_sig(t.trait_sym).is_some_and(|s| s.methods.contains_key(name))
        });
        let help = match theirs {
            Some(t) => format!(
                "`{name}` is a method of `{0}`, which `{trait_name}` requires: write it in an \
                 `impl {0} for {me}` (spec §7.6)",
                cx.trait_ref_name(t)
            ),
            None => "an implementation holds exactly the trait's methods; a method of the type's \
                     own goes in the struct (spec §7.6)"
                .to_owned(),
        };
        cx.error_help(
            codes::TRAIT_MEMBER_MISMATCH,
            span,
            format!("`{name}` is not a method of `{trait_name}`"),
            "not in the trait",
            help,
        );
    }
    for assoc in &spec.assoc_types {
        if assoc.ty.is_some() {
            continue; // the trait chose it itself
        }
        match imp.assoc_types.iter().find(|a| a.name == assoc.name) {
            None => cx.error_help(
                codes::MISSING_TRAIT_MEMBER,
                imp.span,
                format!("`impl {trait_name} for {me}` does not choose `{}`", assoc.name),
                format!("`{trait_name}` names an associated type `{}`", assoc.name),
                format!(
                    "add `type {} = <some type>` — an associated type is chosen by each \
                     implementation (spec §8.5)",
                    assoc.name
                ),
            ),
            Some(chosen) if chosen.ty.is_none() => cx.error_help(
                codes::MISSING_TRAIT_MEMBER,
                chosen.span,
                format!("`{}` has no type", chosen.name),
                "declared but not chosen",
                format!("write `type {} = <some type>` (spec §8.5)", chosen.name),
            ),
            Some(_) => {}
        }
    }
    for chosen in &imp.assoc_types {
        let Some(declared) = spec.assoc_types.iter().find(|a| a.name == chosen.name) else {
            cx.error_help(
                codes::TRAIT_MEMBER_MISMATCH,
                chosen.span,
                format!("`{trait_name}` has no associated type `{}`", chosen.name),
                "not in the trait",
                "an implementation chooses the associated types its trait names (spec §8.5)",
            );
            continue;
        };
        // Whether a choice may be a view is the trait's to say (spec §6.7).
        if chosen.is_view {
            cx.error_help(
                codes::TRAIT_MEMBER_MISMATCH,
                chosen.span,
                format!("`view` is said by the trait, not by `impl {trait_name} for {me}`"),
                "`view` written on a choice",
                format!(
                    "write `type {}` here; the trait declares `view type {}` when an \
                     implementation may choose a view for it (spec §6.7)",
                    chosen.name, chosen.name
                ),
            );
        } else if !declared.is_view {
            if let Some(t) = chosen.ty.as_ref().filter(|t| cx.table.stored_as_view(t)) {
                let shown = cx.name_of(t);
                cx.error_help(
                    codes::REF_IN_FIELD,
                    chosen.span,
                    format!(
                        "`{shown}` {}, and `{trait_name}`'s `{}` is not a `view type`",
                        cx.table.stored_view_word(t),
                        chosen.name
                    ),
                    "a view chosen where it could be stored",
                    format!(
                        "generic code may store a value of `{}` anywhere; only a trait that \
                         declares `view type {}` takes a view for it (spec §6.7)",
                        chosen.name, chosen.name
                    ),
                );
            }
        }
    }
}

/// A struct declares each method once. The only methods that share a name are those of
/// one trait implemented at several arguments, and they live in separate `impl` blocks
/// (spec §7.6, §18.27) — so every repeat here is reported, at the later declaration.
/// `virtual` and `override`, checked in both directions (spec §7.3, 18.32).
///
/// A method that replaces a base's must say `override`, and an `override` must have
/// something to replace — so neither a silent shadow nor a signature that has drifted
/// away from the base's can get through. The signature must match exactly: the whole
/// point of a `virtual` is that a call through a `&Base` reaches this body.
/// The file a struct's method `name` is declared in: its struct's, or the `impl World { … }`
/// block's it was written in (spec §7.3, D-0139).
fn method_file(cx: &Ctx, owner: SymbolId, name: &str) -> dz_span::FileId {
    let block = cx.table.struct_sig(owner).and_then(|s| s.method_files.get(name).copied());
    block.unwrap_or(cx.res.symbol(owner).file)
}

fn check_overrides(cx: &mut Ctx, sym: SymbolId) {
    let Some(sig) = cx.table.struct_sig(sym).cloned() else { return };
    let me = cx.res.symbol(sym).name.clone();
    let bases: Vec<SymbolId> = cx.table.with_bases(sym).into_iter().skip(1).collect();

    for key in &sig.method_keys {
        let Some(mine) = sig.methods.get(key) else { continue };
        let name = key.split('#').next().unwrap_or(key);
        // The nearest base declaring a method of this name is the one being replaced.
        // A generic base's method is compared at the base's arguments: `Panel<T>`'s
        // `fn set(&mut self, v: T)` is `set(&mut self, v: i32)` to `Button : Panel<i32>`.
        let own: Vec<Ty> = cx.table.type_params(sym).iter().map(ParamDef::as_arg).collect();
        let found = bases.iter().find_map(|b| {
            let bsig = cx.table.struct_sig(*b)?;
            let bkey = bsig.overloads.get(name)?.first()?;
            let theirs = bsig.methods.get(bkey)?;
            let args = cx.table.args_as(sym, &own, *b);
            Some((*b, cx.instantiate_sig(*b, &args, theirs)))
        });

        match (mine.dispatch, found) {
            (Dispatch::Override, None) => {
                let mut d = dz_diag::Diagnostic::error(
                    codes::BAD_OVERRIDE,
                    format!("`{me}::{name}` overrides nothing"),
                )
                .at(cx.file, mine.span, "no base declares this method")
                .with_help(format!(
                    "`override` replaces a base's `virtual fn {name}`; without one to replace, \
                     drop the `override` and this is an ordinary method (spec §7.3)"
                ));
                // A guess: the name may be the mistake rather than the keyword (T-0073).
                if let Some(edit) = dispatch_keyword_edit(cx, mine.span, "override", "") {
                    d = d.with_suggestion("drop `override`", vec![edit]);
                }
                cx.diags.push(d);
            }
            (Dispatch::Static | Dispatch::Virtual, Some((b, theirs))) => {
                let bname = cx.res.symbol(b).name.clone();
                let what = if mine.dispatch == Dispatch::Virtual {
                    format!(
                        "`virtual` declares a new one; to replace `{bname}`'s, write \
                         `override fn {name}`"
                    )
                } else {
                    format!(
                        "a name means one thing in a type — write `override fn {name}` to \
                         replace `{bname}`'s, or rename this one (spec §7.3)"
                    )
                };
                let mut d = dz_diag::Diagnostic::error(
                    codes::SHADOWS_BASE_MEMBER,
                    format!("`{name}` is already inherited from `{bname}`"),
                )
                .at(method_file(cx, sym, key), mine.span, "redeclared here")
                .with_label(dz_diag::Label::secondary(
                    method_file(cx, b, name),
                    theirs.span,
                    "inherited from here",
                ))
                .with_help(what);
                // `override` where the base's method is `virtual` (T-0073): offered, never
                // applied by `dz fix`, since it changes which method a `&Base` calls and the
                // help's other answer, a rename, may be the one meant.
                if theirs.dispatch == Dispatch::Virtual {
                    let edit = match mine.dispatch {
                        Dispatch::Virtual => {
                            dispatch_keyword_edit(cx, mine.span, "virtual", "override ")
                        }
                        _ => dispatch_keyword_edit(cx, mine.span, "", "override "),
                    };
                    if let Some(edit) = edit {
                        d = d.with_suggestion(format!("override `{bname}::{name}`"), vec![edit]);
                    }
                }
                cx.diags.push(d);
            }
            (Dispatch::Override, Some((b, theirs))) => {
                if theirs.dispatch == Dispatch::Static {
                    let bname = cx.res.symbol(b).name.clone();
                    cx.diags.push(
                        dz_diag::Diagnostic::error(
                            codes::BAD_OVERRIDE,
                            format!("`{bname}::{name}` is not `virtual`"),
                        )
                        .at(cx.file, mine.span, "cannot be overridden")
                        .with_label(dz_diag::Label::secondary(
                            method_file(cx, b, name),
                            theirs.span,
                            "declared here, without `virtual`",
                        ))
                        .with_help(format!(
                            "a method is dispatched statically unless it says otherwise — \
                             mark `{bname}`'s `virtual fn {name}` to let a derived type \
                             replace it (spec §7.3)"
                        )),
                    );
                } else if check_override_signature(cx, &me, name, mine, b, &theirs) {
                    // Reported where the override is written, its `impl` block's file.
                    let written = method_file(cx, sym, key);
                    let here = std::mem::replace(&mut cx.file, written);
                    clauses_within_base(cx, &me, name, b, &theirs, mine);
                    cx.file = here;
                }
            }
            _ => {}
        }
    }
}

/// An edit to the dispatch keyword of the method named at `name`: `old` the keyword written
/// before its `fn` (`""` for none), replaced by `new`, which ends in a space when not
/// empty. `None` where the text is not as expected, a method a macro wrote among them,
/// whose tokens are at the invocation (§12).
fn dispatch_keyword_edit(cx: &Ctx, name: Span, old: &str, new: &str) -> Option<dz_diag::Edit> {
    let text = cx.map.try_get(cx.file)?.text();
    let before = text.get(..name.start as usize)?.trim_end();
    let fn_at = before.strip_suffix("fn")?.len();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    if text[..fn_at].chars().next_back().is_some_and(word) {
        return None;
    }
    let lead = text[..fn_at].trim_end();
    let span = if old.is_empty() {
        Span::new(fn_at, fn_at)
    } else {
        let start = lead.strip_suffix(old)?.len();
        // `old` as a whole word, and everything after it up to `fn`.
        if lead[..start].chars().next_back().is_some_and(word) {
            return None;
        }
        Span::new(start, fn_at)
    };
    Some(dz_diag::Edit { file: cx.file, span, text: new.to_owned() })
}

/// An `override` must have the base's signature exactly. A call through a `&Base` is
/// compiled against the base's declaration, so anything else would be a different method
/// wearing its name (spec §7.3). Whether it matches; its clauses are held to the base's
/// apart, by [`clauses_within_base`].
fn check_override_signature(
    cx: &mut Ctx,
    me: &str,
    name: &str,
    mine: &FnSig,
    base: SymbolId,
    theirs: &FnSig,
) -> bool {
    let bname = cx.res.symbol(base).name.clone();
    let mismatch = if mine.params.len() != theirs.params.len() {
        Some(format!(
            "it takes {} argument(s) where `{bname}::{name}` takes {}",
            mine.params.len(),
            theirs.params.len()
        ))
    } else if let Some(i) = (0..mine.params.len()).find(|&i| {
        let (m, t) = (&mine.params[i].ty, &theirs.params[i].ty);
        m != t || !ty::same_clauses(m, t)
    }) {
        Some(format!(
            "argument {} is `{}` where `{bname}::{name}` has `{}`",
            i + 1,
            cx.name_of(&mine.params[i].ty),
            cx.name_of(&theirs.params[i].ty)
        ))
    } else if mine.ret != theirs.ret || !ty::same_clauses(&mine.ret, &theirs.ret) {
        Some(format!(
            "it returns `{}` where `{bname}::{name}` returns `{}`",
            cx.name_of(&mine.ret),
            cx.name_of(&theirs.ret)
        ))
    } else if mine.is_mut != theirs.is_mut {
        let want = if theirs.is_mut { "&mut self" } else { "&self" };
        Some(format!("`{bname}::{name}` takes `{want}`"))
    } else if mine.fallible != theirs.fallible {
        let want = if theirs.fallible { "is fallible" } else { "is not fallible" };
        Some(format!("`{bname}::{name}` {want}"))
    } else {
        None
    };

    let Some(detail) = mismatch else { return true };
    cx.diags.push(
        dz_diag::Diagnostic::error(
            codes::BAD_OVERRIDE,
            format!("`{me}::{name}` does not match the method it overrides"),
        )
        .at(cx.file, mine.span, detail)
        .with_label(dz_diag::Label::secondary(
            method_file(cx, base, name),
            theirs.span,
            "overriding this",
        ))
        .with_help(
            "an override is reached through a `&Base`, which is compiled against the \
             base's signature — so the two must be the same (spec §7.3)"
                .to_owned(),
        ),
    );
    false
}

fn report_duplicate_methods(cx: &mut Ctx, sym: SymbolId) {
    let Some(sig) = cx.table.methods_sig(sym).cloned() else { return };
    let me = cx.res.symbol(sym).name.clone();
    for key in &sig.method_keys {
        if !key.contains('#') {
            continue;
        }
        let base = key.split('#').next().unwrap_or(key);
        let Some(m) = sig.methods.get(key) else { continue };
        // Where it is written: an `impl World { … }` block's own file (spec §7.3).
        let written = sig.method_files.get(key).copied().unwrap_or(cx.file);
        let here = std::mem::replace(&mut cx.file, written);
        cx.error_help(
            codes::DUPLICATE_METHOD,
            m.span,
            format!("`{me}` has more than one method named `{base}`"),
            "declared again here",
            "a struct declares each method once, in its body or in an `impl` block of its \
             module; to implement one trait at several arguments, like `Mul<f32>` and \
             `Mul<Vec2>`, write one `impl` for each (spec §7.3, §18.27)",
        );
        cx.file = here;
    }
}

/// An implementation's clauses promise no more than its trait's (spec §6.7): a call through
/// the trait reads the trait's, so a kill or a result tie the trait does not name would go
/// unseen. Each path the implementation names is one the trait names, or under one, by
/// parameter position, `self` first; with no `in`, either side's result is in its one view
/// input, as everywhere.
fn clauses_within_trait(cx: &mut Ctx, method: &str, trait_name: &str, want: &FnSig, got: &FnSig) {
    let ceiling = Ceiling {
        code: codes::IMPL_CLAUSE_WIDER,
        method,
        mine: format!("`{method}`"),
        theirs: format!("`{trait_name}::{method}`"),
        owner: "the trait".to_owned(),
        owners: "the trait's".to_owned(),
        through: format!("`{trait_name}`"),
        declared: None,
    };
    clauses_within(cx, &ceiling, want, got);
}

/// An override's clauses promise no more than the method it overrides (spec §6.7, §7.3,
/// T-0238): a call through a `&Base` is compiled against the base's signature, clauses and
/// all, so a kill, a send or a result's place the base does not name would go unseen by the
/// caller, which reads freed memory after it. By the trait rule's measure, parameter by
/// position. An override that promises less is fine.
fn clauses_within_base(
    cx: &mut Ctx,
    me: &str,
    name: &str,
    base: SymbolId,
    want: &FnSig,
    got: &FnSig,
) {
    let bname = cx.res.symbol(base).name.clone();
    let ceiling = Ceiling {
        code: codes::OVERRIDE_CLAUSE_WIDER,
        method: name,
        mine: format!("`{me}::{name}`"),
        theirs: format!("`{bname}::{name}`"),
        owner: "the method it overrides".to_owned(),
        owners: "the base's".to_owned(),
        through: format!("a `&{bname}`"),
        declared: Some((method_file(cx, base, name), want.span)),
    };
    clauses_within(cx, &ceiling, want, got);
}

/// What an implementation's or an override's clauses are held to, for the words of the
/// report: a trait's method, or the base's method it overrides.
struct Ceiling<'a> {
    code: &'static str,
    /// The method's name, as it is called.
    method: &'a str,
    /// The method held to the ceiling, quoted: `` `add` ``, `` `Derived::grow` ``.
    mine: String,
    /// The method whose clauses are the ceiling, quoted: `` `Tally::add` ``.
    theirs: String,
    /// What that is, in a label: "the trait", "the method it overrides".
    owner: String,
    /// Its possessive: "the trait's", "the base's".
    owners: String,
    /// What a call is made through: `` `Tally` ``, `` a `&Base` ``.
    through: String,
    /// Where the ceiling is declared, shown beside the report when it is a base's method.
    declared: Option<(dz_span::FileId, Span)>,
}

/// Each clause of `got` within `want`'s, as [`clauses_within_trait`] says, reported in the
/// words of `ceiling`.
fn clauses_within(cx: &mut Ctx, ceiling: &Ceiling, want: &FnSig, got: &FnSig) {
    let Ceiling { code, method, mine: me, theirs: them, owner, owners, through, .. } = ceiling;
    let code = *code;
    let report = |cx: &mut Ctx, span: Span, msg: String, label: &str, help: String| {
        let mut d = Diagnostic::error(code, msg).at(cx.file, span, label).with_help(help);
        if let Some((file, at)) = ceiling.declared {
            let label = format!("the clauses a call through {through} reads");
            d = d.with_label(dz_diag::Label::secondary(file, at, label));
        }
        cx.diags.push(d);
    };
    let names = |s: &FnSig| -> Rc<[String]> {
        s.takes_self
            .map(|_| "self".to_owned())
            .into_iter()
            .chain(s.params.iter().map(|p| p.name.clone()))
            .collect()
    };
    let clauses = |s: &FnSig| FnKills::Known {
        names: names(s),
        results: s.ret_ties.iter().cloned().collect(),
        paths: s.kills.iter().cloned().collect(),
        statics: s.statics.clone().into(),
        sends: s.sends.iter().cloned().collect(),
        homes: s.ret_home.iter().cloned().collect(),
        lends: s.lends.iter().cloned().collect(),
        keys: s.tie_keys.iter().cloned().collect(),
    };
    let params: Vec<Ty> = got
        .takes_self
        .map(|mutable| Ty::Ref { mutable, inner: Rc::new(Ty::SelfTy) })
        .into_iter()
        .chain(got.params.iter().map(|p| p.ty.clone()))
        .collect();
    let (mine, theirs) = (clauses(got), clauses(want));
    let listed = |paths: &[dz_ast::TiePath]| match paths.len() {
        0 => "nothing".to_owned(),
        _ => paths
            .iter()
            .map(|p| format!("`{}`", dz_ast::dump::tie_path_str(p)))
            .collect::<Vec<_>>()
            .join(", "),
    };
    if !mine.kills_within(&theirs, &params) {
        let (may, allowed) = (listed(&got.kills), listed(&want.kills));
        let span = got.kills_span.unwrap_or(got.span);
        // Two ways out the plain advice does not show (T-0373). A base whose overrides need
        // room says so itself: `kills self` is the most any of them may kill in `self`
        // (D-0135). And clauses are compared as written, not by the memory they name, so
        // `self.m_things@items` is not within `self@things` even where the tie makes them one.
        let in_self = |p: &dz_ast::TiePath| p.module.is_empty() && p.root.name == "self";
        let mut help = format!(
            "a call through {through} relies on {owners} clause: kill no more, or widen \
             {them}'s `kills`"
        );
        let base_kills_self = want.kills.iter().any(|p| in_self(p) && p.steps.is_empty());
        if !got.kills.is_empty() && got.kills.iter().all(in_self) && !base_kills_self {
            help.push_str("; `kills self` there allows any kill in `self`");
        }
        // A struct's own tie, `self@things`: the one case where two spellings name one place.
        let named_tie =
            |p: &dz_ast::TiePath| in_self(p) && matches!(p.steps.first(), Some(TieStep::Tie(_)));
        if want.kills.iter().chain(&got.kills).any(named_tie) {
            help.push_str(&format!(
                "; a clause is matched as written, so spell a tie as {them} does"
            ));
        }
        help.push_str(" (spec §6.7)");
        report(
            cx,
            span,
            format!("{me} kills {may}, and {them} allows {allowed}"),
            &format!("kills more than {owner} allows"),
            help,
        );
    } else if !mine.results_within(&theirs, &params) {
        let shown = |s: &FnSig| match s.ret_ties.len() {
            0 => "its one view input".to_owned(),
            _ => listed(&s.ret_ties),
        };
        let (may, allowed) = (shown(got), shown(want));
        report(
            cx,
            got.span,
            format!("{me}'s result may point into {may}, and {them}'s into {allowed}"),
            &format!("its result may point where {owners} may not"),
            format!(
                "a call through {through} relies on {owners} `in`: point into no more, or \
                 widen {them}'s (spec §6.7)"
            ),
        );
    }
    // `sends` and an owned result's `in … @home` (D-0097) are promises too: a call through
    // the trait, or through a bound, places what it hands the method and keeps what comes
    // back by the trait's clauses alone, so an implementation's may say no more (T-0202).
    // One pair or one home of the implementation's at a time, so the report names it.
    let only = |sends: &[dz_ast::Send], homes: &[dz_ast::TiePath]| FnKills::Known {
        names: names(got),
        results: Rc::from([]),
        paths: Rc::from([]),
        statics: got.statics.clone().into(),
        sends: sends.into(),
        homes: homes.into(),
        lends: Rc::from([]),
        keys: got.tie_keys.iter().cloned().collect(),
    };
    let shown = |p: &dz_ast::TiePath| dz_ast::dump::tie_path_str(p);
    if let Some(send) =
        got.sends.iter().find(|s| !only(std::slice::from_ref(s), &[]).sends_within(&theirs))
    {
        let pair = format!("{} to {}", shown(&send.what), shown(&send.to));
        report(
            cx,
            send.span,
            format!("{me} sends `{pair}`, and {them} does not say so"),
            &format!("sends what {owner} does not"),
            format!(
                "a call through {through} places what it hands `{method}` by {owners} clause: \
                 send no more, or add `sends {pair}` to {them} (spec §6.7)"
            ),
        );
    }
    if let Some(home) =
        got.ret_home.iter().find(|h| !only(&[], std::slice::from_ref(h)).homes_within(&theirs))
    {
        let allowed = match want.ret_home.len() {
            0 => "is built for its caller".to_owned(),
            _ => format!("is in {}", listed(&want.ret_home)),
        };
        report(
            cx,
            home.span,
            format!("{me}'s result is in `{}`, and {them}'s {allowed}", shown(home)),
            &format!("its result lives where {owners} does not"),
            format!(
                "a call through {through} keeps the result where {owners} `in` says: return a \
                 value built for the caller, or add `in {}` to {them}'s result (spec §6.7)",
                shown(home)
            ),
        );
    }
}

/// Why two signatures differ, phrased for a label. `None` when they match.
fn signature_differs(cx: &Ctx, want: &FnSig, got: &FnSig) -> Option<String> {
    // A method's own type parameters match by position, whatever they are called: the
    // implementation's `U` is the trait's `T` (D-0108). Each is bounded as the trait's is,
    // so a call checked against the trait's bounds is one the implementation accepts.
    if want.generics.len() != got.generics.len() {
        let (w, g) = (want.generics.len(), got.generics.len());
        return Some(format!(
            "has {g} type {}, but the trait declares {w}",
            plural(g, "parameter")
        ));
    }
    let renamed;
    let got = if got.generics.is_empty() {
        got
    } else {
        let map: HashMap<u32, Ty> = got
            .generics
            .iter()
            .zip(&want.generics)
            .map(|(g, w)| (g.param.id, Ty::Param(w.param.clone())))
            .collect();
        for (i, (w, g)) in want.generics.iter().zip(&got.generics).enumerate() {
            let bounds: Vec<TraitRef> = g
                .bounds
                .iter()
                .map(|b| TraitRef {
                    trait_sym: b.trait_sym,
                    args: b.args.iter().map(|a| ty::substitute(a, &map)).collect(),
                    span: b.span,
                })
                .collect();
            let same = bounds.len() == w.bounds.len()
                && bounds.iter().all(|b| {
                    w.bounds.iter().any(|x| x.trait_sym == b.trait_sym && x.args == b.args)
                });
            if !same || g.param.view != w.param.view {
                return Some(format!(
                    "type parameter {} is bounded differently from the trait's `{}`",
                    i + 1,
                    w.name()
                ));
            }
        }
        let mut copy = got.clone();
        for p in &mut copy.params {
            p.ty = ty::substitute(&p.ty, &map);
        }
        copy.ret = ty::substitute(&copy.ret, &map);
        renamed = copy;
        &renamed
    };
    if want.params.len() != got.params.len() {
        let (w, g) = (want.params.len(), got.params.len());
        return Some(format!("takes {g} {}, but the trait declares {w}", plural(g, "parameter")));
    }
    for (i, (w, g)) in want.params.iter().zip(&got.params).enumerate() {
        if w.ty != g.ty || !ty::same_clauses(&w.ty, &g.ty) {
            let (wn, gn) = (type_name(cx.res, &w.ty), type_name(cx.res, &g.ty));
            return Some(format!("parameter {} is `{gn}`, but the trait declares `{wn}`", i + 1));
        }
    }
    if want.ret != got.ret || !ty::same_clauses(&want.ret, &got.ret) {
        let (wn, gn) = (type_name(cx.res, &want.ret), type_name(cx.res, &got.ret));
        return Some(format!("returns `{gn}`, but the trait declares `{wn}`"));
    }
    if want.fallible != got.fallible {
        return Some(if want.fallible {
            "the trait declares this fallible (`!->`)".to_owned()
        } else {
            "the trait does not declare this fallible".to_owned()
        });
    }
    if want.takes_self != got.takes_self {
        return Some(match want.takes_self {
            Some(true) => "the trait's method takes `&mut self`".to_owned(),
            Some(false) => "the trait's method takes `&self`".to_owned(),
            None => "the trait declares this without a receiver".to_owned(),
        });
    }
    if want.is_unsafe != got.is_unsafe {
        return Some(if want.is_unsafe {
            "the trait declares this `unsafe fn`".to_owned()
        } else {
            "the trait does not declare this `unsafe`".to_owned()
        });
    }
    None
}

/// A signature as it would be written in source, for a `help:` that can be pasted.
fn signature_of(cx: &Ctx, name: &str, sig: &FnSig) -> String {
    let recv = match sig.takes_self {
        Some(true) => vec!["&mut self".to_owned()],
        Some(false) => vec!["&self".to_owned()],
        None => vec![],
    };
    let params: Vec<String> = recv
        .into_iter()
        .chain(sig.params.iter().map(|p| format!("{}: {}", p.name, type_name(cx.res, &p.ty))))
        .collect();
    let arrow = if sig.fallible { "!->" } else { "->" };
    let ret = match &sig.ret {
        Ty::Void => String::new(),
        other => format!(" {arrow} {}", type_name(cx.res, other)),
    };
    let unsafe_ = if sig.is_unsafe { "unsafe " } else { "" };
    // A method's own type parameters, with their bounds, as written (D-0108).
    let generics = if sig.generics.is_empty() {
        String::new()
    } else {
        let each: Vec<String> = sig
            .generics
            .iter()
            .map(|g| {
                let view = if g.param.view { "view " } else { "" };
                let bounds: Vec<String> = g
                    .bounds
                    .iter()
                    .map(|b| {
                        let n = cx.res.symbol(b.trait_sym).name.clone();
                        match b.args.as_slice() {
                            [] => n,
                            // `T: Mul` is `Mul<T>`, and is written without the default.
                            [only] if *only == Ty::Param(g.param.clone()) => n,
                            args => {
                                let a: Vec<String> =
                                    args.iter().map(|a| type_name(cx.res, a)).collect();
                                format!("{n}<{}>", a.join(", "))
                            }
                        }
                    })
                    .collect();
                if bounds.is_empty() {
                    format!("{view}{}", g.name())
                } else {
                    format!("{view}{}: {}", g.name(), bounds.join(" + "))
                }
            })
            .collect();
        format!("<{}>", each.join(", "))
    };
    format!("{unsafe_}fn {name}{generics}({}){ret}", params.join(", "))
}

fn check_members(cx: &mut Ctx, sym: SymbolId, members: &[Member]) {
    check_owns_are_released(cx, sym);
    // Constructors are addressed by position in declaration order (spec §7.2), and methods
    // by key, since two may share a name (spec §18.27).
    let mut ctors = 0usize;
    let keys = cx.table.methods_sig(sym).map(|s| s.method_keys.clone()).unwrap_or_default();
    let mut fns = 0usize;
    for m in members {
        // A method from an `impl World { … }` block is checked in the file it is written
        // in: its body's file, its diagnostics, its imports (spec §7.3, D-0139).
        let saved_file = m.file.map(|f| std::mem::replace(&mut cx.file, f));
        check_member(cx, sym, m, &keys, &mut ctors, &mut fns);
        if let Some(f) = saved_file {
            cx.file = f;
        }
    }
    check_members_end(cx, sym, members);
}

fn check_member(
    cx: &mut Ctx,
    sym: SymbolId,
    m: &Member,
    keys: &[String],
    ctors: &mut usize,
    fns: &mut usize,
) {
    {
        match &m.kind {
            // Removed by the driver before this phase (spec §12.10).
            MemberKind::CfgIf(_) => {}
            MemberKind::Const(c) => {
                let declared = cx
                    .table
                    .struct_sig(sym)
                    .and_then(|s| s.consts.iter().find(|x| x.name == c.name.name))
                    .map(|x| x.ty.clone())
                    .unwrap_or(Ty::Error);
                let owner = BodyOwner::AssocConst { owner: sym, name: c.name.name.clone() };
                let mut body = Body::new(cx, None, Ty::Void, owner, c.value.span);
                let checked = body.expr(&c.value, Some(&declared));
                if !declared.is_error() {
                    body.expect(&declared, &checked.ty, c.value.span);
                    // Folded into every use, so it may not do anything a use would repeat:
                    // constants, and the address of a static — which is what lets a
                    // `thread_local` one be each thread's own (spec §7.3, §7.7).
                    if !body.is_assoc_const_value(checked.id) {
                        body.cx.error_help(
                            codes::STATIC_INITIALISER,
                            c.value.span,
                            format!(
                                "`{}` must be a constant or the address of a static",
                                c.name.name
                            ),
                            "computed when it is used",
                            "a constant in a type is a literal, a `const`, a literal built of \
                             those, or `&STATIC` / `unsafe { &mut STATIC }` (spec §7.3)",
                        );
                    }
                    if crate::lift::makes_slice(&declared, &checked.ty) {
                        body.hir.set_ret(declared);
                    }
                }
                body.finish_value(c.value.span, checked);
            }
            MemberKind::Field(f) => {
                // A field of function type, `on_spawn: fn(w: &mut World) kills w` (§6.7).
                let declared = cx
                    .table
                    .struct_sig(sym)
                    .and_then(|s| s.fields.iter().find(|x| x.name == f.name.name))
                    .map(|x| x.ty.clone());
                if let Some(t) = declared {
                    let span = f.ty.span;
                    let found = crate::ties::check_fn_types(
                        &cx.table,
                        cx.res,
                        cx.module,
                        &t,
                        Some(&f.ty),
                        span,
                    );
                    cx.report_fn_types(found);
                }
                if let Some(default) = &f.default {
                    let found = cx
                        .table
                        .struct_sig(sym)
                        .and_then(|s| s.fields.iter().position(|x| x.name == f.name.name));
                    let expected = found
                        .and_then(|i| cx.table.struct_sig(sym).map(|s| s.fields[i].ty.clone()))
                        .unwrap_or(Ty::Error);
                    let owner = BodyOwner::FieldDefault { owner: sym, index: found.unwrap_or(0) };
                    let mut body = Body::new(cx, Some(sym), Ty::Void, owner, default.span);
                    let checked = body.expr(default, Some(&expected));
                    body.expect(&expected, &checked.ty, default.span);
                    // An array where the field is a slice is viewed by its default's own
                    // function, where a constant array is still the object in static
                    // storage: a slice made where the default is used would view a copy.
                    if crate::lift::makes_slice(&expected, &checked.ty) {
                        body.hir.set_ret(expected.clone());
                    }
                    body.finish_value(default.span, checked);
                } else if let Some(index) = cx
                    .table
                    .struct_sig(sym)
                    .and_then(|s| s.fields.iter().position(|x| x.name == f.name.name))
                {
                    // A field of a type with constructors, left at its default, is built by
                    // the one that takes no arguments, as `let x: T` is (spec §6.2, D-0115):
                    // a default of its own, written by the compiler, `items: List<u8> =
                    // List<u8>()`, placed as a written one is.
                    let t = cx.table.struct_sig(sym).map(|s| s.fields[index].ty.clone());
                    let built =
                        |t: &Ty| default_ctor(cx, t, Some(sym)).is_some() || default_literal(cx, t);
                    if let Some(t) = t.filter(built) {
                        let owner = BodyOwner::FieldDefault { owner: sym, index };
                        let mut body = Body::new(cx, Some(sym), Ty::Void, owner, f.ty.span);
                        if let Some(checked) = body.default_built(&t, f.ty.span) {
                            body.finish_value(f.ty.span, checked);
                        }
                    }
                }
            }
            MemberKind::Fn(f) => {
                let key = keys.get(*fns).cloned().unwrap_or_else(|| f.name.name.clone());
                *fns += 1;
                if f.dispatch != Dispatch::Static {
                    refuse_generic_method(
                        cx,
                        f,
                        "a `virtual` method has one slot in the vtable, and an instance per type \
                         argument would need one each; take the varying part as a trait \
                         reference instead (spec §7.3, §8.1)",
                    );
                }
                let sig = cx.table.methods_sig(sym).and_then(|s| s.methods.get(&key)).cloned();
                if let Some(sig) = sig {
                    let owner = BodyOwner::Method { owner: sym, name: key };
                    // The method's own parameters on top of the struct's, which the caller
                    // has already pushed (spec §8.1).
                    cx.push_params(&sig.generics);
                    function_body(cx, Some(sym), owner, f, &sig, None);
                    cx.pop_params();
                }
            }
            MemberKind::Ctor(f) => {
                // A constructor runs on the object, so `self` is mutable.
                let (params, variadic) = cx.param_sigs(&f.params);
                let marked = m.attrs.iter().find(|a| a.name.name == "main_thread");
                let sig = FnSig {
                    tie_keys: Vec::new(),
                    ret_cast: false,
                    dispatch: Dispatch::Static,
                    variadic,
                    params,
                    ret: Ty::Void,
                    fallible: false,
                    takes_self: Some(true),
                    is_mut: true,
                    is_unsafe: false,
                    foreign_unsafe: None,
                    text_unsafe: None,
                    owns_result: false,
                    statics: Vec::new(),
                    vis: m.vis,
                    span: f.name.span,
                    generics: Vec::new(),
                    has_body: f.body.is_some(),
                    // A constructor returns nothing and kills nothing (spec §6.7).
                    ret_ties: Vec::new(),
                    kills: Vec::new(),
                    kills_span: None,
                    kills_unknown: false,
                    main_thread: marked.is_some(),
                    main_thread_span: marked.map(|a| a.span),
                    no_heap: None,
                    entry_point: false,
                    sends: Vec::new(),
                    sends_span: None,
                    lends: Vec::new(),
                    lends_span: None,
                    ret_span: None,
                    ret_home: Vec::new(),
                    ret_in_span: None,
                };
                let owner = BodyOwner::Ctor { owner: sym, index: *ctors };
                *ctors += 1;
                function_body(cx, Some(sym), owner, f, &sig, None);
            }
            // Checked once for the whole struct, below.
            MemberKind::Tie(_) | MemberKind::TypeAlias { .. } | MemberKind::Error => {}
        }
    }
}

/// What is checked of a struct once each member has been: its ties (spec §6.7).
fn check_members_end(cx: &mut Ctx, sym: SymbolId, _members: &[Member]) {
    for e in crate::ties::check_struct(&cx.table, cx.res, sym) {
        cx.error_help(e.code, e.span, e.message, e.label, e.help);
    }
}

/// Spec §6.5, decision §18.4: **a type with an `own` field and no `drop` is an error.**
///
/// `own` is a promise that this struct releases the resource, so a struct that makes it
/// and never keeps it is a leak the compiler can see from the declaration alone. No flow
/// information is involved, which is why the rule lives here rather than in `dz_flow`.
fn check_owns_are_released(cx: &mut Ctx, sym: SymbolId) {
    // Keyed on the lowered type rather than on the AST's `own` flag: `own ^T` reaches
    // the parser two ways — as a field modifier and as part of the type — and only the
    // signature has both already folded into one answer.
    let first = match cx.table.struct_sig(sym) {
        Some(s) if s.drop.is_none() => s
            .fields
            .iter()
            .find(|f| matches!(f.ty, Ty::OwnPtr { .. }))
            .map(|f| (f.name.clone(), f.span)),
        _ => None,
    };
    let Some((name, span)) = first else { return };
    let owner = cx.res.symbol(sym).name.clone();
    cx.error_help(
        codes::OWN_FIELD_WITHOUT_DROP,
        span,
        format!("`{owner}` owns a resource but never releases it"),
        "this field is marked `own`",
        format!(
            "add a `drop()` that releases `{name}`, or remove `own` if {owner} does not \
             own this pointer (spec §6.5)"
        ),
    );
}

fn check_enum(cx: &mut Ctx, it: &Item, e: &EnumDecl) {
    let Some(sym) = cx.symbol_of(it) else { return };
    let backing = match cx.table.get(sym) {
        Some(ItemSig::Enum { backing, .. }) => *backing,
        _ => IntTy::I32,
    };
    let (lo, hi) = backing.range(cx.ws.target.pointer_bits());
    for v in &e.variants {
        let Some(value) = &v.value else { continue };
        let Some(n) = const_int_literal(value) else {
            cx.error_help(
                codes::TYPE_MISMATCH,
                value.span,
                "enum values must be integer constants",
                "not a constant integer",
                "enums are named integers (spec §7.4)",
            );
            continue;
        };
        {
            if n < lo || n > hi {
                let name = backing.name();
                cx.error_help(
                    codes::LITERAL_OUT_OF_RANGE,
                    value.span,
                    format!("`{n}` does not fit in `{name}`"),
                    format!("outside the range of `{name}`"),
                    format!("valid values are {lo} to {hi}"),
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Local {
    ty: Ty,
    mutable: bool,
    slot: Slot,
}

/// What one pass of a `for` hands to its bindings (spec §10.4).
enum ForItem {
    /// A value with no home: a range's number, what a consuming loop moves out, an
    /// iterator's `get` that returns by value. Only `e` can take it.
    Value(Ty),
    /// An element that lives somewhere — in an array, a slice, or behind the reference an
    /// iterator returns. `e` copies it, `&e` refers to it, `&mut e` also writes it.
    Place { ty: Ty, writable: bool },
}

/// The help for writing `self` or a field of it in a method that takes `&self` (spec §7.3).
const SELF_FIELD_HELP: &str = "a field is written through `&mut self`, a `let mut` value or a \
     `^mut` pointer; this method takes `&self`, so make it take `&mut self` (spec §7.3)";

/// What an in-scope name denotes once it is resolved.
///
/// A method body sees its own fields unqualified (spec §7.3), so not every name in scope
/// is a variable. Recording which is which here is what stops the HIR from turning a field
/// into a local that codegen would then emit as an undeclared identifier.
#[derive(Clone, Copy)]
enum Slot {
    Local(LocalId),
    /// A field of `self`, by index into the type's declaration order.
    SelfField {
        index: usize,
    },
    /// Inside a closure, a name of the body around it: entry `k` of the innermost
    /// closure's [`ClosureFrame::sources`], captured by reference where it is used (spec
    /// §7.8).
    Capture(usize),
}

/// An `or { … }` clause being checked: whether it says `ignore`, and the first `return` in
/// it, which is how it drops an `Error` it neither binds nor ignores (spec §9.5, D-0019).
#[derive(Default)]
struct OrBlock {
    ignored: bool,
    returns: Option<Span>,
}

/// A closure being checked (spec §7.8): what each name around it is, and the body it is
/// written in, whose arena is set aside until the closure's own is finished.
struct ClosureFrame {
    sources: Vec<CaptureSource>,
    parent: BodyBuilder,
}

/// A name the closure may capture, as the body around it has it.
struct CaptureSource {
    name: String,
    slot: Slot,
    ty: Ty,
    /// Where the name is bound, which the capture's parameter takes as its own, so that
    /// going to its definition from inside the closure reaches the binding. A field of
    /// `self` has none in the body; its capture is where it is first used.
    span: Option<Span>,
}

struct Body<'a, 'c> {
    cx: &'c mut Ctx<'a>,
    scopes: Vec<HashMap<String, Local>>,
    /// The enclosing function's return type, for `return` and `try`.
    ret: Ty,
    self_ty: Option<SymbolId>,
    /// Whether the enclosing signature is `!->`, which is what decides where a failure
    /// can be propagated to (spec §9.5).
    fallible: bool,
    /// Whether the expression being checked is a whole statement. `or ignore` produces
    /// nothing, so it is legal only here — and an expected type is not the signal, since
    /// `let v = f()` and a bare `f()` both arrive with no expectation.
    stmt_position: bool,
    /// For each `if` or `switch` being checked for its value with no type to go by, the
    /// `none` arms still waiting for one: `if alive { 100 } else { none }` learns that the
    /// `none` is an `i32?` only from its sibling (spec §9.1, 18.53).
    pending_nones: Vec<Vec<(hir::ExprId, Span)>>,
    /// The locals `if let` bound, so a write to one is explained as an `if let`'s, not a
    /// loop's (spec §9.4).
    if_let_bindings: Vec<hir::LocalId>,
    /// The locals whose type is §2.5's default for an untyped literal, `let k = 7` and
    /// `for t in 1..20`, so a use that wants another number can say where to write it
    /// (T-0475).
    literal_typed: HashMap<hir::LocalId, LiteralTyped>,
    /// What an earlier check of this body found for its literal-typed bindings, by the
    /// literal's span: the type the first use that wants one wants, and that use (§2.5,
    /// T-0475). The literal is checked as that type, as if it were written there.
    literal_types: HashMap<(u32, u32), (Ty, Span)>,
    /// Each `let x = r` with no type written, where `r` is a local `&mut` to plain data:
    /// `x`, `r`, and the `let`'s span, for [`Self::warn_saved_references`] (T-0760).
    ref_copies: Vec<(hir::LocalId, hir::LocalId, Span)>,
    /// Uses of a literal-typed binding that want a number type: where, and which.
    literal_wants: Vec<(hir::LocalId, Span, Ty)>,
    /// `t + 1`, arithmetic of literal-typed bindings and literals alone, by its span, with
    /// the bindings it reads: a type wanted of it is wanted of them.
    operand_reads: HashMap<(u32, u32), Vec<hir::LocalId>>,
    /// Inside a constructor's `: Base(…)`, which runs before the constructor has begun,
    /// so there is nothing yet to `return` from (spec §7.3).
    in_base_init: bool,
    /// Inside a parameter's default, which each caller fills in, so `#placement` there
    /// would be the caller's (spec §12.7, §14.6).
    in_param_default: bool,
    self_mutable: bool,
    /// The `self` parameter's local, for expanding unqualified field access.
    self_local: Option<LocalId>,
    /// How many `unsafe` blocks enclose the expression being checked. An `unsafe fn`'s body
    /// starts at zero, like any other (spec §5.2, T-0613).
    unsafe_depth: u32,
    /// Whether the body checked is an `unsafe fn`'s, for the note on what that `unsafe`
    /// means.
    in_unsafe_fn: bool,
    /// Set while checking what is indexed, iterated, or asked for its `.len`/`.ptr` — the
    /// places that reach *into* a sequence rather than take it as a value. An imported C
    /// array member may only be used there, since C++ cannot copy one (spec §15.2).
    reaching_into: bool,
    /// The span of a call's callee while it is checked, when that callee is `x.name`: a name
    /// no field or method has is then a method the type lacks, and is said as one (T-0454).
    method_callee: Option<Span>,
    /// The span of a `for`'s head while it is checked, when that head may be a range with no
    /// end: the one place one counts, until the body leaves (spec §10.4, T-0051).
    endless_head: Option<Span>,
    /// The member an assignment writes, `u.flag` in `u.flag = true`, while its target is
    /// checked: writing a C union's member is safe whatever its type, reading it may not be
    /// (spec §15.2, T-0380).
    writing_member: Option<Span>,
    /// The base of the member access being checked, `u.key` in `u.key.code`: a C union's
    /// member reached into is not read whole, only the part named (T-0380).
    member_base: Option<Span>,
    /// Spans `require_unsafe` has reported. One missing `unsafe` around
    /// `construct(m_data[i], v)` is one mistake, not one per operation inside it.
    unsafe_reported: Vec<Span>,
    /// What `Self` and `self` are in an implementation's method: the type implemented for,
    /// which need not be a struct (`impl Inspect for f32`) — spec §7.6. `self_ty` is then
    /// the struct only when the implementation may see its private members.
    self_full: Option<Ty>,
    /// The type `self` was bound with, for an unqualified field's base.
    self_local_ty: Option<Ty>,
    /// The loops enclosing the expression being checked, innermost last, for `break` and
    /// `continue` and the labels they name (spec §10.2).
    loops: Vec<LoopFrame>,
    next_loop: u32,
    /// In a view struct's constructor, the reference fields its opening statements have yet
    /// to bind, by index and name (spec §6.7). Empty everywhere else.
    unbound: Vec<(usize, String)>,
    /// Set by a generic call's inference for the closure argument it probes next: its result,
    /// where none is written, is the type its body returns (spec §7.8, §8.1). Taken by that
    /// closure, so a closure inside it is not affected.
    closure_ret_from_body: bool,
    /// In a closure whose result comes from its body, the types its `return`s give.
    body_returns: Option<Vec<Ty>>,
    /// What this body does outside `unsafe` that needs the main thread, and why, in
    /// order: held to the function's `#[main_thread]` when it ends (spec §22.5).
    main_thread_needs: Vec<(Span, String)>,
    /// The call of a `parallel` block being checked, by its span: what it needs of the main
    /// thread itself, as opposed to what its arguments need, is the block's error, since it
    /// runs on another thread (spec §22.3). Inside `unsafe` too, which vouches for statics,
    /// never for which thread a function runs on.
    parallel_call: Option<Span>,
    /// What that call needs of the main thread, and why.
    parallel_needs: Vec<(Span, String)>,
    /// The `let`s of the `parallel` block just checked, which the block around it places
    /// after the block's statement (spec §22.3, T-0267).
    parallel_after: Vec<hir::StmtId>,
    /// Set while the statement a `defer` runs at scope exit is checked: a `parallel` block
    /// there binds nothing, since nothing after it could read a result (spec §22.3).
    deferred: bool,
    /// The first node built for each spread of a tuple holding a pack, by the spread's span:
    /// the rest of its elements are `SpreadRest`s of it, so the tuple is taken once (§8.7).
    spread_leads: HashMap<(u32, u32), hir::ExprId>,
    /// The `parallel for` loops enclosing what is being checked, innermost last: what a
    /// pass may touch outside its loop (spec §22.3).
    parallel_loops: Vec<parallel_for::ParallelLoop>,
    /// Each local bound once to a closure, by how many closures it is inside: whether that
    /// closure writes what it captures, which a pass of a `parallel for` using the local
    /// would do on every pass at once (spec §22.7, T-0470).
    closure_locals: HashMap<(usize, LocalId), bool>,
    /// Each closure built, by how many closures it is inside and its node: whether it writes
    /// what it captures.
    closure_writes: HashMap<(usize, hir::ExprId), bool>,
    /// Whether the statement about to be checked is still among the constructor's opening
    /// ones, where `m_map = map` binds a reference field rather than writing through it.
    binding_prefix: bool,
    /// The fields of `self`, under `&self`, whose `&mut` or `[]mut` type reads as `&` or
    /// `[]`: nothing reachable through a `&` is written (spec §5.2, D-0096).
    read_only_fields: Vec<String>,
    /// Field accesses typed `&` where the field is a `&mut`, because they were reached
    /// through a `&`: what the help for writing through one points at.
    read_only_views: HashSet<Span>,
    /// The closures being checked, innermost last (spec §7.8).
    closure_frames: Vec<ClosureFrame>,
    /// The `or { … }` clauses being checked, innermost last: what an `ignore` statement
    /// belongs to, and what a `return` inside one leaves by (spec §9.4, D-0019).
    or_blocks: Vec<OrBlock>,
    /// Set while a place's mutability is asked rather than needed: choosing between a
    /// method's `&self` and `&mut self` overloads writes nothing a closure captured.
    asking_mutability: bool,
    hir: BodyBuilder,
}

/// A view's writable reference, as it reads when reached through a `&`: `&mut T` as `&T`,
/// `[]mut T` as `[]T` (spec §5.2, D-0096). `None` for any other type, which is unchanged.
fn read_only_view(ty: &Ty) -> Option<Ty> {
    match ty {
        Ty::Ref { mutable: true, inner } => Some(Ty::Ref { mutable: false, inner: inner.clone() }),
        Ty::Slice { mutable: true, elem } => Some(Ty::Slice { mutable: false, elem: elem.clone() }),
        _ => None,
    }
}

/// One enclosing loop, while its body is checked.
struct LoopFrame {
    id: u32,
    label: Option<String>,
    /// A `break` or `continue` inside a nested loop names this one, so C++ needs a label.
    breaks: bool,
    continues: bool,
    /// Some `break` leaves this loop, from anywhere in it: a `loop` none leaves never ends
    /// but by `return` (spec §10.2, D-0102).
    left: bool,
    /// A `parallel for`, whose passes nothing may leave but by `continue` (spec §22.3).
    parallel: bool,
}

/// The constructor `t` is default-built through, by its index: one callable with no
/// arguments and visible from `within`'s module and type (spec §6.2, D-0115). `None` when
/// `t` has no constructors and is built from its fields' defaults; for a union; for `Box`,
/// `Rc` and `Weak`, whose default is `null`; and for a C or C++ type, which C++'s own
/// default constructor makes.
fn default_ctor(cx: &Ctx, t: &Ty, within: Option<SymbolId>) -> Option<usize> {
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

/// A local bound to a bare number, `let k = 7` or `for t in 1..20` (§2.5, T-0475): where the
/// number is, and the reads of the local, so a use that wants a number type can type it.
struct LiteralTyped {
    name: String,
    /// `7` or `1..20`, what had nothing beside it to type it.
    origin: Span,
    /// A range's, which takes an integer type only.
    suffix: bool,
    /// Every read of the local, by span: a probe checks an expression twice, so a set.
    reads: HashSet<(u32, u32)>,
    /// A read was reported wanting another type.
    mismatched: bool,
    /// The binding's type: §2.5's default, or what its first use wanted.
    ty: Ty,
    /// The first use that wants a type, where an earlier check found one: the binding has
    /// the type it wanted.
    from_use: Option<Span>,
}

/// An integer literal that nothing typed is an `i32` (spec §2.5), and must fit one, as a
/// literal given any other type must fit it: `let d = 3000000000` wrapped silently (T-0571).
/// Asked once its body is finished, since a later use may still type the literal (T-0475).
fn report_untyped_past_default(cx: &mut Ctx, hir: &crate::build::BodyBuilder) {
    let file = cx.file;
    for (span, v) in hir.untyped_past_default() {
        // A literal another error is about already, a `return 5000000000` where nothing is
        // returned, gets no second one (invariant 6).
        let reported = cx.diags.iter().any(|d| {
            d.primary_span()
                .is_some_and(|(f, s)| f == file && s.start < span.end && span.start < s.end)
        });
        if reported {
            continue;
        }
        let suffixes = if v < 0 { "`i64`" } else { "`i64` or `u64`" };
        cx.error_help(
            codes::LITERAL_OUT_OF_RANGE,
            span,
            format!("`{v}` does not fit in `i32`, the type a number with nothing to type it takes"),
            "outside the range of `i32`".to_owned(),
            format!(
                "give it a type that holds it: a suffix, {suffixes}, or a type on its binding, \
                 `let n: i64 = …` (spec §2.5)"
            ),
        );
    }
}

/// An untyped integer literal, `7` or `-7`, as written: no suffix (§2.5). Its own span.
fn untyped_int(e: &Expr) -> Option<Span> {
    match &e.kind {
        ExprKind::Int(text) if crate::literal_suffix_type(text).is_none() => Some(e.span),
        ExprKind::Unary { op: dz_ast::UnaryOp::Neg, operand } => untyped_int(operand),
        _ => None,
    }
}

/// Whether `t` at its default is built as the literal `T{}`: a struct of the program's or
/// `std`'s with no constructors, and a field whose type is a struct, whose default may
/// build what a placement is wanted for. One of numbers and pointers stays its fields'
/// defaults, which never allocate.
fn default_literal(cx: &Ctx, t: &Ty) -> bool {
    let Ty::Named { sym, .. } = t else { return false };
    let Some(sig) = cx.table.struct_sig(*sym) else { return false };
    if sig.is_union || sig.no_default || !sig.ctors.is_empty() || cx.is_prelude_handle(*sym) {
        return false;
    }
    if cx.ws.module(cx.res.symbol(*sym).module).foreign.is_some() {
        return false;
    }
    sig.fields.iter().any(|f| {
        matches!(&f.ty, Ty::Named { sym, .. } if cx.table.struct_sig(*sym).is_some_and(|s| !s.is_union))
    })
}

impl<'a, 'c> Body<'a, 'c> {
    fn new(
        cx: &'c mut Ctx<'a>,
        self_ty: Option<SymbolId>,
        ret: Ty,
        owner: BodyOwner,
        span: Span,
    ) -> Body<'a, 'c> {
        let file = cx.file;
        let hir = BodyBuilder::new(owner, file, span, ret.clone());
        Body {
            cx,
            scopes: Vec::new(),
            ret,
            self_ty,
            fallible: false,
            stmt_position: false,
            pending_nones: Vec::new(),
            if_let_bindings: Vec::new(),
            literal_typed: HashMap::new(),
            literal_types: HashMap::new(),
            ref_copies: Vec::new(),
            literal_wants: Vec::new(),
            operand_reads: HashMap::new(),
            in_base_init: false,
            in_param_default: false,
            self_mutable: false,
            self_local: None,
            unsafe_depth: 0,
            in_unsafe_fn: false,
            reaching_into: false,
            method_callee: None,
            endless_head: None,
            writing_member: None,
            member_base: None,
            unsafe_reported: Vec::new(),
            self_full: None,
            self_local_ty: None,
            loops: Vec::new(),
            next_loop: 0,
            unbound: Vec::new(),
            closure_ret_from_body: false,
            body_returns: None,
            main_thread_needs: Vec::new(),
            parallel_call: None,
            spread_leads: HashMap::new(),
            parallel_needs: Vec::new(),
            parallel_after: Vec::new(),
            deferred: false,
            parallel_loops: Vec::new(),
            closure_locals: HashMap::new(),
            closure_writes: HashMap::new(),
            binding_prefix: false,
            read_only_fields: Vec::new(),
            read_only_views: HashSet::new(),
            closure_frames: Vec::new(),
            or_blocks: Vec::new(),
            asking_mutability: false,
            hir,
        }
    }

    /// Whether the place `base`, of type `base_ty`, is reached through a `&`, so a view's
    /// `&mut` field in it reads as `&` (spec §5.2). A reference or a slice says so in its
    /// type, which this rule has already made read-only wherever it applied; a value is as
    /// shared as whatever holds it, down to a local, or a field of a `&self`.
    fn reached_through_shared(&mut self, base: &Expr, base_ty: &Ty) -> bool {
        match base_ty {
            Ty::Ref { mutable, .. } | Ty::Slice { mutable, .. } => !mutable,
            // A raw pointer is written through only inside `unsafe`, which vouches for it.
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => false,
            _ => match &base.kind {
                ExprKind::Path(p) if p.segments.len() == 1 => {
                    match self.local(&p.segments[0].name.name) {
                        Some(Local { slot: Slot::SelfField { .. }, mutable, .. }) => !mutable,
                        _ => false,
                    }
                }
                // A field or an element of a value is as shared as the value.
                ExprKind::Field { base: inner, .. } | ExprKind::Index { base: inner, .. } => {
                    let inner_ty = self.expr_quiet(inner);
                    self.reached_through_shared(inner, &inner_ty)
                }
                _ => false,
            },
        }
    }

    /// Spec §5.2: a raw-memory operation is allowed only inside `unsafe`. The compiler
    /// cannot see whether a pointer still points at something, so the programmer says so,
    /// in a place a reader — or `grep` — can find.
    fn require_unsafe(&mut self, span: Span, what: &str) {
        self.require_unsafe_because(
            span,
            what,
            "wrap it in `unsafe { … }` — nothing checks that the memory is still there. \
             To use a pointer safely, turn it into a reference once with `p or …` (spec §5.2)"
                .to_owned(),
        );
    }

    /// A call to an `unsafe fn`. An imported one says why it is unsafe and where to vouch
    /// for it, since the fix is usually one line in a recipe (spec §15.2).
    fn require_unsafe_call(&mut self, span: Span, sig: &FnSig, name: &str) {
        if !sig.is_unsafe {
            return;
        }
        match &sig.foreign_unsafe {
            None => self.require_unsafe(span, &format!("calling `unsafe fn {name}`")),
            Some(ForeignUnsafe::Unvouched { recipe }) => self.require_unsafe_because(
                span,
                &format!("calling `{name}`"),
                format!(
                    "`{name}` takes a pointer, and `[cpp.libs.{recipe}]` does not say which of \
                     the library's functions keep one past the call. Once you know, write \
                     `keeps = […]` in that recipe naming the ones that do, `keeps = []` if \
                     none do; or wrap this call in `unsafe {{ … }}` (spec §15.2)"
                ),
            ),
            Some(ForeignUnsafe::Keeps { recipe }) => self.require_unsafe_because(
                span,
                &format!("calling `{name}`"),
                format!(
                    "`[cpp.libs.{recipe}]` lists `{name}` in `keeps`: it holds a pointer past \
                     the call, and nothing checks that what it points at lives that long. \
                     Wrap the call in `unsafe {{ … }}` (spec §15.2)"
                ),
            ),
        }
    }

    fn require_unsafe_because(&mut self, span: Span, what: &str, help: String) {
        if self.unsafe_depth > 0 {
            return;
        }
        let nested = |a: &Span, b: &Span| a.start <= b.start && b.end <= a.end;
        if self.unsafe_reported.iter().any(|s| nested(s, &span) || nested(&span, s)) {
            return;
        }
        self.unsafe_reported.push(span);
        let mut d =
            dz_diag::Diagnostic::error(codes::UNSAFE_OPERATION, format!("{what} is unsafe"))
                .at(self.cx.file, span, "outside an `unsafe` block")
                .with_help(help);
        // Rust before edition 2024, and Dazzle before T-0613, made the whole body unsafe.
        if self.in_unsafe_fn {
            d = d.with_note(
                "this is inside an `unsafe fn`, whose body is checked like any other: the \
                 `unsafe` on its signature says what callers must uphold, and each unsafe \
                 operation in it is written in an `unsafe { … }` of its own (spec §5.2)",
            );
        }
        self.cx.diags.push(d);
    }

    /// `#placement`: where the value the function makes is placed — a constructor's own, or
    /// a function's result — or the heap where there is no placement (spec §12.7, §14.6). A
    /// `^mut Allocator`, read only in `unsafe`: what is allocated from it must be freed into
    /// it, and nothing checks that. Not a parameter's default, where it would be the
    /// caller's placement, handed to everything the function builds.
    fn placement(&mut self, span: Span) -> Ty {
        if self.in_param_default {
            self.cx.error_help(
                codes::PLACEMENT_DEFAULT,
                span,
                "`#placement` cannot be a parameter's default",
                "each caller would fill in its own placement here",
                "read `#placement` in the body, where it is where this function's own value \
                 goes (spec §14.6)",
            );
        } else if !self.cx.ws.module(self.cx.module).embedded {
            // The allocators are `std`'s own, so a program's container cannot take one
            // (T-0159).
            self.cx.error_help(
                codes::PLACEMENT_OUTSIDE_STD,
                span,
                "`#placement` is the standard library's",
                "an allocator, which only `std`'s containers take",
                "the compiler places a program's values, `std`'s containers among them, so a \
                 container of a program's own holds them, a `List<T>` or a `Box<T>`; one that \
                 wants raw memory takes it from C, importing `malloc` and `free` from \
                 `stdlib.h` with a recipe (spec §14.6, §15.1)",
            );
        } else {
            self.require_unsafe(span, "`#placement`");
        }
        match self.cx.prelude_decl("Allocator", SymbolKind::Trait) {
            Some(a) => Ty::ptr(true, Ty::plain(a)),
            None => Ty::Error,
        }
    }

    /// Register a body that is one expression: a `const` initialiser or a field default.
    fn finish_value(mut self, span: Span, value: Checked) {
        self.settle_main_thread_value();
        let stmt = self.hir.stmt(span, hir::StmtKind::Expr(value.id));
        let root = self.hir.block(span, vec![stmt]);
        self.finish(root);
    }

    /// `t` built at its default, when `t` has constructors: a call of the one that takes no
    /// arguments, as `t()` would be, so it runs, and is placed, as that call is (spec §6.2,
    /// D-0115). `let xs: List<u8>` is `List<u8>()`, and so is a field `items: List<u8>`
    /// left at its default. `None` for a type built from its fields' defaults.
    fn default_built(&mut self, t: &Ty, span: Span) -> Option<Checked> {
        // A type parameter's is built in each instance as its type's is, and placed: what
        // `take` leaves behind stays in the home of what it empties (T-0566).
        if let Ty::Param(_) = t {
            return Some(self.hir.expr(span, t.clone(), hir::ExprKind::Defaults));
        }
        let Ty::Named { sym, args } = t else { return None };
        let Some(index) = default_ctor(self.cx, t, self.self_ty) else {
            // One with no constructors, and a field of a struct's type, is `T{}`: each field
            // at its default, built where the literal is placed (T-0398).
            if !default_literal(self.cx, t) {
                return None;
            }
            let n = self.cx.table.struct_sig(*sym)?.fields.len();
            let kind = hir::ExprKind::StructLit { ty: *sym, fields: vec![None; n] };
            return Some(self.hir.expr(span, t.clone(), kind));
        };
        let sig = self.cx.table.struct_sig(*sym)?.ctors[index].clone();
        let sig = self.cx.instantiate_sig(*sym, args, &sig);
        let name = self.cx.res.symbol(*sym).name.clone();
        let args = self.check_args(&sig, &[], span, &name);
        let callee = hir::Callee::Ctor { owner: *sym, index };
        Some(self.hir.expr(span, t.clone(), hir::ExprKind::Call { callee, args }))
    }

    /// Register the finished body. Called once per body, at the end of checking it. Gives
    /// back the types literal-typed bindings take from their uses, for a check again.
    fn finish(self, root: BlockId) -> Vec<((u32, u32), (Ty, Span))> {
        let retypes = self.literal_retypes();
        let fallible = self.fallible;
        report_untyped_past_default(self.cx, &self.hir);
        let mut body = self.hir.finish(root, fallible);
        warn_saved_references(self.cx, &body, &self.ref_copies);
        // Values move by default: the moves the source no longer spells are written into
        // the tree here, before flow, placement or codegen read it (D-0106).
        crate::moves::insert(&mut body, &self.cx.table);
        crate::lift::lift(&mut body, &self.cx.table);
        self.cx.hir.push(body);
        retypes
    }

    // --- scopes -----------------------------------------------------------

    fn push(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop(&mut self) {
        self.scopes.pop();
    }

    fn bind(&mut self, name: &str, ty: Ty, mutable: bool, kind: LocalKind, span: Span) -> LocalId {
        let id = self.hir.local(name, ty.clone(), mutable, span, kind);
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned(), Local { ty, mutable, slot: Slot::Local(id) });
        }
        id
    }

    /// Bring a field of `self` into scope unqualified (spec §7.3).
    fn bind_self_field(&mut self, name: &str, ty: Ty, mutable: bool, index: usize) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned(), Local { ty, mutable, slot: Slot::SelfField { index } });
        }
    }

    fn local(&self, name: &str) -> Option<&Local> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    /// The field of `self` an assignment's target names, `m_map` or `self.m_map`.
    fn self_field_target(&self, target: &Expr) -> Option<usize> {
        let single = |p: &Path| match &p.segments[..] {
            [seg] if seg.generics.is_empty() => Some(seg.name.name.clone()),
            _ => None,
        };
        match &target.kind {
            ExprKind::Path(p) => match self.local(&single(p)?)?.slot {
                Slot::SelfField { index } => Some(index),
                _ => None,
            },
            ExprKind::Field { base, name, .. } => {
                let ExprKind::Path(p) = &base.kind else { return None };
                let local = self.local(&single(p)?)?;
                match (local.slot, self.self_local) {
                    (Slot::Local(id), Some(me)) if id == me => {
                        self.unbound.iter().find(|(_, n)| *n == name.name).map(|(i, _)| *i)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// `m_map = map` among a view struct's constructor's opening statements binds the
    /// reference field, where any later assignment writes through it (spec §5.2, §6.7).
    /// `None` when `target` is not a reference field still to be bound, which ends the
    /// opening statements.
    fn bind_ref_field(&mut self, target: &Expr, value: &Expr) -> Option<hir::StmtKind> {
        let index = self.self_field_target(target)?;
        let at = self.unbound.iter().position(|(i, _)| *i == index)?;
        let (_, name) = self.unbound.remove(at);
        let t = self.expr_inner(target, None);
        let v = self.expr(value, Some(&t.ty));
        self.expect(&t.ty, &v.ty, value.span);
        // `m_first = &m_items[0]` would refer into the struct itself, which a copy or a
        // move leaves behind.
        if let ExprKind::Ref { expr, .. } = &value.kind {
            let mut root = &**expr;
            while let ExprKind::Field { base, .. } | ExprKind::Index { base, .. } = &root.kind {
                root = base;
            }
            let own = match &root.kind {
                ExprKind::Path(p) if p.segments.len() == 1 => {
                    let n = &p.segments[0].name.name;
                    match self.local(n).map(|l| l.slot) {
                        Some(Slot::SelfField { .. }) => true,
                        Some(Slot::Local(id)) => Some(id) == self.self_local,
                        _ => false,
                    }
                }
                _ => false,
            };
            if own {
                self.cx.error_help(
                    codes::REF_FIELD_UNBOUND,
                    value.span,
                    format!("`{name}` cannot refer into the struct that holds it"),
                    "refers into `self`",
                    "a copy or a move of the struct would leave it referring to the old one; \
                     bind it to something the struct views (spec §6.7)",
                );
            }
        }
        Some(hir::StmtKind::Assign { target: t.id, op: AssignOp::Assign, value: v.id, bind: true })
    }

    /// `Self` means the enclosing type.
    /// Replace `Self` with the type whose body this is.
    ///
    /// Total over the type tree, so `Self` is replaced wherever it sits — `[]Self`,
    /// `Buffer<Self>`, `(Self, i32)`. A generic parameter is *not* substituted here: inside
    /// the body that declares it, `T` is a type in its own right (spec §8.1), and replacing
    /// it is monomorphization's job.
    fn subst(&self, t: &Ty) -> Ty {
        let rc = |x: &Rc<Ty>| Rc::new(self.subst(x));
        match t {
            Ty::SelfTy => match (&self.self_full, self.self_ty) {
                (Some(t), _) => t.clone(),
                (None, Some(s)) => self.cx.self_type_of(s),
                (None, None) => Ty::Error,
            },
            Ty::Ptr { mutable, inner } => Ty::Ptr { mutable: *mutable, inner: rc(inner) },
            Ty::OwnPtr { mutable, inner } => Ty::OwnPtr { mutable: *mutable, inner: rc(inner) },
            Ty::Ref { mutable, inner } => Ty::Ref { mutable: *mutable, inner: rc(inner) },
            Ty::Optional(i) => Ty::Optional(rc(i)),
            Ty::Fallible(i) => Ty::Fallible(rc(i)),
            Ty::Range(i) => Ty::Range(rc(i)),
            Ty::Array { len, elem } => Ty::Array { len: *len, elem: rc(elem) },
            Ty::Slice { mutable, elem } => Ty::Slice { mutable: *mutable, elem: rc(elem) },
            Ty::Tuple(parts) => Ty::Tuple(parts.iter().map(|p| self.subst(p)).collect()),
            Ty::Named { sym, args } => {
                Ty::Named { sym: *sym, args: args.iter().map(|a| self.subst(a)).collect() }
            }
            Ty::Fn { params, ret, kills, main_thread, view } => Ty::Fn {
                params: params.iter().map(|p| self.subst(p)).collect(),
                ret: rc(ret),
                kills: kills.clone(),
                main_thread: *main_thread,
                view: *view,
            },
            Ty::Assoc(p) => self.cx.table.normalize(&Ty::Assoc(Rc::new(ty::Proj {
                on: self.subst(&p.on),
                trait_sym: p.trait_sym,
                trait_args: p.trait_args.iter().map(|a| self.subst(a)).collect(),
                name: p.name.clone(),
            }))),
            other => other.clone(),
        }
    }

    /// A `&Derived` where a `&Base` is wanted, and a `^Derived` where a `^Base` is
    /// (spec §7.3, 18.32).
    ///
    /// Free, because the base's fields come first and the C++ output is real single
    /// inheritance — so the two are the same address. Behind a reference or a pointer
    /// only: a *by-value* `Derived` where a `Base` is wanted would have to drop the
    /// derived half, which is C++'s slicing and is an error here. Not through a slice
    /// either, where the element stride would be the derived type's.
    fn base_convertible(&self, expected: &Ty, actual: &Ty) -> bool {
        let (want_mut, want, have_mut, have) = match (expected, actual) {
            (Ty::Ref { mutable: wm, inner: w }, Ty::Ref { mutable: hm, inner: h })
            | (
                Ty::Ptr { mutable: wm, inner: w },
                Ty::Ptr { mutable: hm, inner: h }
                | Ty::OwnPtr { mutable: hm, inner: h }
                | Ty::Ref { mutable: hm, inner: h },
            ) => (*wm, w, *hm, h),
            _ => return false,
        };
        // Writability follows the ordinary rule: a read-only view never gains the right
        // to write (spec §5.2).
        if want_mut && !have_mut {
            return false;
        }
        match (want.as_ref(), have.as_ref()) {
            // `&Square` where a `&Shape` is wanted: a fat pointer to it, when `Square`
            // implements `Shape` (spec §7.6, §18.6). A trait object is not converted to
            // another trait's, even a supertrait's.
            (Ty::Named { sym, args }, have)
                if self.cx.res.symbol(*sym).kind == SymbolKind::Trait
                    && have.named() != Some(*sym) =>
            {
                let wanted = TraitRef { trait_sym: *sym, args: args.clone(), span: Span::DUMMY };
                !have.is_wildcard()
                    && !have
                        .named()
                        .is_some_and(|h| self.cx.res.symbol(h).kind == SymbolKind::Trait)
                    && self.cx.table.implements(have, &wanted)
            }
            (Ty::Named { sym: base, args: ba }, Ty::Named { sym: derived, args: da }) => {
                self.is_base_of(*base, ba, *derived, da)
            }
            _ => false,
        }
    }

    /// Is `base<ba>` an ancestor of `derived<da>` — the struct, and at those arguments?
    /// `Button : Panel<i32>` is a `Panel<i32>` and not a `Panel<f32>` (spec §7.3, T-0035).
    fn is_base_of(&self, base: SymbolId, ba: &[Ty], derived: SymbolId, da: &[Ty]) -> bool {
        self.cx.table.inherits_from(derived, base)
            && self.cx.table.args_as(derived, da, base).as_slice() == ba
    }

    /// `Rc<Button>` where an `Rc<UiElement>` is wanted, and the same for `Weak` and `Box`:
    /// a handle to a derived struct is a handle to its base, as `&Button` is a `&UiElement`
    /// (spec §14.5, 18.64). The handles keep what they need to drop the value as the type it
    /// was made as, and codegen gives each handle instance a converting constructor.
    fn handle_upcast(&self, expected: &Ty, actual: &Ty) -> bool {
        let (Ty::Named { sym: want, args: wa }, Ty::Named { sym: have, args: ha }) =
            (expected, actual)
        else {
            return false;
        };
        let symbol = self.cx.res.symbol(*want);
        if want != have
            || symbol.module != self.cx.res.prelude
            || !matches!(symbol.name.as_str(), "Rc" | "Weak" | "Box")
        {
            return false;
        }
        match (wa.as_slice(), ha.as_slice()) {
            // A C++ class's base may be anywhere in it, so a handle's pointer to one is not
            // a pointer to the other (T-0018): only a Dazzle struct's base converts.
            ([Ty::Named { sym: base, args: ba }], [Ty::Named { sym: derived, args: da }]) => {
                self.is_base_of(*base, ba, *derived, da)
                    && self.cx.table.with_bases(*derived).contains(base)
            }
            _ => false,
        }
    }

    /// A `Box` is one word, and its drop reaches a derived value's own drop and size through
    /// the vtable, so it converts only to a `Box` of a base with one: a `virtual` method,
    /// its own or a base's (spec §14.5, D-0104). As in C++, where a `unique_ptr<Base>`
    /// deleting a derived value through a base with no virtual destructor is undefined.
    fn refuse_box_upcast_not_virtual(&mut self, expected: &Ty, actual: &Ty, span: Span) {
        let Ty::Named { sym, args } = expected else { return };
        if self.cx.res.symbol(*sym).name != "Box" {
            return;
        }
        let [Ty::Named { sym: base, .. }] = args.as_slice() else { return };
        if self.cx.table.struct_sig(*base).is_some_and(|s| s.polymorphic) {
            return;
        }
        let e = self.cx.name_of(expected);
        let a = self.cx.name_of(actual);
        let b = self.cx.name_of(&args[0]);
        self.cx.error_help(
            codes::BOX_UPCAST_NOT_VIRTUAL,
            span,
            format!("a `{a}` cannot be used as a `{e}`: `{b}` has no `virtual` method"),
            format!("dropping this through a `{e}` would drop and free only a `{b}`"),
            format!(
                "a `Box` reaches what it holds through the vtable, so give `{b}` a `virtual` \
                 method, or keep the `{a}`; an `Rc<{b}>` converts without one (spec §14.5)"
            ),
        );
    }

    /// A trait object needs its implementation's vtable, and only a non-generic
    /// implementation has one yet: `impl<T> Shape for Box<T>` would need one per instance.
    fn refuse_generic_impl_object(&mut self, expected: &Ty, actual: &Ty, span: Span) {
        let (Some(want), Some(have)) = (pointee(expected), pointee(actual)) else { return };
        let Ty::Named { sym, args } = want else { return };
        if self.cx.res.symbol(*sym).kind != SymbolKind::Trait {
            return;
        }
        let r = TraitRef { trait_sym: *sym, args: args.clone(), span: Span::DUMMY };
        let Some((idx, _)) = self.cx.table.impl_of(&r, have) else { return };
        if self.cx.table.impls()[idx].generics.is_empty() {
            return;
        }
        self.cx.error_help(
            codes::CODEGEN_UNSUPPORTED,
            span,
            "a trait object of a type whose implementation is generic is not supported yet",
            "implemented by a generic `impl`",
            "owed by M12 — pass a type with a non-generic `impl`, or use a generic parameter \
             bounded by the trait (spec §7.6)",
        );
    }

    /// Would a by-value `actual` fit `expected` if slicing were allowed? Used only to tell
    /// someone who wrote one what to write instead.
    fn would_slice(&self, expected: &Ty, actual: &Ty) -> bool {
        match (expected, actual) {
            (Ty::Named { sym: base, args: ba }, Ty::Named { sym: derived, args: da }) => {
                self.is_base_of(*base, ba, *derived, da)
            }
            _ => false,
        }
    }

    fn expect(&mut self, expected: &Ty, actual: &Ty, span: Span) {
        let expected = self.subst(expected);
        let actual = self.subst(actual);
        self.want_literal_type(span, &expected);
        if assignable(&expected, &actual) {
            return;
        }
        if self.base_convertible(&expected, &actual) {
            self.refuse_generic_impl_object(&expected, &actual, span);
            return;
        }
        if self.handle_upcast(&expected, &actual) {
            self.refuse_box_upcast_not_virtual(&expected, &actual, span);
            return;
        }
        // A whole `Derived` where a `Base` is wanted: C++ would silently drop the derived
        // half, which is the one thing 18.32 rules out.
        if self.would_slice(&expected, &actual) {
            let e = self.cx.name_of(&expected);
            let a = self.cx.name_of(&actual);
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                span,
                format!("expected `{e}`, found `{a}`"),
                format!("a whole `{a}`, which is bigger than a `{e}`"),
                format!(
                    "a `{a}` is a `{e}` only behind a reference or a pointer — write \
                     `&…` or `^…`. Copying one into a `{e}` would drop everything `{a}` \
                     adds, which Dazzle does not do silently (spec §7.3)"
                ),
            );
            return;
        }
        // Text for C ends in a zero byte, which a `&str` need not (spec §5.3, §15).
        if matches!(expected, Ty::CStr | Ty::RawCStr) && matches!(actual, Ty::Str | Ty::ConstStr) {
            let wanted = self.cx.name_of(&expected);
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                span,
                format!("expected `{wanted}`, found `&str`"),
                "this text need not end in a zero byte",
                "C reads text up to a zero byte, which a `&str` may not have. Keep the text in a \
                 `String` and pass `s.as_cstr()`; a literal may be passed as it is (spec §5.3)",
            );
            return;
        }
        // Text that may die where text that cannot is wanted (spec §5.3).
        if expected == Ty::ConstStr && actual == Ty::Str {
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                span,
                "expected `const &str`, found `&str`",
                "this text may point into memory that dies",
                "a `const &str` is text in static storage, a literal or a constant's, and nothing \
                 ever kills it; a `str` may view a `String`, so it cannot become one. Keep the \
                 text as a `String`, or make the field or result a `str` (spec §5.3)",
            );
            return;
        }
        // A `view fn` where a plain function is wanted (spec §7.8).
        if let (Ty::Fn { view: false, .. }, Ty::Fn { view: true, .. }) = (&expected, &actual) {
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                span,
                format!(
                    "expected `{}`, found `{}`",
                    self.cx.name_of(&expected),
                    self.cx.name_of(&actual)
                ),
                "this may be a closure",
                "a `view fn` may hold a closure, which views the locals it captured, so it \
                 is no plain function: make the parameter, field or local a `view fn` too, \
                 or pass a named function (spec §7.8)",
            );
            return;
        }
        // A value of a function type that cannot fail, where one that may is wanted (spec
        // §8.1): the function, named here, would fit.
        if let (Ty::Fn { ret: want, .. }, Ty::Fn { ret: got, .. }) = (&expected, &actual) {
            if matches!(**want, Ty::Fallible(_)) && !matches!(**got, Ty::Fallible(_)) {
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    span,
                    format!(
                        "expected `{}`, found `{}`",
                        self.cx.name_of(&expected),
                        self.cx.name_of(&actual)
                    ),
                    "a function value that cannot fail",
                    "a function that cannot fail fits a `!->` function type where the function \
                     itself is named, which gives it a stand-in returning its value as a \
                     success; a value already of a plain function type has none: name the \
                     function here, or make the local or parameter `!->` too (spec §8.1)",
                );
                return;
            }
        }
        // A function that runs on the main thread only, where any thread may call it
        // (spec §22.5), a C callback's `(fn(…))?` among them (D-0151).
        let callback = match &expected {
            Ty::Optional(inner) if matches!(**inner, Ty::Fn { .. }) => Some((**inner).clone()),
            _ => None,
        };
        if let (
            Ty::Fn { params, ret, kills, main_thread: MainThread(false), .. },
            Ty::Fn { main_thread: MainThread(true), .. },
        ) = (callback.as_ref().unwrap_or(&expected), &actual)
        {
            let on_main = Ty::Fn {
                params: params.clone(),
                ret: ret.clone(),
                kills: kills.clone(),
                main_thread: MainThread(true),
                // Probes ask one thing each: whether a function or a closure fits is not it.
                view: true,
            };
            if assignable(&on_main, &actual) {
                let help = if callback.is_some() {
                    "a C callback may be called on any thread the library runs, so a function \
                     that touches a plain static or C that needs the main thread cannot be one; \
                     hand it a function that runs anywhere, or, if the library calls it back \
                     only on the thread that called the library, name the function that takes \
                     it or the field that holds it in the recipe's `same_thread` (spec §15.1, \
                     §22.5)"
                } else {
                    "a function type without `#[main_thread]` may be called on any thread, so a \
                     function that touches a plain static or C that needs the main thread cannot \
                     be one; write the type `#[main_thread] fn(…)`, or store a function that runs \
                     anywhere (spec §22.5)"
                };
                self.cx.error_help(
                    codes::MAIN_THREAD_FN_VALUE,
                    span,
                    "this function runs on the main thread only, and the function type does not say so",
                    "a `#[main_thread]` function",
                    help,
                );
                return;
            }
        }
        // A function that would fit but for what it lends (spec §22.12). Asked first, since
        // the probe below stands for any clauses at all, and no such type allows a `lends`.
        if let (
            Ty::Fn { kills: wider, .. },
            Ty::Fn { params, ret, kills: narrow, main_thread, .. },
        ) = (&expected, &actual)
        {
            let mut unlent = narrow.clone();
            if let FnKills::Known { lends, .. } = &mut unlent {
                *lends = Rc::from([]);
            }
            let rest = Ty::Fn {
                params: params.clone(),
                ret: ret.clone(),
                kills: unlent,
                main_thread: *main_thread,
                view: false,
            };
            if !narrow.lends_within(wider) && assignable(&expected, &rest) {
                let listed = |k: &FnKills| match k {
                    FnKills::Known { lends, .. } if !lends.is_empty() => lends
                        .iter()
                        .map(|p| format!("`{}`", dz_ast::dump::tie_path_str(p)))
                        .collect::<Vec<_>>()
                        .join(", "),
                    _ => "nothing".to_owned(),
                };
                let (may, allowed) = (listed(narrow), listed(wider));
                self.cx.error_help(
                    codes::LENDING_FN_AS_VALUE,
                    span,
                    format!("this function lends {may}, and the function type allows {allowed}"),
                    "lends more than the type allows",
                    "a call through a function type puts what it gives on the heap, and keeps \
                     its arguments apart, by the type's `lends`: name the parameter there, \
                     `fn(w: &mut World) kills w lends w`, or store a function that lends no \
                     more (spec §22.12)",
                );
                return;
            }
        }
        // A function that would fit but for its clauses (spec §6.7): what it kills, or
        // where its result points.
        if let (Ty::Fn { params, ret, kills: wider, .. }, Ty::Fn { kills: narrow, .. }) =
            (&expected, &actual)
        {
            let any = Ty::Fn {
                params: params.clone(),
                ret: ret.clone(),
                kills: FnKills::Unknown,
                main_thread: MainThread(true),
                view: true,
            };
            let listed = |paths: &[dz_ast::TiePath]| {
                paths
                    .iter()
                    .map(|p| format!("`{}`", dz_ast::dump::tie_path_str(p)))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            // Where its owned result lives, and what it sends (D-0097, T-0202).
            if assignable(&any, &actual) && !narrow.homes_within(wider) {
                let homes = |k: &FnKills| match k {
                    FnKills::Known { homes, .. } if !homes.is_empty() => {
                        format!("in {}", listed(homes))
                    }
                    _ => "built where its caller keeps it".to_owned(),
                };
                let (may, allowed) = (homes(narrow), homes(wider));
                self.cx.error_help(
                    codes::FN_RESULT_TOO_WIDE,
                    span,
                    format!(
                        "this function's result is {may}, and the function type's is {allowed}"
                    ),
                    "its result lives where the type does not say",
                    "a call through a function type keeps the result where the type's `in` says, \
                     so a result left in an input's home needs the type to say so, `fn(xs: &mut \
                     List<String>) -> String in xs@home`, or store a function whose result is \
                     built for its caller (spec §6.7)",
                );
                return;
            }
            if assignable(&any, &actual) && !narrow.sends_within(wider) {
                let sends = |k: &FnKills| match k {
                    FnKills::Known { sends, .. } if !sends.is_empty() => sends
                        .iter()
                        .map(|s| {
                            format!(
                                "`{} to {}`",
                                dz_ast::dump::tie_path_str(&s.what),
                                dz_ast::dump::tie_path_str(&s.to)
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", "),
                    _ => "nothing".to_owned(),
                };
                let (may, allowed) = (sends(narrow), sends(wider));
                self.cx.error_help(
                    codes::FN_SENDS_TOO_MUCH,
                    span,
                    format!("this function sends {may}, and the function type allows {allowed}"),
                    "sends more than the type allows",
                    "a function type's `sends` is the most a function stored in it may hand from \
                     one input to another, and a call through it places its arguments by that: \
                     name it in the type, `fn(xs: &mut List<String>, s: String) kills xs@items \
                     sends s to xs`, or store a function that sends no more (spec §6.7)",
                );
                return;
            }
            if assignable(&any, &actual) && !narrow.results_within(wider, params) {
                let shown = |k: &FnKills| match k {
                    FnKills::Known { results, .. } if !results.is_empty() => {
                        let paths: Vec<String> =
                            results.iter().map(dz_ast::dump::tie_path_str).collect();
                        match paths.len() {
                            1 => format!("`{}`", paths[0]),
                            _ => format!("any of `{}`", paths.join("`, `")),
                        }
                    }
                    _ => "its one view input".to_owned(),
                };
                let (may, allowed) = (shown(narrow), shown(wider));
                self.cx.error_help(
                    codes::FN_RESULT_TOO_WIDE,
                    span,
                    format!(
                        "this function's result may point into {may}, and the function type's \
                         into {allowed}"
                    ),
                    "its result may point where the type does not allow",
                    "a function type's `in` is everything the result of a function stored in it \
                     may point into, and every call through it relies on that: widen the type, \
                     `fn(a: &T, b: &T) -> &T in (a, b)`, or store a function whose result points \
                     into no more (spec §6.7)",
                );
                return;
            }
            if assignable(&any, &actual) {
                let shown = |k: &FnKills| match k {
                    FnKills::Known { paths, .. } if paths.is_empty() => "nothing".to_owned(),
                    FnKills::Known { paths, .. } => paths
                        .iter()
                        .map(|p| format!("`{}`", dz_ast::dump::tie_path_str(p)))
                        .collect::<Vec<_>>()
                        .join(", "),
                    FnKills::Unknown => "whatever its `&mut` arguments reach".to_owned(),
                };
                let (may, allowed) = (shown(narrow), shown(wider));
                self.cx.error_help(
                    codes::FN_KILLS_TOO_MUCH,
                    span,
                    format!("this function kills {may}, and the function type allows {allowed}"),
                    "kills more than the type allows",
                    "a function type's `kills` clause is the most a function stored in it may \
                     kill, and every call through it relies on that: name the kill in the \
                     type, `fn(xs: &mut List<i32>) kills xs@items`, or store a function that \
                     kills no more (spec §6.7)",
                );
                return;
            }
        }
        let e = self.cx.name_of(&expected);
        let a = self.cx.name_of(&actual);
        // A fallible call that reached a value position was never consumed (spec §9.7).
        if let Ty::Fallible(_) = &actual {
            self.cx.error_help(
                codes::UNUSED_RESULT,
                span,
                "fallible call not consumed",
                "this may fail, and the failure would be discarded",
                "add an `or` clause here: `f() or return`, or `f() or <fallback>` \
                 (spec §9.7)",
            );
            return;
        }
        // `^T` → `&T` is the one conversion that can fail, so it is written out (§5.2).
        if let (
            Ty::Ref { inner: want, .. },
            Ty::Ptr { inner: got, .. } | Ty::OwnPtr { inner: got, .. },
        ) = (&expected, &actual)
        {
            if assignable(want, got) {
                self.cx.error_help(
                    codes::POINTER_NEEDS_CHECK,
                    span,
                    format!("expected `{e}`, found `{a}`"),
                    "a pointer may be null; a reference may not",
                    "check it once where it enters scope: `let x = p or return`, or \
                     `or unreachable` if it provably cannot be null (spec §5.2)",
                );
                return;
            }
        }
        // A lookup's result where its old `^T` is written, or the other way: `(&T)?` is the
        // reference or nothing, `^T` C's pointer (T-0323).
        let opt_ref_of = |o: &Ty, p: &Ty| match (o, p) {
            (Ty::Optional(r), Ty::Ptr { inner, .. }) => {
                matches!(&**r, Ty::Ref { inner: i, .. } if assignable(i, inner) || assignable(inner, i))
            }
            _ => false,
        };
        if opt_ref_of(&actual, &expected) || opt_ref_of(&expected, &actual) {
            let (written, wanted) = if opt_ref_of(&actual, &expected) {
                (e.clone(), a.clone())
            } else {
                (a.clone(), e.clone())
            };
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                span,
                format!("expected `{e}`, found `{a}`"),
                format!("this is `{a}`"),
                format!(
                    "a lookup gives a reference or nothing, `{wanted}`, which is not C's pointer \
                     `{written}`: write `{wanted}` where `{written}` is written, and `none` where \
                     `null` is (spec §5.6, T-0323)"
                ),
            );
            return;
        }
        // The value itself where a reference to it is wanted: `look(self)` in a `&mut self`
        // method, for a `world: &mut World` (T-0308). A reference is never taken silently.
        if let Ty::Ref { inner, mutable } = &expected {
            if !matches!(actual, Ty::Ref { .. }) && assignable(inner, &actual) {
                let amp = if *mutable { "&mut " } else { "&" };
                // Named in the help, and offered as an edit, only where it is a place: `&`
                // before `a + b` would bind to `a`.
                let place = self.cx.map.try_get(self.cx.file).and_then(|f| {
                    let text = f.text().get(span.start as usize..span.end as usize)?;
                    let named = |part: &str| {
                        part.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
                            && part.chars().all(|c| c.is_alphanumeric() || c == '_')
                    };
                    text.split('.').all(named).then(|| text.to_owned())
                });
                let shown = place.as_deref().unwrap_or("…");
                let help = if place.as_deref() == Some("self") {
                    format!(
                        "in a method `self` is the value, whether the receiver is written \
                         `&self`, `&mut self` or `self`: pass a reference to it, `{amp}self` \
                         (spec §7.3)"
                    )
                } else if place.is_some() {
                    format!(
                        "a reference is written where it is made, never taken silently: \
                         `{amp}{shown}` (spec §5.2)"
                    )
                } else {
                    format!(
                        "a reference is written where it is made, never taken silently: \
                         write `{}` before this (spec §5.2)",
                        amp.trim_end()
                    )
                };
                let mut d =
                    Diagnostic::error(codes::TYPE_MISMATCH, format!("expected `{e}`, found `{a}`"))
                        .at(self.cx.file, span, format!("this is `{a}`"))
                        .with_help(help);
                // Offered, not applied by `dz fix`: where the value is a local being
                // returned, a reference to it is the wrong answer.
                if place.is_some() {
                    let at = Span { start: span.start, end: span.start };
                    let edit = dz_diag::Edit { file: self.cx.file, span: at, text: amp.to_owned() };
                    d = d.with_suggestion(format!("write `{amp}{shown}`"), vec![edit]);
                }
                self.cx.diags.push(d);
                return;
            }
        }
        // `SDL_PushEvent`'s `u32` given `sdl::SDL_EventType::SDL_QUIT` (T-0413).
        let d = Diagnostic::error(codes::TYPE_MISMATCH, format!("expected `{e}`, found `{a}`")).at(
            self.cx.file,
            span,
            format!("this is `{a}`"),
        );
        let (d, said) = self.with_c_enumerator_constant(d, (span, &actual, &expected));
        if said {
            self.cx.diags.push(d);
            return;
        }
        // `names.get("k")` on a `HashMap<String, V>`: Rust's `get(&str)` through `Borrow`
        // (T-0059). The text is looked up as it is, with no `String` built.
        let string = self.cx.prelude_decl("String", SymbolKind::Struct);
        let wants_string = matches!(&expected, Ty::Ref { inner, .. }
            if matches!(&**inner, Ty::Named { sym, .. } if Some(*sym) == string));
        if wants_string && matches!(actual, Ty::Str | Ty::ConstStr) {
            self.cx.diags.push(d.with_help(
                "a `&str` is not a `&String`: a `HashMap<String, V>` or a `HashSet<String>` is \
                 looked up by text with `get_str`, `get_mut_str`, `contains_str` and \
                 `remove_str`, and `String(text)` makes a `String` where one is wanted (spec \
                 §14.4)",
            ));
            return;
        }
        // `take(t)` wanting a `u64`, where `t` is `i32` only because `1..20` had nothing to
        // type it: the type belongs at the literal, not a cast at each use (T-0475).
        if expected.is_numeric() && actual.is_numeric() {
            if let Some(d) = self.literal_typed_mismatch(&expected, &actual, span) {
                self.cx.diags.push(d);
                return;
            }
        }
        // A numeric mismatch is almost always someone expecting an implicit widening.
        if expected.is_numeric() && actual.is_numeric() {
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                span,
                format!("expected `{e}`, found `{a}`"),
                format!("this is `{a}`"),
                format!(
                    "Dazzle has no implicit numeric conversions, not even widening \
                     (spec §5.1) — write `... as {e}`"
                ),
            );
        } else if let Some(help) = self.implicit_as_help(&expected, &actual) {
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                span,
                format!("expected `{e}`, found `{a}`"),
                format!("this is `{a}`"),
                help,
            );
        } else {
            self.cx.error(
                codes::TYPE_MISMATCH,
                span,
                format!("expected `{e}`, found `{a}`"),
                format!("this is `{a}`"),
            );
        }
    }

    /// Why a type that converts to `expected` did not convert here (spec §7.2): this is not
    /// an argument, its conversion is only ever written, or reaching `expected` would take
    /// two of them. What to write instead is the `as` (spec §10.6).
    fn implicit_as_help(&self, expected: &Ty, actual: &Ty) -> Option<String> {
        let tsym = self.cx.prelude_trait("ImplicitAs")?;
        let written = self.cx.prelude_trait("As")?;
        let source = match actual {
            Ty::Ref { inner, .. } => (**inner).clone(),
            t => t.clone(),
        };
        let to = |t: &Ty| TraitRef { trait_sym: tsym, args: vec![t.clone()], span: Span::DUMMY };
        let (e, a) = (self.cx.name_of(expected), self.cx.name_of(&source));
        if self.cx.table.implements(&source, &to(expected)) {
            return Some(format!(
                "`{a}` converts to `{e}` on its own only where it is passed as an argument, \
                 so that what the conversion borrows is not kept past the call (spec §7.2); \
                 here, write the conversion: `... as {e}` (spec §10.6)"
            ));
        }
        let only_written = TraitRef { trait_sym: written, ..to(expected) };
        if self.cx.table.implements(&source, &only_written) {
            return Some(format!(
                "`{a}` converts to `{e}` only where `as` says so: write `... as {e}` (spec §10.6)"
            ));
        }
        let via = self
            .cx
            .table
            .traits_of(&source)
            .into_iter()
            .filter(|r| r.trait_sym == tsym)
            .filter_map(|r| r.args.first().cloned())
            .find(|mid| self.cx.table.implements(mid, &to(expected)))?;
        let m = self.cx.name_of(&via);
        Some(format!(
            "`{a}` converts to `{m}` and `{m}` to `{e}`, but an argument is converted once at \
             most (spec §7.2); write the first conversion: `... as {m}`"
        ))
    }

    // --- the main thread (spec §22.5) ---------------------------------------

    /// Something this body does outside `unsafe` that only the main thread may do: touch a
    /// plain static, or call a `#[main_thread]` function or C that is not thread-safe.
    fn needs_main_thread(&mut self, span: Span, why: String) {
        self.needs_main_thread_as(span, why, false);
    }

    /// [`Self::needs_main_thread`], `call` saying whether it is a call: inside `unsafe`, a
    /// static is vouched for, but which thread a function runs on never is.
    fn needs_main_thread_as(&mut self, span: Span, why: String, call: bool) {
        // A pass of a `parallel for` runs on a thread of its own (spec §22.3).
        if !self.parallel_loops.is_empty() && (call || self.unsafe_depth == 0) {
            let already = self.cx.diags.iter().any(|d| {
                d.code == Some(codes::PARALLEL_MAIN_THREAD)
                    && d.labels.iter().any(|l| l.span == span)
            });
            if !already {
                self.cx.error_help(
                    codes::PARALLEL_MAIN_THREAD,
                    span,
                    "a pass of `parallel for` runs on another thread, and this needs the main \
                     thread",
                    why,
                    "the passes run on several threads at once, so none may touch a plain static \
                     or call C that needs the main thread; do it before or after the loop (spec \
                     §22.3, §22.5)",
                );
            }
            return;
        }
        if self.parallel_call == Some(span) {
            if !self.parallel_needs.iter().any(|(s, _)| *s == span) {
                self.parallel_needs.push((span, why));
            }
            return;
        }
        // A place may be checked more than once, as a receiver and then as a place; it is
        // one use. A call counts inside `unsafe` too (T-0707).
        if (call || self.unsafe_depth == 0)
            && !self.main_thread_needs.iter().any(|(s, _)| *s == span)
        {
            self.main_thread_needs.push((span, why));
        }
    }

    /// A call to `name`, whose signature is `sig`, from this body.
    fn note_main_thread_call(&mut self, span: Span, sig: &FnSig, name: &str) {
        if !sig.main_thread {
            return;
        }
        let why = if sig.kills_unknown {
            format!("calls `{name}`, from C or C++ its recipe does not mark `thread_safe`")
        } else {
            format!("calls `{name}`, which runs on the main thread only")
        };
        self.needs_main_thread_as(span, why, true);
    }

    /// A value made here, or taken by value, that runs a `#[main_thread]` drop when it
    /// dies: wherever it is made or kept, it must die on the main thread (spec §22.5).
    fn note_main_thread_value(&mut self, span: Span, ty: &Ty) {
        // A default builds part of a value whose type holds it, and that value is noted
        // wherever it is built.
        if matches!(
            self.hir.owner(),
            BodyOwner::FieldDefault { .. } | BodyOwner::PayloadDefault { .. }
        ) {
            return;
        }
        if self.cx.table.dies_on_main_thread(ty) {
            let n = self.cx.name_of(ty);
            self.needs_main_thread(
                span,
                format!("holds a `{n}`, whose drop runs on the main thread only"),
            );
        }
    }

    /// A static named in this body. One every thread has its own, or one whose type
    /// synchronises, needs nothing; any other is the main thread's (spec §7.7, §22.5).
    fn note_static(&mut self, span: Span, sym: SymbolId, ty: &Ty) {
        if self.cx.table.is_thread_local(sym) || self.cx.table.synchronises(ty) {
            return;
        }
        let name = self.cx.res.symbol(sym).name.clone();
        self.needs_main_thread(span, format!("touches the static `{name}`"));
    }

    /// What `#[main_thread]` may be on this body's function: `Some(false)` when it
    /// implements a trait method or overrides a `virtual` one that does not say it, since a
    /// call through the trait or the base may run anywhere; `None` when it is the function's
    /// own to say.
    fn main_thread_ceiling(&self, sig: &FnSig) -> Option<(bool, String)> {
        match self.hir.owner() {
            BodyOwner::Copy(_) => Some((false, "`Clone::clone`".to_owned())),
            BodyOwner::ImplMethod { imp, name } => {
                let imp = self.cx.table.impls().get(*imp as usize)?;
                let theirs = self.cx.table.trait_method(&imp.trait_ref, &imp.self_ty, name)?;
                let t = self.cx.res.symbol(imp.trait_ref.trait_sym).name.clone();
                Some((theirs.main_thread, format!("`{t}::{name}`")))
            }
            BodyOwner::Method { owner, name } if sig.dispatch == Dispatch::Override => {
                let name = name.split('#').next().unwrap_or(name);
                self.cx.table.with_bases(*owner).into_iter().skip(1).find_map(|b| {
                    let bsig = self.cx.table.struct_sig(b)?;
                    let key = bsig.overloads.get(name)?.first()?;
                    let theirs = bsig.methods.get(key)?;
                    let base = self.cx.res.symbol(b).name.clone();
                    Some((theirs.main_thread, format!("`{base}::{name}`")))
                })
            }
            _ => None,
        }
    }

    /// Hold a function's `#[main_thread]` to its body, as a `kills` clause is held (spec
    /// §22.5): a body that needs the main thread says so, and one that says so needs it.
    fn settle_main_thread(&mut self, f: &FnDecl, sig: &FnSig) {
        // An `extern fn` is `std`'s, whose native code vouches for itself; a function with
        // no body promises only what its signature says.
        if f.body.is_none() || f.is_extern {
            return;
        }
        let needs = std::mem::take(&mut self.main_thread_needs);
        let ceiling = self.main_thread_ceiling(sig);
        let name = f.name.name.clone();
        let file = self.cx.file;
        if let Some((span, why)) = needs.first().cloned() {
            if sig.entry_point {
                return;
            }
            match ceiling {
                Some((false, theirs)) => {
                    self.cx.diags.push(
                        Diagnostic::error(
                            codes::MAIN_THREAD_NOT_IN_TRAIT,
                            format!("`{name}` runs on the main thread only, and {theirs} may run on any"),
                        )
                        .at(file, span, why)
                        .with_help(format!(
                            "a call through {theirs} may run on any thread, so what implements it \
                             may not need the main thread: reach the static through a `Mutex` or \
                             an atomic, or mark {theirs} `#[main_thread]` (spec §22.5)"
                        )),
                    );
                }
                _ if sig.main_thread => {}
                _ => {
                    let mut d = Diagnostic::error(
                        codes::MAIN_THREAD_NOT_DECLARED,
                        format!("`{name}` runs on the main thread only, and does not say so"),
                    )
                    .at(file, span, why)
                    .with_help(
                        "a function that touches a plain static, or calls one that does or C \
                         that needs the main thread, is written `#[main_thread]`, so no other \
                         thread ever runs it; or reach the static through a `Mutex` or an \
                         atomic (spec §22.5)",
                    );
                    if needs.len() > 1 {
                        d = d.with_note(format!(
                            "and {} more place{} in the body",
                            needs.len() - 1,
                            if needs.len() == 2 { "" } else { "s" }
                        ));
                    }
                    if let Some(edit) = self.main_thread_insertion(f) {
                        d = d.with_fix("add `#[main_thread]`", vec![edit]);
                    }
                    self.cx.diags.push(d);
                }
            }
            return;
        }
        let Some(written) = sig.main_thread_span else { return };
        // A `virtual` method and a trait's default body speak for what replaces them, which
        // may need the main thread where they do not.
        let speaks_for_others = f.dispatch == Dispatch::Virtual
            || matches!(self.hir.owner(), BodyOwner::Method { owner, .. }
                if self.cx.res.symbol(*owner).kind == SymbolKind::Trait);
        if speaks_for_others {
            return;
        }
        let why = if sig.entry_point {
            "an entry point is on the main thread already"
        } else {
            "nothing in the body needs the main thread"
        };
        let mut d = Diagnostic::error(
            codes::MAIN_THREAD_UNNEEDED,
            format!("`{name}` is `#[main_thread]`, and nothing in it needs to be"),
        )
        .at(file, written, why)
        .with_help(
            "`#[main_thread]` keeps a function off every other thread, so it is written only \
             where the body touches a plain static or calls what does (spec §22.5)",
        );
        // The mark is often written to pass the function where a `#[main_thread] fn` is
        // wanted, read as a promise the value must make; it is a permission (T-0411). Said
        // always: whether the function is used as a value is known only once every body is.
        if !sig.entry_point {
            d = d.with_note(format!(
                "any function fits a `#[main_thread] fn` type, so the mark is not needed to \
                 pass `{name}` where one is wanted (spec §22.5)"
            ));
        }
        if let Some(edit) = self.main_thread_removal(written) {
            d = d.with_fix("remove `#[main_thread]`", vec![edit]);
        }
        self.cx.diags.push(d);
    }

    /// A field's or a payload's default runs wherever its struct is built, on any thread, so
    /// it may need nothing of the main thread (spec §22.5).
    fn settle_main_thread_value(&mut self) {
        let needs = std::mem::take(&mut self.main_thread_needs);
        let Some((span, why)) = needs.into_iter().next() else { return };
        if !matches!(
            self.hir.owner(),
            BodyOwner::FieldDefault { .. } | BodyOwner::PayloadDefault { .. }
        ) {
            return;
        }
        self.cx.error_help(
            codes::MAIN_THREAD_NOT_DECLARED,
            span,
            "a default runs wherever its value is built, and this one needs the main thread",
            why,
            "a default runs on whichever thread builds the value, so it may not touch a plain \
             static or call what does; set the field in a constructor or a function marked \
             `#[main_thread]` instead (spec §22.5)",
        );
    }

    /// `#[main_thread]` written on its own line above `f`, indented as `f` is.
    fn main_thread_insertion(&self, f: &FnDecl) -> Option<dz_diag::Edit> {
        let text = self.cx.map.try_get(self.cx.file)?.text();
        // A function a macro wrote has its tokens at the invocation (§12): no edit here can
        // reach its declaration.
        let name = f.name.span;
        if text.get(name.start as usize..name.end as usize) != Some(f.name.name.as_str()) {
            return None;
        }
        let at = f.span.start as usize;
        let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let indent: String =
            text[line_start..at].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let first = line_start + indent.len();
        Some(dz_diag::Edit {
            file: self.cx.file,
            span: Span::new(first, first),
            text: format!("#[main_thread]\n{indent}"),
        })
    }

    /// `sdl::SDL_EventType::SDL_QUIT` written at `span` where an integer is wanted or
    /// compared: the untyped constant the header's unscoped enumerator also is,
    /// `sdl::SDL_QUIT`, which an integer takes as it is (spec §15.2, T-0413). `None` unless
    /// `ty` is an imported enum, `other` an integer, the text a path to one of its variants,
    /// and the header has that constant beside the enum.
    fn c_enumerator_constant(&self, span: Span, ty: &Ty, other: &Ty) -> Option<String> {
        let (Ty::Named { sym, .. }, Ty::Int(_)) = (ty, other) else { return None };
        let res = self.cx.res;
        let enum_sym = res.symbol(*sym);
        if enum_sym.kind != SymbolKind::Enum || res.cpp_path(*sym).is_none() {
            return None;
        }
        let file = self.cx.map.try_get(self.cx.file)?;
        let text = file.text().get(span.start as usize..span.end as usize)?;
        let segments: Vec<&str> = text.split("::").collect();
        let named = |s: &&str| {
            s.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
                && s.chars().all(|c| c.is_alphanumeric() || c == '_')
        };
        let [head @ .., _, variant] = segments.as_slice() else { return None };
        if !segments.iter().all(named) || enum_sym.member(variant).is_none() {
            return None;
        }
        let constant = res.lookup(enum_sym.module, variant)?;
        if res.symbol(constant).kind != SymbolKind::Const {
            return None;
        }
        Some(head.iter().chain([variant]).copied().collect::<Vec<_>>().join("::"))
    }

    /// [`Self::c_enumerator_constant`] said on `d` as a help and the edit that writes it;
    /// `d` as it was when there is none.
    fn with_c_enumerator_constant(
        &self,
        d: Diagnostic,
        at: (Span, &Ty, &Ty),
    ) -> (Diagnostic, bool) {
        let (span, ty, other) = at;
        let Some(constant) = self.c_enumerator_constant(span, ty, other) else { return (d, false) };
        let wanted = self.cx.name_of(other);
        let edit = dz_diag::Edit { file: self.cx.file, span, text: constant.clone() };
        let d = d
            .with_help(format!(
                "a C enum's enumerator is also an untyped integer constant, `{constant}`, which \
                 is a `{wanted}` as it is (spec §15.2); or cast it"
            ))
            .with_fix(format!("write `{constant}`"), vec![edit]);
        (d, true)
    }

    /// The written `#[main_thread]` gone, with the space after it up to the next token.
    fn main_thread_removal(&self, written: Span) -> Option<dz_diag::Edit> {
        let text = self.cx.map.try_get(self.cx.file)?.text();
        let start = written.start as usize;
        let rest = text.get(written.end as usize..)?;
        let end = written.end as usize + (rest.len() - rest.trim_start().len());
        Some(dz_diag::Edit { file: self.cx.file, span: Span::new(start, end), text: String::new() })
    }

    /// `while true { … }` is `loop { … }` that definite return cannot see never ends (spec
    /// §10.2, D-0102): a warning, with `while true` rewritten as `loop` (T-0226). Only where
    /// both are written as such in this file, since a `while` a macro wrote has its tokens
    /// at the invocation (§12) and no edit could reach it.
    /// `ignore` as a statement: legal inside an `or { … }` clause, where it says the error
    /// is dropped on purpose, and nowhere else (spec §9.4, D-0019).
    fn ignore_stmt(&mut self, span: Span) {
        match self.or_blocks.last_mut() {
            Some(clause) => clause.ignored = true,
            None => self.cx.error_help(
                codes::IGNORE_OUTSIDE_OR,
                span,
                "`ignore` is only written in an `or` clause",
                "no failure is being handled here",
                "`ignore` drops the failure an `or` was given: `f() or ignore`, or \
                 `f() or { ignore; return }` (spec §9.4)",
            ),
        }
    }

    /// An `or { … }` clause given an `Error` that leaves by `return` and neither binds the
    /// error nor says `ignore`. In a `!->` function it reads as `or return` and does the
    /// opposite: it returns success and the error is gone (spec §9.5, D-0019).
    fn warn_error_dropped(&mut self, at: Span) {
        let help = if self.fallible {
            "to pass the error on, write `or return`; to drop it on purpose, say so with \
             `or { ignore; return }`; or bind it, `or { e -> … }` (spec §9.5)"
        } else {
            "to drop it on purpose, say so with `or { ignore; return }`, or bind it and use \
             it, `or { e -> … }` (spec §9.5)"
        };
        let d = dz_diag::Diagnostic::warning(
            codes::ERROR_DROPPED_UNSAID,
            "this `return` drops the error without saying so",
        )
        .at(self.cx.file, at, "the error is dropped here")
        .with_help(help);
        self.cx.diags.push(d);
    }

    fn warn_while_true(&mut self, w: &dz_ast::WhileStmt) {
        if w.is_loop || !matches!(w.cond.kind, ExprKind::Bool(true)) {
            return;
        }
        let Some(file) = self.cx.map.try_get(self.cx.file) else { return };
        let text = file.text();
        let (kw, cond) = (w.keyword, w.cond.span);
        let at = |s: Span| text.get(s.start as usize..s.end as usize);
        if at(kw) != Some("while") || at(cond) != Some("true") || kw.end > cond.start {
            return;
        }
        let d = dz_diag::Diagnostic::warning(codes::WHILE_TRUE, "`while true` is `loop`")
            .at(self.cx.file, kw.to(cond), "write `loop` here")
            .with_help(
                "`loop { … }` says the loop ends only by `break` or `return`, so nothing has \
                 to follow it (spec §10.2)",
            )
            .with_fix(
                "write `loop`",
                vec![dz_diag::Edit { file: self.cx.file, span: kw.to(cond), text: "loop".into() }],
            );
        self.cx.diags.push(d);
    }

    // --- functions --------------------------------------------------------

    fn function(&mut self, f: &FnDecl, sig: &FnSig) -> BlockId {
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
        if self.hir.owner_is_ctor() {
            self.require_field_values(f);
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
    /// parameter may be such a type.
    fn require_field_values(&mut self, f: &FnDecl) {
        let Some(owner) = self.self_ty else { return };
        let Some(sig) = self.cx.table.struct_sig(owner) else { return };
        let Some(body) = &f.body else { return };
        let module = self.cx.res.symbol(owner).module;
        let needed: Vec<String> = sig
            .fields
            .iter()
            .filter(|x| !x.has_default && x.declared_in.is_none())
            .filter(|x| {
                self.cx.table.missing_default(self.cx.res, &x.ty, module, Some(owner)).is_some()
            })
            .map(|x| x.name.clone())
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
            format!("this constructor leaves {} with no value", missing.join(", ")),
            "a field whose type has no default to build here",
            format!(
                "assign it at the top of the constructor, before any `return`: `{first} = …`, \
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

    // --- statements -------------------------------------------------------

    /// The type a block produces: its final expression statement, or `void`.
    /// Is this an untyped literal, or arithmetic of nothing but untyped literals, `7` or
    /// `60 * 60`? What `let` binds from it has §2.5's default type (T-0475).
    fn literal_only(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Int(text) | ExprKind::Float(text) => {
                crate::literal_suffix_type(text).is_none()
            }
            ExprKind::Unary { op: dz_ast::UnaryOp::Neg, operand: expr } => self.literal_only(expr),
            ExprKind::Binary { lhs, rhs, .. } => self.literal_only(lhs) && self.literal_only(rhs),
            _ => false,
        }
    }

    /// Remember that `local` is typed by the default of the literal at `origin`, where the
    /// source spells it in this file; a macro's binding has nowhere to write a type.
    fn note_literal_typed(
        &mut self,
        local: hir::LocalId,
        name: &str,
        origin: Span,
        at: Span,
        suffix: bool,
        ty: &Ty,
    ) {
        let Some(file) = self.cx.map.try_get(self.cx.file) else { return };
        let text = file.text();
        let spelled = |s: Span| text.get(s.start as usize..s.end as usize);
        if suffix && (origin.start > at.start || at.end > origin.end) {
            return;
        }
        if !suffix
            && spelled(Span { start: at.start - name.len() as u32, end: at.start }) != Some(name)
        {
            return;
        }
        if spelled(origin).is_none() {
            return;
        }
        self.literal_typed.insert(
            local,
            LiteralTyped {
                name: name.to_owned(),
                origin,
                suffix,
                reads: HashSet::new(),
                mismatched: false,
                ty: ty.clone(),
                from_use: self.literal_types.get(&(origin.start, origin.end)).map(|(_, at)| *at),
            },
        );
    }

    /// `let big = 300` typed `u8` by its first use: an overflow reported since `before`
    /// in the literal says which use typed it (T-0475).
    fn literal_typed_by_use(&mut self, before: usize, origin: Span, t: &Ty, at: Span) {
        let file = self.cx.file;
        let name = self.cx.name_of(t);
        for d in self.cx.diags.iter_mut().skip(before) {
            let inside = d
                .primary_span()
                .is_some_and(|(f, s)| f == file && s.start >= origin.start && s.end <= origin.end);
            if d.code == Some(codes::LITERAL_OUT_OF_RANGE) && inside {
                let label = format!("a `{name}` because its first use wants one");
                *d = d.clone().with_secondary(file, at, label);
            }
        }
    }

    /// The literal-typed bindings `span` reads: the binding, where it is one's read, or the
    /// bindings of arithmetic made of them and literals. `pending` leaves out those already
    /// typed by a use.
    fn literal_reads_at(&self, span: Span, pending: bool) -> Vec<hir::LocalId> {
        let key = (span.start, span.end);
        let ids: Vec<hir::LocalId> = match self.operand_reads.get(&key) {
            Some(ids) => ids.clone(),
            None => self
                .literal_typed
                .iter()
                .filter(|(_, t)| t.reads.contains(&key))
                .map(|(id, _)| *id)
                .collect(),
        };
        ids.into_iter()
            .filter(|id| {
                !pending || self.literal_typed.get(id).is_some_and(|t| t.from_use.is_none())
            })
            .collect()
    }

    /// A use at `span` wants `ty`: if it reads literal-typed bindings, they may take it.
    fn want_literal_type(&mut self, span: Span, ty: &Ty) {
        if !matches!(ty, Ty::Int(_) | Ty::Float(_)) {
            return;
        }
        for id in self.literal_reads_at(span, true) {
            if !self.literal_wants.iter().any(|(l, s, _)| *l == id && *s == span) {
                self.literal_wants.push((id, span, ty.clone()));
            }
        }
    }

    /// `k < limit`, an operator whose sides differ: `x` wants `other`'s type, unless
    /// `other` is a literal or a literal-typed binding too, whose type is only a default.
    fn want_from_operand(&mut self, x: &Expr, other: &Expr, other_ty: &Ty) {
        if !self.literal_reads_at(other.span, true).is_empty() || self.literal_only(other) {
            return;
        }
        let t = self.subst(other_ty);
        self.want_literal_type(x.span, &t);
    }

    /// `t + 1`: arithmetic whose operands are literal-typed bindings and literals stands
    /// for those bindings, so `take(t + 1)` wanting a `u64` wants it of `t`.
    fn note_operand_reads(&mut self, e: &Expr, lhs: &Expr, rhs: &Expr) {
        let mut ids = Vec::new();
        for x in [lhs, rhs] {
            let reads = self.literal_reads_at(x.span, false);
            if reads.is_empty() && !self.literal_only(x) {
                return;
            }
            ids.extend(reads);
        }
        if !ids.is_empty() {
            self.operand_reads.insert((e.span.start, e.span.end), ids);
        }
    }

    /// For the next check of this body: each literal-typed binding's first use that wants a
    /// type it can take, where that changes the binding's type or a later use disagreed
    /// with it, so it is said from the use.
    fn literal_retypes(&self) -> Vec<((u32, u32), (Ty, Span))> {
        let mut out = Vec::new();
        for (id, t) in &self.literal_typed {
            if t.from_use.is_some() {
                continue;
            }
            let first = self
                .literal_wants
                .iter()
                .filter(|(l, _, _)| l == id)
                .min_by_key(|(_, s, _)| (s.start, s.end));
            let Some((_, at, want)) = first else { continue };
            // A range takes an integer type, by a suffix; a `let` of an integer literal
            // any number type, as `let x: f64 = 7` does; one of a float a float type.
            let takes = matches!(
                (t.suffix, &t.ty, want),
                (true, _, Ty::Int(_))
                    | (false, Ty::Int(_), Ty::Int(_) | Ty::Float(_))
                    | (false, Ty::Float(_), Ty::Float(_))
            );
            if !takes || (*want == t.ty && !t.mismatched) {
                continue;
            }
            out.push(((t.origin.start, t.origin.end), (want.clone(), *at)));
        }
        out
    }

    /// `DZ0501` for a read of a literal-typed local that wants another number: from the use
    /// that typed it, or, where no use could, from the literal (T-0475).
    fn literal_typed_mismatch(
        &mut self,
        expected: &Ty,
        actual: &Ty,
        span: Span,
    ) -> Option<Diagnostic> {
        let key = (span.start, span.end);
        let id = *self.literal_typed.iter().find(|(_, t)| t.reads.contains(&key))?.0;
        let (e, a) = (self.cx.name_of(expected), self.cx.name_of(actual));
        let file = self.cx.file;
        if let Some(first) = self.literal_typed.get(&id).and_then(|t| t.from_use) {
            let n = self.literal_typed[&id].name.clone();
            let mut d = Diagnostic::error(
                codes::TYPE_MISMATCH,
                format!("expected `{e}`, found `{a}`"),
            )
            .at(file, span, format!("this is `{a}`"));
            if first != span {
                d = d.with_secondary(file, first, format!("`{n}` is `{a}` from its first use"));
            }
            return Some(d.with_help(format!(
                "a binding of a bare number takes the type its first use wants (spec §2.5); \
                 write `... as {e}` here, or write `{n}`'s type where it is bound"
            )));
        }
        let t = self.literal_typed.get_mut(&id)?;
        t.mismatched = true;
        let text = self.cx.map.try_get(file).map(|f| f.text().to_owned()).unwrap_or_default();
        let origin = text.get(t.origin.start as usize..t.origin.end as usize).unwrap_or("");
        let n = &t.name;
        let why = if t.suffix {
            format!("a range's bounds are integers, so `{n}` cannot be a `{e}`")
        } else {
            format!("`{origin}` is a float, which an integer use does not make it")
        };
        let d = Diagnostic::error(codes::TYPE_MISMATCH, format!("expected `{e}`, found `{a}`"))
            .at(file, span, format!("this is `{a}`"))
            .with_secondary(file, t.origin, format!("`{n}` is `{a}`, from `{origin}`"))
            .with_help(format!("{why} (spec §2.5); write `... as {e}` here"));
        Some(d)
    }

    fn block(&mut self, b: &Block, expected: Option<&Ty>) -> CheckedBlock {
        self.block_valued(b, expected, expected.is_some())
    }

    /// A `return` in `: Base(…)`: the base is built before the constructor body starts, so
    /// there is no constructor yet to return from and no object to leave half-built. True
    /// when it was reported (spec §7.3).
    fn refuse_return_in_base_init(&mut self, span: Span) -> bool {
        if !self.in_base_init {
            return false;
        }
        self.cx.error_help(
            codes::RETURN_IN_BASE_INIT,
            span,
            "a base initialiser cannot `return`",
            "the base is built before the constructor begins",
            "give the argument a value to fall back on — `x or 0`, `x or { … }` — or \
             `panic` (spec §7.3)",
        );
        true
    }

    /// Whether the expression starting here has its value used: something expects a type
    /// of it, or it is not a statement of its own — `let x = switch …` has no expected type
    /// and still keeps what its arms produce. Taken on entry, before a sub-expression can
    /// reset `stmt_position`.
    fn value_wanted(&mut self, expected: Option<&Ty>) -> bool {
        let statement = std::mem::replace(&mut self.stmt_position, false);
        expected.is_some() || !statement
    }

    /// A block whose final expression is its value exactly when `wanted` says so.
    fn block_valued(&mut self, b: &Block, expected: Option<&Ty>, wanted: bool) -> CheckedBlock {
        let split = split_nested_lets(b);
        let b = split.as_ref().unwrap_or(b);
        self.push();
        let mut result = Ty::Void;
        let mut stmts = Vec::new();
        let last = b.stmts.len().saturating_sub(1);
        for (i, s) in b.stmts.iter().enumerate() {
            // Only the constructor's own opening statements bind: taken here, so a block
            // nested in one of them, or anything after the first other statement, does not.
            let binding = std::mem::take(&mut self.binding_prefix);
            // `ignore` does nothing, so it has no place in the tree: it is checked, and gone.
            if let StmtKind::Ignore = s.kind {
                self.ignore_stmt(s.span);
                continue;
            }
            if i == last {
                if let StmtKind::Expr(e) = &s.kind {
                    // The final expression is the block's value only when something wants
                    // one; otherwise it is an ordinary statement, and `or ignore` is legal.
                    self.stmt_position = !wanted;
                    // A bare `none` as an arm's value, with nothing yet to say whose `none`:
                    // the `if` or `switch` around it types it once its arms are joined.
                    let defer_none = wanted
                        && matches!(e.kind, ExprKind::None)
                        && !matches!(expected.map(|t| self.subst(t)), Some(Ty::Optional(_)))
                        && !self.pending_nones.is_empty();
                    let c = if defer_none {
                        let c = self.mk(e, ty::pending_none(), hir::ExprKind::NoneOpt);
                        if let Some(scope) = self.pending_nones.last_mut() {
                            scope.push((c.id, e.span));
                        }
                        c
                    } else {
                        self.expr(e, expected)
                    };
                    self.stmt_position = false;
                    // A `T?` that is the block's value is used, not discarded; a fallible
                    // call is unconsumed either way, having nowhere to be kept (spec §9.7).
                    if !wanted || matches!(c.ty, Ty::Fallible(_)) {
                        self.check_unused(&c.ty, e);
                    }
                    result = c.ty.clone();
                    // An element read through `Index` as the value of an arm or a block that
                    // nothing gives a type is the element's value, as `let x = xs[i]` is
                    // (D-0140, T-0493). A type that is wanted reads it already.
                    if wanted && expected.is_none() {
                        if let Some(t) = self.read_element(e, &c, "this value") {
                            result = t;
                        }
                    }
                    stmts.push(self.hir.stmt(s.span, hir::StmtKind::Expr(c.id)));
                    continue;
                }
            }
            let id = match &s.kind {
                StmtKind::Assign { target, op: AssignOp::Assign, value } if binding => {
                    match self.bind_ref_field(target, value) {
                        Some(kind) => {
                            self.binding_prefix = !self.unbound.is_empty();
                            self.hir.stmt(s.span, kind)
                        }
                        None => self.stmt(s),
                    }
                }
                _ => self.stmt(s),
            };
            stmts.push(id);
            // A `parallel` block's `let`s, bound after it (spec §22.3).
            stmts.append(&mut self.parallel_after);
        }
        self.pop();
        CheckedBlock { ty: result, id: self.hir.block(b.span, stmts) }
    }

    fn stmt(&mut self, s: &Stmt) -> StmtId {
        let kind = match &s.kind {
            // Removed by the driver before this phase (spec §12.10).
            StmtKind::CfgIf(_) | StmtKind::Macro(_) => hir::StmtKind::Error,
            StmtKind::Let(l) => {
                let declared = l.ty.as_ref().map(|written| {
                    let t = self.cx.lower_type(written);
                    // A function type here says what a declaration's does (§6.7), as one in
                    // a parameter or a field does.
                    let found = crate::ties::check_fn_types(
                        &self.cx.table,
                        self.cx.res,
                        self.cx.module,
                        &t,
                        Some(written),
                        written.span,
                    );
                    self.cx.report_fn_types(found);
                    self.subst(&t)
                });
                let (ty, init) = match (&declared, &l.init) {
                    (Some(d), Some(init)) => {
                        let c = self.expr(init, Some(d));
                        self.expect(d, &c.ty, init.span);
                        self.reject_temporary_slice(d, init, &c.ty);
                        (d.clone(), Some(c.id))
                    }
                    (Some(d), None) => {
                        self.note_main_thread_value(l.pat.span, d);
                        // `let it: HashMapIter<K, V>` would start at its defaults, and a
                        // reference field has none (spec §6.2, §6.7).
                        if self.cx.table.holds_reference(d) {
                            let shown = self.cx.name_of(d);
                            self.cx.error_help(
                                codes::REF_FIELD_UNBOUND,
                                l.pat.span,
                                format!("`{shown}` holds a reference, so it has no defaults"),
                                "declared with no value",
                                "a reference field must refer to something from the start; \
                                 give the binding a value: `let x = …` (spec §6.2, §6.7)",
                            );
                        } else if let Some(crate::NoDefault::Struct(s)) = self
                            .cx
                            .table
                            .missing_default(self.cx.res, d, self.cx.module, self.self_ty)
                        {
                            let name = self.cx.res.symbol(s).name.clone();
                            let foreign =
                                self.cx.ws.module(self.cx.res.symbol(s).module).foreign.is_some();
                            // An imported class is made at its default by its default
                            // constructor, which an abstract class, or one with a member
                            // that cannot be made with none, does not have (T-0368).
                            let help = if foreign {
                                format!(
                                    "C++ makes a `{name}` with no arguments by its default \
                                     constructor, and it has none: it is abstract, or a member \
                                     or constructor of it needs arguments; give the binding a \
                                     value, `let x = …`, made by a constructor or function of \
                                     `{name}` (spec §15.2)"
                                )
                            } else {
                                format!(
                                    "a type with constructors is default-built only through one \
                                     that takes no arguments and is visible here; give the \
                                     binding a value, `let x = …`, made by a constructor or \
                                     function of `{name}` (spec §6.2)"
                                )
                            };
                            self.cx.error_help(
                                codes::NO_DEFAULT_TO_BUILD,
                                l.pat.span,
                                format!("`{name}` has no default to build here"),
                                "declared with no value",
                                help,
                            );
                        }
                        // Built by the constructor that takes no arguments, when it has one.
                        let init = self.default_built(d, l.pat.span).map(|c| c.id);
                        (d.clone(), init)
                    }
                    (None, Some(init)) => {
                        // The binding takes the value's own type: a `const &str` stays one (§5.3).
                        // A bare number takes the type its first use wants (§2.5, T-0475).
                        let found = self.literal_types.get(&(init.span.start, init.span.end));
                        let found = found.cloned();
                        let before = self.cx.diags.len();
                        let c = self.expr_inner(init, found.as_ref().map(|(t, _)| t));
                        if let Some((t, at)) = &found {
                            self.literal_typed_by_use(before, init.span, t, *at);
                        }
                        if matches!(c.ty, Ty::Void) {
                            self.cx.error(
                                codes::TYPE_MISMATCH,
                                init.span,
                                "cannot bind a value of type `void`",
                                "this expression produces no value",
                            );
                        }
                        // A binding is not an escape hatch for a fallible call: there is
                        // no `T!` to hold, so it must be consumed here (spec §9.7).
                        if matches!(c.ty, Ty::Fallible(_)) {
                            self.cx.error_help(
                                codes::UNUSED_RESULT,
                                init.span,
                                "fallible call not consumed",
                                "a failure cannot be stored, only handled",
                                "add an `or` clause: `let v = f() or return`, or \
                                 `let v = f() or <fallback>` (spec §9.7)",
                            );
                        }
                        // Bound as the clause the help offers would leave it, the value of a
                        // call that succeeded, and `void` as nothing at all: every use of the
                        // binding was a second error otherwise (T-0590).
                        let ty = match &c.ty {
                            Ty::Fallible(inner) => (**inner).clone(),
                            Ty::Void => Ty::Error,
                            _ => self.element_read(init, &l.pat, &c),
                        };
                        (ty, Some(c.id))
                    }
                    // The parser already reported `let` with neither.
                    (None, None) => (Ty::Error, None),
                };
                let locals = self.bind_pattern(&l.pat, &ty, l.mutable, LocalKind::Let);
                // `let k = 7`: `k` is `i32` because nothing typed the `7` (§2.5, T-0475).
                if let (PatKind::Ident(name), None, Some(init), [Some(local)]) =
                    (&l.pat.kind, &l.ty, &l.init, locals.as_slice())
                {
                    if ty.is_numeric() && self.literal_only(init) {
                        let at = Span { start: name.span.end, end: name.span.end };
                        let t = ty.clone();
                        self.note_literal_typed(*local, &name.name, init.span, at, false, &t);
                    }
                }
                // `let start = i` of a `&mut usize` is another reference (D-0035), which a
                // later write through `i` changes: kept to warn of once the body is done.
                if let (PatKind::Ident(_), None, [Some(local)], Some(init)) =
                    (&l.pat.kind, &l.ty, locals.as_slice(), init)
                {
                    if let hir::ExprKind::Local(from) = *self.hir.kind(init) {
                        let plain = match self.hir.local_ty(from) {
                            Ty::Ref { mutable: true, inner } => {
                                let inner = (**inner).clone();
                                self.cx.table.copyable(&inner) && !matches!(inner, Ty::Error)
                            }
                            _ => false,
                        };
                        if plain && from != *local {
                            self.ref_copies.push((*local, from, s.span));
                        }
                    }
                }
                let depth = self.closure_frames.len();
                if let (false, [Some(local)], Some(init)) = (l.mutable, locals.as_slice(), init) {
                    if let Some(writes) = self.closure_writes.get(&(depth, init)).copied() {
                        self.closure_locals.insert((depth, *local), writes);
                    }
                }
                match (&l.pat.kind, init) {
                    (PatKind::Tuple(_), Some(init)) => hir::StmtKind::LetTuple { locals, init },
                    _ => hir::StmtKind::Let { local: locals.into_iter().next().flatten(), init },
                }
            }
            StmtKind::Assign { target, op, value } => 'assign: {
                // A reference field a constructor binds too late is one mistake, reported
                // once at the constructor (`DZ0574`), not again as a write through it.
                if *op == AssignOp::Assign && !self.unbound.is_empty() {
                    let late = self
                        .self_field_target(target)
                        .and_then(|index| self.unbound.iter().find(|(i, _)| *i == index))
                        .cloned();
                    if let Some(entry) = late {
                        let kind = self.bind_ref_field(target, value);
                        self.unbound.push(entry);
                        if let Some(kind) = kind {
                            break 'assign kind;
                        }
                    }
                }
                // `expr_inner`: a `const &str` place takes only a `const &str` (spec §5.3).
                let writing = std::mem::replace(
                    &mut self.writing_member,
                    (*op == AssignOp::Assign).then_some(target.span),
                );
                let mut t = self.expr_inner(target, None);
                self.writing_member = writing;
                // Assigning to a `&mut T` writes the `T` it refers to (spec §5.2). A `&T` is
                // typed the same way, so the one error about it is that it is read-only.
                // `b[i] = v` through `IndexMut` is the same: its `index_mut` returns the `&mut`.
                // So is a view struct's reference field, once bound (§6.7).
                if let (
                    ExprKind::Path(_) | ExprKind::Index { .. } | ExprKind::Field { .. },
                    Ty::Ref { inner, .. },
                ) = (&target.kind, &t.ty)
                {
                    t.ty = (**inner).clone();
                }
                // `out += format!(…)` on a type that is not a number: its `AddAssign`, in
                // place (spec §11.2, D-0131).
                if *op != AssignOp::Assign
                    && !op.is_bitwise()
                    && !t.ty.is_wildcard()
                    && !t.ty.is_numeric()
                {
                    break 'assign self.assign_through_trait(*op, &t, target, value, s.span);
                }
                let v = self.expr(value, Some(&t.ty));
                self.require_mutable(target);
                if self.literal_reads_at(value.span, true).is_empty() && !self.literal_only(value) {
                    let vt = self.subst(&v.ty).peeled_refs().clone();
                    self.want_literal_type(target.span, &vt);
                }
                if *op == AssignOp::Assign {
                    self.expect(&t.ty, &v.ty, value.span);
                    self.own_store(&t.ty, value, v.id);
                    self.reject_temporary_slice(&t.ty, value, &v.ty);
                    if let Some(field) = self.bitfield_of(target) {
                        self.check_bitfield_constant(&field, value);
                    }
                } else {
                    // Compound assignment desugars to `a = a op b` (spec §11.2). The bitwise
                    // ones take integers, as `&`, `|`, `^^`, `<<` and `>>` do (T-0473).
                    if op.is_bitwise() && !t.ty.is_wildcard() && !t.ty.is_integral() {
                        let name = self.cx.name_of(&t.ty);
                        let o = op.as_str();
                        self.cx.error(
                            codes::INVALID_OPERANDS,
                            target.span,
                            format!("`{o}` needs an integer, found `{name}`"),
                            "not an integer",
                        );
                    } else if !t.ty.is_wildcard() && !t.ty.is_numeric() {
                        let name = self.cx.name_of(&t.ty);
                        let o = op.as_str();
                        self.cx.error(
                            codes::INVALID_OPERANDS,
                            target.span,
                            format!("`{o}` cannot be applied to `{name}`"),
                            "not a numeric type",
                        );
                    }
                    // A shift's count is any integer, as in `a << b` (T-0535).
                    if matches!(op, AssignOp::Shl | AssignOp::Shr) {
                        if !v.ty.is_wildcard() && !v.ty.is_integral() {
                            let name = self.cx.name_of(&v.ty);
                            let o = op.as_str();
                            self.cx.error(
                                codes::INVALID_OPERANDS,
                                value.span,
                                format!("`{o}` needs an integer count, found `{name}`"),
                                "not an integer",
                            );
                        }
                    } else {
                        self.expect(&t.ty, &v.ty, value.span);
                    }
                    if matches!(op, AssignOp::Div | AssignOp::Rem) && t.ty.is_integral() {
                        self.reject_zero_divisor(op.as_str(), value);
                    }
                }
                hir::StmtKind::Assign { target: t.id, op: *op, value: v.id, bind: false }
            }
            StmtKind::Expr(e) => {
                self.stmt_position = true;
                let c = self.expr(e, None);
                self.stmt_position = false;
                self.check_unused(&c.ty, e);
                hir::StmtKind::Expr(c.id)
            }
            StmtKind::While(w) => {
                let c = self.expr(&w.cond, Some(&Ty::Bool));
                self.require_bool(&c.ty, w.cond.span, "while");
                self.warn_while_true(w);
                let (body, label, left) =
                    self.loop_body(w.label.as_ref(), |b| b.block(&w.body, None).id);
                hir::StmtKind::While { cond: c.id, body, label, forever: w.is_loop && !left }
            }
            StmtKind::For(f) => self.for_stmt(f),
            StmtKind::Defer(inner) => {
                let outer = std::mem::replace(&mut self.deferred, true);
                let inner = self.stmt(inner);
                self.deferred = outer;
                hir::StmtKind::Defer(inner)
            }
            StmtKind::Parallel(b) => self.parallel_stmt(b),
            // Nested declarations are checked by the top-level walk.
            StmtKind::Ignore => {
                self.ignore_stmt(s.span);
                hir::StmtKind::Error
            }
            StmtKind::Item(_) | StmtKind::Error => hir::StmtKind::Error,
        };
        self.hir.stmt(s.span, kind)
    }

    // --- `for` (spec §10.4) ---------------------------------------------------

    fn for_stmt(&mut self, f: &ForStmt) -> hir::StmtKind {
        // `for i, e in xs.indexed()`: the adapter is the loop's, not a method on `xs`, so
        // `xs` is what is iterated. A type with a real `indexed` method of its own keeps it.
        let mut subject_ast = &f.iter;
        let mut indexed = false;
        if let ExprKind::Call { callee, args } = &f.iter.kind {
            if let ExprKind::Field { base, name, .. } = &callee.kind {
                if name.name == "indexed"
                    && args.is_empty()
                    && !self.has_own_method(base, "indexed")
                {
                    subject_ast = base;
                    indexed = true;
                }
            }
        }
        // `for e in move(xs)` was the consuming loop; it is `for e in xs` now (D-0106).
        if let ExprKind::Move(inner) = &subject_ast.kind {
            self.move_removed(subject_ast, inner);
            subject_ast = inner;
        }

        let reached_into = std::mem::replace(&mut self.reaching_into, true);
        // `for i in 5..` counts up until the body leaves. Not through `indexed()`, which holds
        // the range as a value, nor in a `parallel for`, whose passes are counted out first.
        let endless = (!indexed && f.parallel.is_none()).then_some(subject_ast.span);
        let endless = std::mem::replace(&mut self.endless_head, endless);
        let mut subject = self.expr(subject_ast, None);
        self.endless_head = endless;
        self.reaching_into = reached_into;
        // A loop that binds each element of an array it owns by value, when the elements
        // are not plain, takes them out of it: the array is moved into the loop, as any
        // value is that is used by value (D-0106). Anywhere else such a binding would be a
        // copy, which `bind_for` refuses.
        let consuming = f.bindings.iter().all(|b| b.mode == BindMode::Value)
            && matches!(self.subst(&subject.ty), Ty::Array { elem, .. }
                if !elem.is_wildcard() && !self.cx.table.plain(&elem))
            && self.owned_place(subject.id);
        if consuming && indexed {
            self.cx.error_help(
                codes::CODEGEN_UNSUPPORTED,
                f.iter.span,
                "a consuming loop with `.indexed()` is not supported yet",
                "a consuming loop with a pass count",
                "count the passes yourself, or iterate by reference with `&e` — see the \
                 deferral register in docs/tasks/",
            );
        }
        // What a `parallel for` iterates, before it is an iterator, as a place: what its passes
        // write if they write their elements.
        let container = self.field_path(subject.id);
        // A container is looped over through the iterator it hands out (spec §10.4, 18.51).
        if !consuming {
            let writes = f.bindings.iter().any(|b| b.mode == BindMode::RefMut);
            if let Some(iter) = self.container_iterator(subject_ast, &subject, writes) {
                subject = iter;
            }
        }
        if let Some(at) = f.parallel {
            self.parallel_subject(at, subject.id);
        }
        let item = self.for_item(subject_ast, &subject.ty, consuming);

        self.push();
        // What the body makes from here on is a pass's own; anything before is shared by
        // every pass (spec §22.3).
        let pass = parallel_for::ParallelLoop {
            first_local: self.hir.local_count(),
            first_expr: self.hir.expr_count(),
            closures: self.closure_frames.len(),
        };
        let (shape, bindings) = if indexed {
            (hir::ForShape::Indexed, self.bind_indexed(f, item))
        } else if f.bindings.len() > 1 {
            (hir::ForShape::Tuple, self.bind_tuple(f, item))
        } else {
            let b = &f.bindings[0];
            let shape = if consuming { hir::ForShape::Consuming } else { hir::ForShape::Single };
            let local = self.bind_for(b, &item);
            // `for t in 1..20`: `t` is `i32` because nothing typed the range (§2.5, T-0475).
            if let (Some(local), PatKind::Ident(name), ExprKind::Range { start, end, .. }) =
                (local, &b.pat.kind, &subject_ast.kind)
            {
                let (s, e) = (start.as_deref().map(untyped_int), end.as_deref().map(untyped_int));
                let first = match (s, e) {
                    (Some(Some(s)), Some(Some(_)) | None) => Some(s),
                    (None, Some(Some(e))) => Some(e),
                    _ => None,
                };
                if let Some(lit) = first.filter(|_| b.mode == BindMode::Value) {
                    let at = Span { start: lit.end, end: lit.end };
                    let t = self.hir.local_ty(local).clone();
                    self.note_literal_typed(local, &name.name, subject_ast.span, at, true, &t);
                }
            }
            (shape, vec![local])
        };
        let parallel = f.parallel.is_some();
        if parallel {
            self.parallel_elements(&bindings, f.parallel.unwrap_or(f.span));
            self.parallel_loops.push(pass);
        }
        let (body, label, _) = self.loop_body(f.label.as_ref(), |b| {
            if let Some(frame) = b.loops.last_mut() {
                frame.parallel = parallel;
            }
            b.block(&f.body, None).id
        });
        if parallel {
            self.parallel_loops.pop();
            let writes = bindings
                .iter()
                .flatten()
                .any(|l| matches!(self.hir.local_ty(*l), Ty::Ref { mutable: true, .. }));
            self.parallel_body(pass, container.filter(|_| writes));
        }
        self.pop();
        hir::StmtKind::For { bindings, subject: subject.id, body, shape, label, parallel }
    }

    /// Is the node a place this function owns — a local, a by-value parameter, or a field of
    /// either reached without a pointer — so that a value may be moved out of it (spec §6.4)?
    /// `self` is a receiver, not owned.
    fn owned_place(&self, id: hir::ExprId) -> bool {
        match self.hir.kind(id) {
            hir::ExprKind::Local(l) => self.hir.local_name(*l) != "self",
            hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
                !matches!(self.hir.ty(*base), Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. })
                    && self.owned_place(*base)
            }
            _ => false,
        }
    }

    /// Is the node `self` in a default body of trait `owner`? There `Self` is spelled as the
    /// trait, so the receiver's type names the trait without being a trait object.
    fn is_own_self(&self, id: hir::ExprId, owner: SymbolId) -> bool {
        if self.self_ty != Some(owner) {
            return false;
        }
        match self.hir.kind(id) {
            hir::ExprKind::Local(l) => self.hir.local_name(*l) == "self",
            hir::ExprKind::Deref(inner) => self.is_own_self(*inner, owner),
            _ => false,
        }
    }

    /// `list.iter()`, or `list.iter_mut()` when a binding writes: the iterator a `for` walks
    /// when its subject is a container rather than an iterator (spec §10.4, 18.51). `None`
    /// for what `for` already walks itself — a range, an array or slice, an `Iterate` — and
    /// for what is not a container at all, which `for_item` then reports.
    fn container_iterator(
        &mut self,
        ast: &Expr,
        subject: &Checked,
        writes: bool,
    ) -> Option<Checked> {
        let ty = self.subst(&subject.ty);
        let peeled = ty.peeled().clone();
        // A `C: Iterable` is looped over like a concrete container: its `iter()` hands out a
        // `C::Iter`, whose `Item` is the loop's element (spec §8.5, §10.4).
        if ty.is_wildcard() || matches!(peeled, Ty::Range(_)) || ty.element().is_some() {
            return None;
        }
        let iterate = self.cx.prelude_trait("Iterate")?;
        let as_iterate = TraitRef { trait_sym: iterate, args: Vec::new(), span: ast.span };
        if self.satisfies(&peeled, &as_iterate) {
            return None;
        }
        let (trait_name, method) =
            if writes { ("IterableMut", "iter_mut") } else { ("Iterable", "iter") };
        let trait_sym = self.cx.prelude_trait(trait_name)?;
        let r = TraitRef { trait_sym, args: Vec::new(), span: ast.span };
        if !self.satisfies(&peeled, &r) {
            // Readable but not writable: say that, rather than "cannot be iterated".
            let readable = self.cx.prelude_trait("Iterable").is_some_and(|t| {
                self.satisfies(
                    &peeled,
                    &TraitRef { trait_sym: t, args: Vec::new(), span: ast.span },
                )
            });
            if writes && readable {
                let n = self.cx.name_of(&peeled);
                self.cx.error_help(
                    codes::NOT_MUTABLE,
                    ast.span,
                    format!("`{n}` can be looped over, but not written through"),
                    "implements `Iterable`, not `IterableMut`",
                    "bind each element with `&e` to read it, or implement `IterableMut` \
                     (spec §10.4)",
                );
                return Some(Checked { ty: Ty::Error, id: subject.id });
            }
            return None;
        }
        let sig = self.cx.table.trait_method(&r, &peeled, method)?;
        if writes {
            let writable = match &subject.ty {
                Ty::Ref { mutable, .. } | Ty::Ptr { mutable, .. } | Ty::OwnPtr { mutable, .. } => {
                    *mutable
                }
                _ => self.place_mutability(ast).unwrap_or(true),
            };
            if !writable {
                // Said as the loop, not as the `iter_mut` call the loop stands for.
                self.cx.error_help(
                    codes::NOT_MUTABLE,
                    ast.span,
                    "cannot refer to these elements with `&mut`",
                    "the container is read-only here",
                    "declare it `let mut`, or pass it as `&mut` (spec §10.4)",
                );
            }
        }
        let ret = self.subst(&sig.ret);
        let callee = hir::Callee::Method {
            recv: subject.id,
            owner: trait_sym,
            name: method.to_owned(),
            method_args: Vec::new(),
        };
        Some(self.hir.expr(ast.span, ret, hir::ExprKind::Call { callee, args: Vec::new() }))
    }

    /// Check a loop's body with the loop on the stack `break` and `continue` resolve
    /// against, and hand back the label C++ needs if a nested loop jumps to this one.
    fn loop_body(
        &mut self,
        label: Option<&Ident>,
        check: impl FnOnce(&mut Self) -> BlockId,
    ) -> (BlockId, Option<hir::LoopLabel>, bool) {
        let id = self.next_loop;
        self.next_loop += 1;
        self.loops.push(LoopFrame {
            id,
            label: label.map(|l| l.name.clone()),
            breaks: false,
            continues: false,
            left: false,
            parallel: false,
        });
        let body = check(self);
        let frame = self.loops.pop().expect("pushed above");
        let label = (frame.breaks || frame.continues).then(|| hir::LoopLabel {
            id,
            name: frame.label.unwrap_or_default(),
            breaks: frame.breaks,
            continues: frame.continues,
        });
        (body, label, frame.left)
    }

    /// `break` / `continue`, optionally naming a loop (spec §10.2). `None` targets the
    /// innermost loop; `Some(id)` a loop further out, which C++ reaches with a `goto`.
    fn loop_jump(&mut self, label: Option<&Ident>, span: Span, is_break: bool) -> Option<u32> {
        let word = if is_break { "break" } else { "continue" };
        if self.loops.is_empty() {
            self.cx.error_help(
                codes::JUMP_OUTSIDE_LOOP,
                span,
                format!("`{word}` outside a loop"),
                "not inside a `for` or `while`",
                format!("`{word}` leaves or restarts the loop it is written in (spec §10.2)"),
            );
            return None;
        }
        let Some(label) = label else {
            self.leaves_pass(span, word, Some(self.loops.len() - 1));
            if is_break {
                if let Some(innermost) = self.loops.last_mut() {
                    innermost.left = true;
                }
            }
            return None;
        };
        let Some(depth) = self.loops.iter().rposition(|f| f.label.as_deref() == Some(&label.name))
        else {
            let known: Vec<String> = self
                .loops
                .iter()
                .filter_map(|f| f.label.as_ref().map(|l| format!("`{l}`")))
                .collect();
            let help = if known.is_empty() {
                format!("label a loop to name it: `{}: for … {{ … }}` (spec §10.2)", label.name)
            } else {
                format!("the enclosing loops are labelled {} (spec §10.2)", known.join(", "))
            };
            self.cx.error_help(
                codes::JUMP_OUTSIDE_LOOP,
                label.span,
                format!("no enclosing loop is labelled `{}`", label.name),
                "unknown label",
                help,
            );
            return None;
        };
        self.leaves_pass(span, word, Some(depth));
        if is_break {
            self.loops[depth].left = true;
        }
        if depth == self.loops.len() - 1 {
            return None;
        }
        let frame = &mut self.loops[depth];
        if is_break {
            frame.breaks = true;
        } else {
            frame.continues = true;
        }
        Some(frame.id)
    }

    /// Does `base`'s type declare a method called `name` itself?
    fn has_own_method(&mut self, base: &Expr, name: &str) -> bool {
        let ty = self.expr_quiet(base);
        match ty.peeled() {
            Ty::Named { sym, .. } => {
                self.cx.table.struct_sig(*sym).is_some_and(|s| s.methods.contains_key(name))
            }
            _ => false,
        }
    }

    /// What one pass of `for` over `ty` yields.
    fn for_item(&mut self, subject: &Expr, ty: &Ty, consuming: bool) -> ForItem {
        if let Ty::Range(elem) = ty.peeled() {
            return ForItem::Value((**elem).clone());
        }
        if let Some(elem) = ty.element() {
            let elem = elem.clone();
            if consuming {
                return ForItem::Value(elem);
            }
            let writable = self.sequence_writable(subject, ty);
            return ForItem::Place { ty: elem, writable };
        }
        match self.iterate_item(ty, subject.span) {
            // An iterator that hands out references yields places; one that hands out
            // values yields values (spec §8.5).
            Some(Ty::Ref { mutable, inner }) => {
                ForItem::Place { ty: (*inner).clone(), writable: mutable }
            }
            Some(item) => ForItem::Value(item),
            None => {
                if !ty.mentions_error() && !ty.is_wildcard() {
                    let t = self.cx.name_of(ty);
                    self.cx.error_help(
                        codes::TYPE_MISMATCH,
                        subject.span,
                        format!("`{t}` cannot be iterated"),
                        "not iterable",
                        "`for` works over ranges, arrays, slices, and any type that implements \
                         `Iterate` (spec §8.5, §10.4)",
                    );
                }
                ForItem::Value(Ty::Error)
            }
        }
    }

    /// May the elements of this array or slice be written? A slice says so in its type; an
    /// array is written as its binding allows, or as the reference or pointer it is behind.
    fn sequence_writable(&mut self, subject: &Expr, ty: &Ty) -> bool {
        match ty {
            Ty::Slice { mutable, .. } => *mutable,
            Ty::Ref { mutable, inner }
            | Ty::Ptr { mutable, inner }
            | Ty::OwnPtr { mutable, inner } => {
                *mutable
                    && match &**inner {
                        Ty::Slice { mutable, .. } => *mutable,
                        _ => true,
                    }
            }
            Ty::Array { .. } => self.place_mutability(subject) == Some(true),
            _ => false,
        }
    }

    /// "refer to it with `&name`" as an edit on the diagnostic just reported (T-0073): a
    /// suggestion, since `name.clone()` is the other answer the help gives. Only where the
    /// name is written in this file, which a binding a macro wrote is not (§12).
    /// The type a `let` with no type of its own takes from `init`, checked as `c`. An
    /// element read by indexing a type with `Index`, `let x = xs[i]`, is the element's value,
    /// as an array's is: plain data is copied, as `let x: T = xs[i]` copies it, and anything
    /// else is refused, as a `for` binding is (DZ0403), with `&xs[i]` offered (spec §6.3,
    /// §11.2, D-0140). Everything else takes its own type.
    fn element_read(&mut self, init: &Expr, pat: &Pat, c: &Checked) -> Ty {
        let n = match &pat.kind {
            PatKind::Ident(i) => i.name.clone(),
            _ => "x".to_owned(),
        };
        match self.read_element(init, c, &format!("`{n}`")) {
            Some(t) if !matches!(t, Ty::Error) => t,
            _ => c.ty.defaulted(),
        }
    }

    /// The type an `if` or `switch` takes from the arms so far, `prev`, and the next, `next`,
    /// at `span`. Arms that disagree give no value, which is all a statement needs; where a
    /// value is wanted they are an error here, at the arm that disagrees, rather than a
    /// `void` the binding then refuses (T-0493).
    fn join_arms(&mut self, prev: &Ty, next: &Ty, span: Span, what: &str, wanted: bool) -> Ty {
        if let Some(t) = join(prev, next) {
            return t;
        }
        if !wanted {
            return Ty::Void;
        }
        let (a, b) = (self.cx.name_of(&prev.defaulted()), self.cx.name_of(&next.defaulted()));
        let article = if what == "if" { "an" } else { "a" };
        self.cx.error_help(
            codes::TYPE_MISMATCH,
            span,
            format!("this `{what}`'s arms disagree: `{a}` and `{b}`"),
            format!("this arm is `{b}`"),
            format!(
                "every arm of {article} `{what}` that gives a value gives the same type; write \
                 the type it should be, `let x: T = …`, or convert the arm that differs"
            ),
        );
        Ty::Error
    }

    /// An arm, or an array's element, whose value is an untyped literal takes the type its
    /// `if`, `switch` or array settled on, `ty`, and an integer is range-checked as a literal
    /// written with that type is; `others` names the parts that gave the type. Nothing gave
    /// the literal a type while it was checked, so `if k { x } else { 300 }` with `x: u8`
    /// wrapped 300 to 44 unseen (T-0493), and `[x.cos(), -1.0]` with `x: f32` kept an `f64`
    /// element that MSVC's `/WX` refused to narrow (T-0739). An arm that is itself an `if`
    /// or a block passes it on to its own arms, and arithmetic on literals to its operands.
    fn settle_literal_arm(&mut self, id: hir::ExprId, ty: &Ty, others: &str) {
        if !matches!(ty, Ty::Int(_) | Ty::Float(_)) || !self.hir.ty(id).is_untyped_literal() {
            return;
        }
        let value = match self.hir.kind(id) {
            hir::ExprKind::Int(v) => Some(*v),
            hir::ExprKind::Float(_) => None,
            hir::ExprKind::Unary { op: UnaryOp::Neg, operand } => {
                let operand = *operand;
                match self.hir.kind(operand) {
                    // Checked as the negative number it is: `-128` fits in `i8`.
                    hir::ExprKind::Int(v) => {
                        let v = -*v;
                        self.hir.set_expr_type(operand, ty.clone());
                        Some(v)
                    }
                    _ => {
                        self.settle_literal_arm(operand, ty, others);
                        None
                    }
                }
            }
            hir::ExprKind::Binary { lhs, rhs, .. } => {
                let (lhs, rhs) = (*lhs, *rhs);
                self.settle_literal_arm(lhs, ty, others);
                self.settle_literal_arm(rhs, ty, others);
                None
            }
            hir::ExprKind::Block(b) => {
                let b = *b;
                self.settle_literal_block(b, ty, others);
                None
            }
            hir::ExprKind::If { then, else_branch, .. } => {
                let (then, other) = (*then, *else_branch);
                self.settle_literal_block(then, ty, others);
                if let Some(b) = other {
                    self.settle_literal_block(b, ty, others);
                }
                None
            }
            _ => return,
        };
        if let (Some(v), Ty::Int(it)) = (value, ty) {
            let (lo, hi) = it.range(self.cx.ws.target.pointer_bits());
            if v < lo || v > hi {
                let n = it.name();
                self.cx.error_help(
                    codes::LITERAL_OUT_OF_RANGE,
                    self.hir.span(id),
                    format!("`{v}` does not fit in `{n}`, the type of the other {others}"),
                    format!("outside the range of `{n}`"),
                    format!("valid values are {lo} to {hi}"),
                );
            }
        }
        self.hir.set_expr_type(id, ty.clone());
    }

    fn settle_literal_block(&mut self, b: BlockId, ty: &Ty, others: &str) {
        if let Some(tail) = self.hir.block_tail(b) {
            self.settle_literal_arm(tail, ty, others);
        }
    }

    /// The element's value when `init`, checked as `c`, reads one by indexing a type with
    /// `Index`: the element's type for plain data, and for anything else DZ0402, said of
    /// `who`, and `Ty::Error`: an element is not the function's to reset, as an array's or a
    /// slice's is not (spec §6.4, T-0589). `None` for anything that is not such a read. A `let` with no
    /// type takes it (D-0140), and so does an `if` or `switch` arm whose value nothing gives
    /// a type, so `if k { xs[0] } else { 4 }` is the element, as over an array (T-0493).
    fn read_element(&mut self, init: &Expr, c: &Checked, who: &str) -> Option<Ty> {
        let indexed = matches!(&init.kind, ExprKind::Index { index, .. }
            if !matches!(index.kind, ExprKind::Range { .. }));
        let through_index = matches!(self.hir.kind(c.id),
            hir::ExprKind::Call { callee: hir::Callee::Method { name, .. }, .. }
                if name == "index" || name == "index_mut");
        let Ty::Ref { inner, .. } = &c.ty else { return None };
        if !indexed || !through_index {
            return None;
        }
        let element = (**inner).clone();
        if element.is_wildcard() || self.cx.table.plain(&element) {
            return Some(element);
        }
        let t = self.cx.name_of(&element);
        let mut d = Diagnostic::error(
            codes::MOVE_OUT_OF_BORROW,
            format!(
                "{who} would move a `{t}` out of an element, which is not the function's to reset"
            ),
        )
        .at(self.cx.file, init.span, "the element belongs to the container")
        .with_help(
            "a value is moved only out of something the function owns, since the source is \
             reset to its defaults (spec §6.4): refer to the element with `&`, or `&mut` to \
             change it, write `.clone()` where a copy is wanted, or `take(&mut …)` to move it \
             out and leave its defaults",
        );
        if let Some(file) = self.cx.map.try_get(self.cx.file) {
            let s = init.span;
            if file.text().get(s.start as usize..s.end as usize).is_some() {
                let edit = dz_diag::Edit {
                    file: self.cx.file,
                    span: Span::new(s.start as usize, s.start as usize),
                    text: "&".to_owned(),
                };
                d = d.with_suggestion("refer to it with `&`", vec![edit]);
            }
        }
        self.cx.diags.push(d);
        Some(Ty::Error)
    }

    fn suggest_reference(&mut self, name: &Ident) {
        let Some(file) = self.cx.map.try_get(self.cx.file) else { return };
        let s = name.span;
        if file.text().get(s.start as usize..s.end as usize) != Some(name.name.as_str()) {
            return;
        }
        let edit = dz_diag::Edit {
            file: self.cx.file,
            span: Span::new(s.start as usize, s.start as usize),
            text: "&".to_owned(),
        };
        if let Some(d) = self.cx.diags.iter_mut().last() {
            d.fix = Some(dz_diag::Fix {
                title: format!("refer to it with `&{}`", name.name),
                edits: vec![edit],
                certain: false,
                revises_fix: false,
            });
        }
    }

    /// One binding of a `for`: `e` copies what it names, `&e` refers to it, `&mut e` refers
    /// to it and may write (spec §10.4).
    fn bind_for(&mut self, b: &ForBinding, item: &ForItem) -> Option<LocalId> {
        let name = match &b.pat.kind {
            PatKind::Ident(i) => Some(i),
            PatKind::Wild => None,
            PatKind::Tuple(_) => {
                self.cx.error_help(
                    codes::BAD_BINDING,
                    b.pat.span,
                    "a `for` names the parts of a tuple element without parentheses",
                    "parenthesised",
                    "write `for a, b in xs` (spec §10.4)",
                );
                return None;
            }
            PatKind::Error => return None,
        };
        let ty = match (b.mode, item) {
            (BindMode::Value, ForItem::Value(t)) => t.clone(),
            (BindMode::Value, ForItem::Place { ty, .. }) => {
                // A value that is not plain is copied only by `.clone()`, never by a
                // binding; an array the function owns is consumed instead (D-0106).
                // `_` binds nothing, so it copies nothing.
                if name.is_some() && !ty.is_wildcard() && !self.cx.table.plain(ty) {
                    let t = self.cx.name_of(ty);
                    let n = name.map_or("e".to_owned(), |i| i.name.clone());
                    self.cx.error_help(
                        codes::IMPLICIT_COPY,
                        b.span,
                        format!("`{n}` would be a copy of a `{t}`, which is not plain data"),
                        "a copy of each element",
                        format!(
                            "refer to each element with `&{n}`, and write `{n}.clone()` where a \
                             copy is wanted (spec §6.3, §10.4, D-0106)"
                        ),
                    );
                    if let Some(i) = name {
                        self.suggest_reference(i);
                    }
                    Ty::Error
                } else {
                    ty.clone()
                }
            }
            (BindMode::Ref | BindMode::RefMut, ForItem::Value(t)) => {
                if !t.is_wildcard() {
                    let shown = self.cx.name_of(t);
                    let n = name.map_or("e".to_owned(), |i| i.name.clone());
                    self.cx.error_help(
                        codes::BAD_BINDING,
                        b.span,
                        format!(
                            "each pass yields a value of type `{shown}`, with nothing to refer to"
                        ),
                        format!("`{}` needs a place", b.mode.prefix().trim_end()),
                        format!(
                            "write `{n}`: a range, a consuming loop and an iterator whose `get` \
                             returns a value all hand out values (spec §10.4)"
                        ),
                    );
                    Ty::Error
                } else {
                    // The element was already reported; bind as asked, so writes in the body
                    // are not reported a second time (invariant 6).
                    Ty::reference(b.mode == BindMode::RefMut, Ty::Error)
                }
            }
            (BindMode::Ref, ForItem::Place { ty, .. }) => Ty::reference(false, ty.clone()),
            (BindMode::RefMut, ForItem::Place { ty, writable: true }) => {
                Ty::reference(true, ty.clone())
            }
            (BindMode::RefMut, ForItem::Place { ty, writable: false }) => {
                if !ty.is_wildcard() {
                    self.cx.error_help(
                        codes::NOT_MUTABLE,
                        b.span,
                        "cannot refer to these elements with `&mut`",
                        "the sequence is read-only here",
                        "declare it `let mut`, pass it as `&mut` or `[]mut T`, or use an \
                         iterator whose `get` returns `&mut` (spec §10.4)",
                    );
                }
                // Bound as asked, so the writes in the body are not each reported again:
                // the mistake is here, once (invariant 6).
                Ty::reference(true, ty.clone())
            }
        };
        name.map(|i| self.bind(&i.name, ty, false, LocalKind::Binding, b.pat.span))
    }

    /// `for a, b, c in xs`: one binding per part of a tuple element (spec §10.4). A part
    /// that is itself a reference — an ECS query's `(Entity, &Button, &mut State)` — is a
    /// place of its own; the rest are places only if the tuple is.
    fn bind_tuple(&mut self, f: &ForStmt, item: ForItem) -> Vec<Option<LocalId>> {
        let (tuple, writable) = match &item {
            ForItem::Value(t) => (t.clone(), None),
            ForItem::Place { ty, writable } => (ty.clone(), Some(*writable)),
        };
        let parts = match &tuple {
            Ty::Tuple(parts) if parts.len() == f.bindings.len() => parts.clone(),
            other => {
                if !other.is_wildcard() {
                    let shown = self.cx.name_of(other);
                    let n = f.bindings.len();
                    let (label, help) = match other {
                        Ty::Tuple(parts) => (
                            format!("{n} names for {} parts", parts.len()),
                            format!("name each part once: the element is `{shown}` (spec §10.4)"),
                        ),
                        _ => (
                            "not a tuple".to_owned(),
                            "several names take apart a tuple element; for a pass count write \
                             `for i, e in xs.indexed()` (spec §10.4)"
                                .to_owned(),
                        ),
                    };
                    let span = f.bindings[0].span.to(f.bindings[n - 1].span);
                    self.cx.error_help(
                        codes::BAD_BINDING,
                        span,
                        format!("cannot take a `{shown}` apart into {n} names"),
                        label,
                        help,
                    );
                }
                return f
                    .bindings
                    .iter()
                    .map(|b| self.bind_for(b, &ForItem::Value(Ty::Error)))
                    .collect();
            }
        };
        f.bindings
            .iter()
            .zip(parts)
            .map(|(b, part)| {
                let part_item = match (part, writable) {
                    (Ty::Ref { mutable, inner }, _) => {
                        ForItem::Place { ty: (*inner).clone(), writable: mutable }
                    }
                    (t, Some(w)) => ForItem::Place { ty: t, writable: w },
                    (t, None) => ForItem::Value(t),
                };
                self.bind_for(b, &part_item)
            })
            .collect()
    }

    /// `for i, e in xs.indexed()`: a pass count, then the element (spec §10.4).
    fn bind_indexed(&mut self, f: &ForStmt, item: ForItem) -> Vec<Option<LocalId>> {
        if f.bindings.len() != 2 {
            let n = f.bindings.len();
            let span = f.bindings[0].span.to(f.bindings[n - 1].span);
            self.cx.error_help(
                codes::BAD_BINDING,
                span,
                format!("`indexed()` yields a pass count and an element, but {n} names are given"),
                "expected two names",
                "write `for i, e in xs.indexed()` (spec §10.4)",
            );
            return f
                .bindings
                .iter()
                .map(|b| self.bind_for(b, &ForItem::Value(Ty::Error)))
                .collect();
        }
        let counter = &f.bindings[0];
        if counter.mode != BindMode::Value {
            self.cx.error_help(
                codes::BAD_BINDING,
                counter.span,
                "the pass count is a value",
                "nothing to refer to",
                "write the counter without `&` (spec §10.4)",
            );
        }
        let count = self.bind_for(
            &ForBinding { mode: BindMode::Value, ..counter.clone() },
            &ForItem::Value(Ty::Int(IntTy::Usize)),
        );
        vec![count, self.bind_for(&f.bindings[1], &item)]
    }

    /// Bind a pattern, returning the locals it introduced in source order. `None` is a
    /// `_`, which binds nothing but still occupies its position.
    fn bind_pattern(
        &mut self,
        p: &Pat,
        ty: &Ty,
        mutable: bool,
        kind: LocalKind,
    ) -> Vec<Option<LocalId>> {
        match &p.kind {
            PatKind::Ident(i) => {
                vec![Some(self.bind(&i.name, ty.clone(), mutable, kind, p.span))]
            }
            PatKind::Tuple(elems) => match ty {
                Ty::Tuple(parts) if parts.len() == elems.len() => {
                    let parts = parts.clone();
                    let mut out = Vec::new();
                    for (e, t) in elems.iter().zip(&parts) {
                        out.extend(self.bind_pattern(e, t, mutable, kind));
                    }
                    out
                }
                _ => {
                    if !ty.is_wildcard() {
                        let t = self.cx.name_of(ty);
                        let n = elems.len();
                        self.cx.error(
                            codes::TYPE_MISMATCH,
                            p.span,
                            format!("cannot destructure `{t}` into {n} bindings"),
                            "not a tuple of the right size",
                        );
                    }
                    let mut out = Vec::new();
                    for e in elems {
                        out.extend(self.bind_pattern(e, &Ty::Error, mutable, kind));
                    }
                    out
                }
            },
            PatKind::Wild | PatKind::Error => vec![None],
        }
    }

    fn require_bool(&mut self, t: &Ty, span: Span, what: &str) {
        if t.is_wildcard() || matches!(t, Ty::Bool) {
            return;
        }
        let name = self.cx.name_of(t);
        self.cx.error_help(
            codes::CONDITION_NOT_BOOL,
            span,
            format!("`{what}` needs a `bool`, found `{name}`"),
            format!("this is `{name}`"),
            "there is no truthiness in Dazzle — compare explicitly, e.g. `x != 0` or \
             `p != null` (spec §10.1)",
        );
    }

    /// A fallible call must be consumed in the statement it appears in; discarding a `T?`
    /// is a warning (spec §9.7).
    fn check_unused(&mut self, t: &Ty, e: &Expr) {
        // An `or` clause has already consumed it. A block, an `if` and a `switch` have
        // already checked their own last statements, where the unconsumed call is; asking
        // again here reported one call once per enclosing block (invariant 6).
        if matches!(
            e.kind,
            ExprKind::Or { .. }
                | ExprKind::Block(_)
                | ExprKind::Unsafe(_)
                | ExprKind::If(_)
                | ExprKind::Switch(_)
        ) {
            return;
        }
        // A statement with no effect is a mistake, whatever its type: one diagnostic for it,
        // not this one and a discarded `T?`'s warning at the same place (invariant 6). One
        // whose expression is already wrong has had its error.
        if !matches!(t, Ty::Error) && has_no_effect(e) {
            let (label, help) = match (&e.kind, t) {
                (ExprKind::Path(_), Ty::Fn { .. }) => (
                    "this names a function and does not call it",
                    "to call it, add its arguments in parentheses: `name(…)` (spec §10.8)",
                ),
                _ => (
                    "this is worked out and thrown away",
                    "keep its value, `let name = …`, or remove the statement (spec §10.8)",
                ),
            };
            self.cx.error_help(
                codes::STATEMENT_HAS_NO_EFFECT,
                e.span,
                "this statement does nothing",
                label,
                help,
            );
            return;
        }
        match t {
            Ty::Fallible(_) => {
                self.cx.error_help(
                    codes::UNUSED_RESULT,
                    e.span,
                    "fallible call not consumed",
                    "this may fail, and the failure is discarded",
                    "add an `or` clause: `or return` to propagate, `or <value>` to fall \
                     back, or `or ignore` to drop it deliberately (spec §9.7)",
                );
            }
            Ty::Optional(_) => {
                let name = self.cx.name_of(t);
                self.cx.diags.push(
                    dz_diag::Diagnostic::warning(codes::UNUSED_RESULT, format!("unused `{name}`"))
                        .at(self.cx.file, e.span, "this may be absent, and that is discarded"),
                );
            }
            _ => {}
        }
    }

    // --- places and mutability --------------------------------------------

    /// Report if `e` is not something that can be assigned to.
    fn require_mutable(&mut self, e: &Expr) {
        self.parallel_write(e);
        if self.refuse_const_member(e) {
            return;
        }
        if let ExprKind::Field { base, .. } = &e.kind {
            if is_source_location(&self.expr_quiet(base)) {
                self.cx.error_help(
                    codes::NOT_MUTABLE,
                    e.span,
                    "cannot assign to a field of a `SourceLocation`",
                    "a location's fields are read-only",
                    "a `SourceLocation` names where code is, a constant of the program: take \
                     another with `#location` (spec §12.7)",
                );
                return;
            }
        }
        match self.place_mutability(e) {
            Some(true) => {}
            Some(false) => {
                let (desc, help) = self.describe_place(e);
                self.cx.error_help(
                    codes::NOT_MUTABLE,
                    e.span,
                    format!("cannot assign to {desc}"),
                    "not mutable",
                    help,
                );
            }
            None => {
                self.cx.error(
                    codes::NOT_MUTABLE,
                    e.span,
                    "cannot assign to this expression",
                    "not a place",
                );
            }
        }
    }

    /// `Some(mutable)` when `e` denotes a place, `None` when it is a value.
    fn place_mutability(&mut self, e: &Expr) -> Option<bool> {
        match &e.kind {
            ExprKind::Path(p) if p.segments.len() == 1 => {
                let name = &p.segments[0].name.name;
                match self.local(name) {
                    // A `&mut T` cannot be pointed elsewhere, so assigning to one writes
                    // through it — `for &mut e in xs { e += 1 }` (spec §5.2, §10.4).
                    // A view struct's reference field, unqualified, is the same (6.7).
                    Some(Local { ty: Ty::Ref { mutable, .. }, .. }) => Some(*mutable),
                    // A closure writing a name around it captures it as `&mut`, which the
                    // name must allow (spec §7.8).
                    Some(&Local { slot: Slot::Capture(k), mutable, .. }) => {
                        if !self.asking_mutability {
                            self.capture_written(k, e.span);
                        }
                        Some(mutable)
                    }
                    Some(l) => Some(l.mutable),
                    // A `static` is a variable, written inside `unsafe` (§7.7); a
                    // module-level `const` is never assignable.
                    None => Some(self.static_root(e).is_some()),
                }
            }
            ExprKind::Path(_) if self.static_root(e).is_some() => Some(true),
            // Through a pointer, mutability comes from the pointer, not the binding.
            ExprKind::Deref(inner) => match self.expr_quiet(inner) {
                Ty::Ptr { mutable, .. } | Ty::OwnPtr { mutable, .. } => Some(mutable),
                _ => Some(false),
            },
            ExprKind::Field { base, .. } => {
                // A view struct's reference field is written through, as the reference
                // allows, whatever holds it (spec 5.2, 6.7).
                if let Ty::Ref { mutable, .. } = self.expr_quiet(e) {
                    return Some(mutable);
                }
                let base_ty = self.expr_quiet(base);
                // A location is a constant of the program (spec §12.7).
                if is_source_location(&base_ty) {
                    return Some(false);
                }
                match &base_ty {
                    Ty::Ptr { mutable, .. }
                    | Ty::OwnPtr { mutable, .. }
                    | Ty::Ref { mutable, .. } => Some(*mutable),
                    _ => self.place_mutability(base),
                }
            }
            ExprKind::Index { base, .. } => {
                let base_ty = self.expr_quiet(base);
                match &base_ty {
                    Ty::Ptr { mutable, .. }
                    | Ty::OwnPtr { mutable, .. }
                    | Ty::Ref { mutable, .. } => Some(*mutable),
                    // A slice is a view, so its own binding says nothing about its
                    // elements: writability is in the type (spec §5.3, §18.22).
                    Ty::Slice { mutable, .. } => Some(*mutable),
                    // A fixed array *is* the value, so it follows the binding.
                    _ => self.place_mutability(base),
                }
            }
            _ => None,
        }
    }

    /// The help for writing a parameter that is not `mut`: the fix is in the signature, not
    /// in a `let mut` (spec §7.2).
    fn param_write_help(&self, name: &str) -> Option<String> {
        let local = self.local(name)?;
        let Slot::Local(id) = local.slot else { return None };
        // A reference or pointer is made writable by its type, and `self` by `&mut self`;
        // only a parameter taken by value is made writable by `mut`.
        let by_value = name != "self"
            && !matches!(local.ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. });
        (by_value && self.hir.local_kind(id) == LocalKind::Param && !local.mutable).then(|| {
            format!(
                "a parameter is written only when it is `mut`: declare it as `mut {name}` in \
                 the signature (spec §7.2)"
            )
        })
    }

    /// The help for writing through a `for` or `case` binding that was not bound to write:
    /// the fix is in the binding, not in a `let mut` (spec §10.3, §10.4).
    fn binding_write_help(&self, name: &str) -> Option<String> {
        if let Some(help) = self.param_write_help(name) {
            return Some(help);
        }
        let local = self.local(name)?;
        let Slot::Local(id) = local.slot else { return None };
        if self.hir.local_kind(id) != LocalKind::Binding {
            return None;
        }
        if self.if_let_bindings.contains(&id) {
            return Some(format!(
                "`{name}` is a copy of the value, or a read-only reference to it; bind it as \
                 `if let &mut {name}` to change the value where it lives (spec §9.4)"
            ));
        }
        Some(match local.ty.peeled() {
            Ty::Variant(..) => format!(
                "`{name}` is a copy of the payload, or a read-only reference to it; bind it as \
                 `&mut {name}` to change the payload itself (spec §10.3)"
            ),
            _ => format!(
                "`{name}` is a copy of the element, or a read-only reference to it; bind it as \
                 `&mut {name}` to change the element itself (spec §10.4)"
            ),
        })
    }

    /// The help for writing through a view's `&mut` field that was reached through a `&`,
    /// when `e` is, or reaches through, such a field (spec §5.2, D-0096).
    fn read_only_view_help(&self, e: &Expr) -> Option<String> {
        let field = match &e.kind {
            ExprKind::Path(p) if p.segments.len() == 1 => {
                let name = &p.segments[0].name.name;
                let is_field = matches!(
                    self.local(name),
                    Some(Local { slot: Slot::SelfField { .. }, mutable: false, .. })
                );
                (is_field && self.read_only_fields.contains(name)).then(|| name.clone())
            }
            ExprKind::Field { name, .. } if self.read_only_views.contains(&e.span) => {
                Some(name.name.clone())
            }
            _ => None,
        };
        if let Some(field) = field {
            return Some(format!(
                "`{field}` is a `&mut` reached through a `&`, so it reads as `&`: nothing \
                 reachable through a `&` is written. Take `&mut self`, or a `&mut`, to write \
                 through it (spec §5.2)"
            ));
        }
        match &e.kind {
            ExprKind::Field { base, .. } | ExprKind::Index { base, .. } => {
                self.read_only_view_help(base)
            }
            _ => None,
        }
    }

    fn describe_place(&mut self, e: &Expr) -> (String, String) {
        if let Some(help) = self.read_only_view_help(e) {
            return ("memory behind a read-only reference".to_owned(), help);
        }
        match &e.kind {
            ExprKind::Path(p) if p.segments.len() == 1 => {
                let name = p.segments[0].name.name.clone();
                let local = self.local(&name).map(|l| (l.slot, l.ty.clone()));
                if let Some(help) = self.binding_write_help(&name) {
                    (format!("`{name}`"), help)
                } else if let Some((Slot::SelfField { .. }, _)) = local {
                    (format!("field `{name}`"), SELF_FIELD_HELP.to_owned())
                } else if name == "self" && local.is_some() {
                    ("`self`".to_owned(), SELF_FIELD_HELP.to_owned())
                } else if let Some((_, Ty::Ref { mutable: false, .. })) = local {
                    (format!("`{name}`"), self.read_only_ref_help(e))
                } else if local.is_some() {
                    (
                        format!("`{name}`"),
                        format!("declare it as `let mut {name}` to allow assignment"),
                    )
                } else {
                    (
                        format!("`{name}`"),
                        "constants and functions cannot be assigned to".to_owned(),
                    )
                }
            }
            ExprKind::Deref(ptr) => self.through_read_only_pointer(ptr),
            ExprKind::Field { base, name, .. } => match self.expr_quiet(base).peeled_refs() {
                Ty::Ptr { mutable: false, .. } | Ty::OwnPtr { mutable: false, .. } => {
                    self.through_read_only_pointer(base)
                }
                Ty::Ref { mutable: false, .. } => {
                    (format!("field `{}`", name.name), self.read_only_ref_help(base))
                }
                // A value: the fault is with whatever holds it, a local that is not `mut`,
                // `self` in a `&self` method, or a reference further back (T-0459).
                _ => {
                    let (_, help) = self.describe_place(base);
                    (format!("field `{}`", name.name), help)
                }
            },
            ExprKind::Index { base, .. } => match self.expr_quiet(base) {
                Ty::Ptr { mutable: false, .. } | Ty::OwnPtr { mutable: false, .. } => {
                    self.through_read_only_pointer(base)
                }
                Ty::Slice { mutable: false, elem } => {
                    let elem = self.cx.name_of(&elem);
                    (
                        "an element of a read-only slice".to_owned(),
                        format!(
                            "`[]{elem}` is a read-only view; write `[]mut {elem}` to allow \
                             assignment through it (spec §5.3)"
                        ),
                    )
                }
                // A fixed array is a value, so the fault is with whatever holds it.
                _ => self.describe_place(base),
            },
            _ => ("this".to_owned(), "not a mutable place".to_owned()),
        }
    }

    /// Is this member access a C array member of an imported struct (spec §15.2)?
    /// Whether a member of `base`, of type `base_ty`, is part of one of an imported C
    /// union's members: `u.b`, or `u.key.down` (spec §15.2, T-0380). A pointer or a
    /// reference leads to another object, whose own members decide.
    fn in_c_union(&mut self, base: &Expr, base_ty: &Ty) -> bool {
        let union = base_ty
            .peeled_refs()
            .named()
            .and_then(|sym| self.cx.table.struct_sig(sym))
            .is_some_and(|s| s.is_union);
        if union {
            return true;
        }
        match (&base.kind, base_ty) {
            (_, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. }) => false,
            (ExprKind::Field { base: inner, .. }, _) => {
                let inner_ty = self.expr_quiet(inner);
                self.in_c_union(inner, &inner_ty)
            }
            _ => false,
        }
    }

    fn is_c_array_member(&self, base_ty: &Ty, field_ty: &Ty) -> bool {
        matches!(field_ty, Ty::Array { .. })
            && base_ty.peeled().named().is_some_and(|sym| {
                self.cx.ws.module(self.cx.res.symbol(sym).module).foreign.is_some()
            })
    }

    /// The imported `const` member place `e` is, or is a part of, by its name: `k.k`, or
    /// `k.inner.x` where `inner` is one. A place reached through a reference or a pointer
    /// is another object, whose own members decide.
    fn const_member(&mut self, e: &Expr) -> Option<String> {
        match &e.kind {
            ExprKind::Field { base, name, .. } => {
                let base_ty = self.expr_quiet(base);
                let own = base_ty.peeled().named().and_then(|sym| {
                    let sig = self.cx.table.struct_sig(sym)?;
                    sig.fields.iter().find(|f| f.name == name.name && f.read_only).map(|_| ())
                });
                if own.is_some() {
                    return Some(name.name.clone());
                }
                match base_ty {
                    Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. } => None,
                    _ => self.const_member(base),
                }
            }
            ExprKind::Index { base, .. } => match self.expr_quiet(base) {
                Ty::Array { .. } => self.const_member(base),
                _ => None,
            },
            _ => None,
        }
    }

    /// Refuses a write to an imported `const` member, which C++ makes undefined (spec
    /// §15.2, T-0384): `true` where it did.
    fn refuse_const_member(&mut self, e: &Expr) -> bool {
        let Some(name) = self.const_member(e) else { return false };
        self.cx.error_help(
            codes::CONST_MEMBER_WRITE,
            e.span,
            format!("`{name}` is `const` in the header, so it cannot be written"),
            "a `const` member",
            "a literal sets it, as C++'s aggregate initialisation does; writing it afterwards \
             is undefined in C++, so build a new value instead (spec §15.2)",
        );
        true
    }

    /// A constant written to an imported bit-field must fit its width, as one written to
    /// an integer must fit the integer (spec §15.2, T-0382): C would truncate it, and warn.
    /// A value known only as the program runs is truncated, as C does.
    fn check_bitfield_constant(&mut self, field: &crate::FieldSig, value: &Expr) {
        let w = field.bit_width;
        let Ty::Int(it) = &field.ty else { return };
        if w == 0 || w >= 64 {
            return;
        }
        let Some(n) = self.cx.const_int(value) else { return };
        let (lo, hi) = if it.is_signed() {
            (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1)
        } else {
            (0, (1i128 << w) - 1)
        };
        if n < lo || n > hi {
            let name = &field.name;
            self.cx.error_help(
                codes::LITERAL_OUT_OF_RANGE,
                value.span,
                format!("`{n}` does not fit in `{name}`, a {w}-bit field"),
                format!("outside the range of a {w}-bit {}", it.name()),
                format!("valid values are {lo} to {hi} (spec §15.2)"),
            );
        }
    }

    /// The imported bit-field place `e` is, with its declaration, where it is one.
    fn bitfield_of(&mut self, e: &Expr) -> Option<crate::FieldSig> {
        let ExprKind::Field { base, name, .. } = &e.kind else { return None };
        let base_ty = self.expr_quiet(base);
        let sym = base_ty.peeled().named()?;
        let sig = self.cx.table.struct_sig(sym)?;
        sig.fields.iter().find(|f| f.name == name.name && f.bit_width > 0).cloned()
    }

    /// The name of the imported member with no address `e` reads, when it reads one: a C
    /// bit-field, or any member of a packed C++ class (spec §15.2, T-0383).
    ///
    /// A place inside such a member by value has no address either, and is named by it: an
    /// element of a packed array member, `o.xs[1]`, or a member of a packed class member,
    /// `o.inner.v`, at the same byte (T-0399). Not through a reference or pointer, whose
    /// pointee is aligned.
    fn bitfield_name(&mut self, e: &Expr) -> Option<String> {
        let (base, name) = match &e.kind {
            ExprKind::Field { base, name, .. } => (base, Some(name)),
            ExprKind::Index { base, .. } => (base, None),
            _ => return None,
        };
        let base_ty = self.expr_quiet(base);
        if let Some(name) = name {
            let own = base_ty.peeled().named().and_then(|sym| self.cx.table.struct_sig(sym));
            if let Some(sig) = own {
                let hit = sig
                    .fields
                    .iter()
                    .find(|f| f.name == name.name && (f.bitfield || sig.packed))
                    .map(|f| f.name.clone());
                if hit.is_some() {
                    return hit;
                }
            }
        }
        if matches!(base_ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
            return None;
        }
        self.bitfield_name(base)
    }

    /// `DZ0706` where `recv`, a method call's receiver, is a member with no address: a
    /// bit-field, or a member of a packed C++ class, or a place inside one. A method is handed
    /// its receiver's address, `self` being a reference (T-0399). Reading the member by
    /// value stays allowed, so the help says to copy it out.
    fn refuse_unaddressable_receiver(&mut self, place: &Expr) {
        let Some(name) = self.bitfield_name(place) else { return };
        let (what, why) = if self.bitfield_of(place).is_some() {
            ("is a C bit-field", "what it names is a few bits inside another member")
        } else {
            (
                "is a member of a packed C++ class",
                "it may sit at a byte its type's alignment does not allow, which no reference \
                 may point at",
            )
        };
        self.cx.error_help(
            codes::BITFIELD_ADDRESS,
            place.span,
            format!("`{name}` {what}, so it has no address"),
            "a method call takes its address",
            format!(
                "copy it into a local first and call the method on the local; {why} (spec §15.2)"
            ),
        );
    }

    /// A write through a `^T`, which promises its pointee is only read (spec §5.2, §18.37).
    /// The help for writing through `e`, a `&T`: nothing is written through one, so the
    /// fix is where the reference came from, the signature for a parameter and the call
    /// that handed it out for anything else (spec §5.2, T-0459).
    fn read_only_ref_help(&mut self, e: &Expr) -> String {
        let pointee = match self.expr_quiet(e) {
            Ty::Ref { inner, .. } => self.cx.name_of(&inner),
            other => self.cx.name_of(&other),
        };
        let named = match &e.kind {
            ExprKind::Path(p) if p.segments.len() == 1 => Some(p.segments[0].name.name.clone()),
            _ => None,
        };
        let slot = named.as_deref().and_then(|n| self.local(n)).map(|l| l.slot);
        let param =
            matches!(slot, Some(Slot::Local(id)) if self.hir.local_kind(id) == LocalKind::Param);
        match named {
            Some(name) if matches!(slot, Some(Slot::SelfField { .. })) => format!(
                "the field `{name}` is a `&{pointee}`, and nothing is written through a `&`: \
                 declare it `&mut {pointee}` (spec §5.2)"
            ),
            Some(name) if param => format!(
                "`{name}` is a `&{pointee}`, and nothing is written through a `&`: take it as \
                 `&mut {pointee}` (spec §5.2)"
            ),
            Some(name) => format!(
                "`{name}` is a `&{pointee}`, and nothing is written through a `&`: get a \
                 `&mut {pointee}` instead, as `get_mut` hands out through a `&mut` where \
                 `get` hands out a `&` (spec §5.2)"
            ),
            None => format!(
                "this is a `&{pointee}`, and nothing is written through a `&`: get a `&mut \
                 {pointee}` instead, as `get_mut` hands out through a `&mut` where `get` \
                 hands out a `&` (spec §5.2)"
            ),
        }
    }

    fn through_read_only_pointer(&mut self, ptr: &Expr) -> (String, String) {
        let t = self.expr_quiet(ptr);
        let n = self.cx.name_of(&t);
        (
            "memory behind a read-only pointer".to_owned(),
            format!("`{n}` is only read through; a `^mut` pointer allows writing (spec §5.2)"),
        )
    }

    /// `construct` and `destroy` write the place they are given (spec §14.3), so it has to
    /// be one that may be written — `m_data[i]` through an `own ^mut T`, not through a `^T`.
    fn require_writable(&mut self, e: &Expr, what: &str) {
        self.parallel_write(e);
        if self.place_mutability(e) == Some(false) {
            let (desc, help) = self.describe_place(e);
            self.cx.error_help(
                codes::NOT_MUTABLE,
                e.span,
                format!("`{what}` cannot write to {desc}"),
                "not writable",
                help,
            );
        }
    }

    /// Type of an expression without emitting diagnostics or keeping nodes, for place
    /// analysis. The expression has already been checked once; this is a second look.
    fn expr_quiet(&mut self, e: &Expr) -> Ty {
        self.probe(e, None)
    }

    /// [`Self::expr_quiet`] in a context that wants `want`, which is what a literal takes
    /// its type from.
    fn expr_quiet_as(&mut self, e: &Expr, want: &Ty) -> Ty {
        self.probe(e, Some(want))
    }

    fn probe(&mut self, e: &Expr, want: Option<&Ty>) -> Ty {
        let before = self.cx.diags.len();
        let reported = self.unsafe_reported.len();
        let mark = self.hir.mark();
        let t = self.expr(e, want).ty;
        self.hir.rollback(mark);
        self.cx.diags.truncate(before);
        // A probe that ran before the real check must not use up its diagnostic.
        self.unsafe_reported.truncate(reported);
        t
    }

    // --- expressions ------------------------------------------------------

    /// Check `e`, then apply the one rule that needs both a type and a place.
    ///
    /// Coercing a fixed array to a `[]mut T` hands out write access to the array's
    /// elements, so the array itself has to be writable — a question `assignable` cannot
    /// answer, because it sees types and not places (spec §5.3, §18.22). Every context
    /// that supplies an expected type goes through here, so the rule is stated once.
    ///
    /// The other coercion that needs a node is reading a `&T` where a `T` is wanted: it
    /// copies the referent (spec §5.2, §18.35). Made explicit as a `Deref` so flow sees the
    /// read — and reports `DZ0402` when `T` is move-only — and codegen sees the copy.
    /// Whether `expected` is a `const &str` or a `(const &str)?`, where text that never dies
    /// keeps its type (spec §5.3, T-0611).
    fn wants_const_str(&self, expected: Option<&Ty>) -> bool {
        match expected.map(|t| self.subst(t)) {
            Some(Ty::ConstStr) => true,
            Some(Ty::Optional(inner)) => *inner == Ty::ConstStr,
            _ => false,
        }
    }

    fn expr(&mut self, e: &Expr, expected: Option<&Ty>) -> Checked {
        // Standing as a statement is the statement's outermost expression's, read by the
        // kinds that ask (`value_wanted`, `or`): anything else clears it, so it never reaches
        // what is inside, as `return unsafe { n[0] } == 0`'s block once was told (T-0731).
        if !matches!(
            e.kind,
            ExprKind::Block(_)
                | ExprKind::Unsafe(_)
                | ExprKind::If(_)
                | ExprKind::Switch(_)
                | ExprKind::Or { .. }
        ) {
            self.stmt_position = false;
        }
        let mut checked = self.expr_inner(e, expected);
        // A `const &str` read where no `const &str` is wanted is a plain `str`: one C++ type,
        // so nothing converts, and every operation on text applies (spec §5.3). Where a place
        // of it is written, its type is kept (`assign`, `&mut`).
        // A `(const &str)?` wants one too, which becomes its optional (T-0611).
        if checked.ty == Ty::ConstStr && !self.wants_const_str(expected) {
            self.hir.set_expr_type(checked.id, Ty::Str);
            checked.ty = Ty::Str;
        }
        // And static C text a borrowed C string (T-0112).
        if checked.ty == Ty::ConstCStr
            && !matches!(expected.map(|t| self.subst(t)), Some(Ty::ConstCStr | Ty::RawCStr))
        {
            self.hir.set_expr_type(checked.id, Ty::CStr);
            checked.ty = Ty::CStr;
        }
        // So is a static table a read-only slice (§5.3, T-0110).
        if let Ty::ConstSlice(elem) = checked.ty.clone() {
            if !matches!(expected.map(|t| self.subst(t)), Some(Ty::ConstSlice(_))) {
                let read = Ty::Slice { mutable: false, elem };
                self.hir.set_expr_type(checked.id, read.clone());
                checked.ty = read;
            }
        }
        if let Some(exp) = expected {
            let (want, got) = (self.subst(exp), self.subst(&checked.ty));
            // A `T?` is filled from a `T` later, where the value is wrapped, so the read has
            // to look inside it: `return m` into a `Movie?` reads a `Movie` (spec §9.1).
            let value = match &want {
                Ty::Optional(v) => (**v).clone(),
                other => other.clone(),
            };
            // Not an array a slice is wanted of, which a reference lends as one when it may
            // (`assignable`) and which a read would move: `&names` for a `&mut []String` is a
            // `&` where a `&mut` is wanted, not a copy of the array (T-0581).
            let lends_array = matches!(&value, Ty::Slice { .. })
                && matches!(&got, Ty::Ref { inner, .. } if matches!(&**inner, Ty::Array { .. }));
            if let Ty::Ref { inner, .. } = &got {
                // Or the optional itself, read whole: `return r` from a `&i32?` into an
                // `i32?` (T-0701), which the value's type alone never fits.
                if !want.is_wildcard()
                    && !lends_array
                    && !assignable(&want, &got)
                    && (assignable(&value, inner) || assignable(&want, inner))
                {
                    return self.hir.expr(
                        e.span,
                        (**inner).clone(),
                        hir::ExprKind::Deref(checked.id),
                    );
                }
            }
            if let (Ty::Slice { mutable: true, .. }, Ty::Array { .. }) =
                (&self.subst(exp), &self.subst(&checked.ty))
            {
                if self.place_mutability(e) == Some(false) {
                    let (desc, _) = self.describe_place(e);
                    let want = self.cx.name_of(exp);
                    self.cx.error_help(
                        codes::NOT_MUTABLE,
                        e.span,
                        format!("cannot view {desc} as `{want}`"),
                        "this array is not writable",
                        "a `[]mut T` may be written through, so the array behind it must be \
                         mutable — declare it with `let mut` (spec §5.3)",
                    );
                }
            }
        }
        checked
    }

    fn expr_inner(&mut self, e: &Expr, expected: Option<&Ty>) -> Checked {
        match &e.kind {
            ExprKind::Int(text) => {
                let value = parse_int_literal(text).unwrap_or(0);
                let mut ty = Ty::IntLit;
                // A suffix types the literal whatever the context wants; a context that wants
                // something else reports a mismatch where it is checked (spec §2.5).
                let suffix = crate::literal_suffix_type(text);
                if let Some(Ty::Float(f)) = suffix {
                    return self.mk(e, Ty::Float(f), hir::ExprKind::Float(value as f64));
                }
                let context = match suffix {
                    Some(t) => Some(t),
                    None => expected.map(|t| self.subst(t)),
                };
                if let (Some(exp), Some(v)) = (context, parse_int_literal(text)) {
                    if let Ty::Int(i) = exp {
                        let (lo, hi) = i.range(self.cx.ws.target.pointer_bits());
                        if v < lo || v > hi {
                            let n = i.name();
                            self.cx.error_help(
                                codes::LITERAL_OUT_OF_RANGE,
                                e.span,
                                format!("`{v}` does not fit in `{n}`"),
                                format!("outside the range of `{n}`"),
                                format!("valid values are {lo} to {hi}"),
                            );
                            ty = Ty::Error;
                        } else {
                            ty = Ty::Int(i);
                        }
                    } else if let Ty::Float(f) = exp {
                        // An integer literal in a float context is a float (spec §2.5).
                        return self.mk(e, Ty::Float(f), hir::ExprKind::Float(value as f64));
                    }
                }
                self.mk(e, ty, hir::ExprKind::Int(value))
            }
            ExprKind::Float(text) => {
                let ty = match (crate::literal_suffix_type(text), expected.map(|t| self.subst(t))) {
                    (Some(t), _) => t,
                    (None, Some(Ty::Float(f))) => Ty::Float(f),
                    _ => Ty::FloatLit,
                };
                self.mk(e, ty, hir::ExprKind::Float(parse_float_literal(text)))
            }
            // A string literal is a `cstr` wherever a `cstr` is wanted: it already sits in
            // static storage with a zero after its last byte, so nothing is copied and C++
            // sees the literal itself (spec §5.3, §18.39).
            ExprKind::Str(text) => {
                let ty = match expected.map(|t| self.subst(t)) {
                    Some(t @ (Ty::CStr | Ty::ConstCStr | Ty::RawCStr)) => t,
                    // And the C string of a `(&cstr)?`, which becomes its optional (T-0712).
                    Some(Ty::Optional(t)) if *t == Ty::CStr => Ty::CStr,
                    // And a `const &str` wherever one is wanted, or a `(const &str)?`: it
                    // never dies (spec §5.3, T-0611).
                    _ if self.wants_const_str(expected) => Ty::ConstStr,
                    _ => Ty::Str,
                };
                let kind = hir::ExprKind::Str(decode_string_literal(text));
                self.mk(e, ty, kind)
            }
            ExprKind::RawStr(text) => {
                let ty = match expected.map(|t| self.subst(t)) {
                    Some(t @ (Ty::CStr | Ty::ConstCStr | Ty::RawCStr)) => t,
                    Some(Ty::Optional(t)) if *t == Ty::CStr => Ty::CStr,
                    _ if self.wants_const_str(expected) => Ty::ConstStr,
                    _ => Ty::Str,
                };
                let kind = hir::ExprKind::Str(decode_raw_string_literal(text));
                self.mk(e, ty, kind)
            }
            ExprKind::Char(text) => {
                let c = decode_string_literal(text).chars().next().unwrap_or('\0');
                self.mk(e, Ty::Char, hir::ExprKind::Char(c))
            }
            ExprKind::Bool(b) => self.mk(e, Ty::Bool, hir::ExprKind::Bool(*b)),
            // `null` where a reference or nothing is wanted: that is `none` now, as for every
            // optional (T-0323). Said with a fix, as every lookup written for `^T` meets it.
            ExprKind::Null if matches!(expected, Some(Ty::Optional(r)) if matches!(**r, Ty::Ref { .. } | Ty::Str | Ty::Slice { .. })) =>
            {
                let x = self.cx.name_of(expected.unwrap_or(&Ty::Error));
                let edit =
                    dz_diag::Edit { file: self.cx.file, span: e.span, text: "none".to_owned() };
                let d = Diagnostic::error(
                    codes::TYPE_MISMATCH,
                    format!("`{x}` is empty when it is `none`, not `null`"),
                )
                .at(self.cx.file, e.span, "`none` for an optional")
                .with_help(
                    "a reference or nothing is an optional like any other, `none` when there is \
                     nothing; `null` is a C pointer's, `^T` (spec §9.4, T-0323)",
                )
                .with_fix("write `none`", vec![edit]);
                self.cx.diags.push(d);
                self.mk(e, expected.cloned().unwrap_or(Ty::Error), hir::ExprKind::NoneOpt)
            }
            ExprKind::Null => {
                // Text that may be absent is the text pointer, so `null` is its empty case
                // (spec §5.6): the same value as an empty optional.
                if let Some(t) = expected.map(|t| self.subst(t)) {
                    if view_pointer(&t) {
                        return self.mk(e, t, hir::ExprKind::NoneOpt);
                    }
                }
                let ty = match expected.map(|t| self.subst(t)) {
                    Some(t @ (Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::RawCStr)) => t,
                    // An empty `Rc`, `Weak` or `Box` — the handle's default (spec §14.5).
                    Some(t) if self.nullable(&t, e.span).is_some() => t,
                    _ => Ty::ptr(true, Ty::Error),
                };
                self.mk(e, ty, hir::ExprKind::Null)
            }
            ExprKind::None => {
                let ty = match expected.map(|t| self.subst(t)) {
                    Some(t @ Ty::Optional(_)) => t,
                    // `none` only means something where a `T?` is wanted (spec §9.1).
                    _ => match &self.ret {
                        Ty::Optional(inner) => Ty::Optional(inner.clone()),
                        _ => {
                            self.cx.error_help(
                                codes::NO_CONTEXT_FOR_LITERAL,
                                e.span,
                                "`none` needs an optional type here",
                                "nothing here expects a `T?`",
                                "`none` is the empty case of `T?` (spec §9.1)",
                            );
                            Ty::Error
                        }
                    },
                };
                // Text and a slice that may be absent are `(&str)?` and `(&[]T)?`, empty when they
                // are `none` as every optional is; `null` was their pointer spelling's (T-0323).
                self.mk(e, ty, hir::ExprKind::NoneOpt)
            }
            ExprKind::Path(p) => self.path_expr(p, e, expected),
            // Every call that takes an argument by name consumes it before getting here.
            ExprKind::Named { name, value } => {
                self.cx.error_help(
                    codes::BAD_NAMED_ARG,
                    name.span,
                    format!("`{}` is passed by name, and nothing here takes it", name.name),
                    "not a parameter passed by name",
                    "only a call of a function, a method or a constructor takes an argument by \
                     name: pass this one by position (spec §7.2)",
                );
                // Reported once: an error type matches whatever the argument was wanted as.
                self.expr(value, None);
                self.mk(e, Ty::Error, hir::ExprKind::Error)
            }
            ExprKind::Tuple(elems) if self.has_tuple_spread(elems) => {
                self.tuple_with_spread(e, elems, expected)
            }
            ExprKind::Tuple(elems) => {
                let checked: Vec<Checked> = match expected.map(|t| self.subst(t)) {
                    Some(Ty::Tuple(want)) if want.len() == elems.len() => {
                        elems.iter().zip(&want).map(|(x, w)| self.expr(x, Some(w))).collect()
                    }
                    _ => elems.iter().map(|x| self.expr(x, None)).collect(),
                };
                let mut tys: Vec<Ty> = checked.iter().map(|c| c.ty.defaulted()).collect();
                // An array where the tuple is wanted to hold a slice is one there, as an
                // array's element is: `(1, &[2, 3])` as an `(i32, &[]i32)` (T-0771).
                if let Some(Ty::Tuple(want)) = expected.map(|t| self.subst(t)) {
                    if want.len() == tys.len() {
                        for (ty, want) in tys.iter_mut().zip(want) {
                            if crate::lift::makes_slice(&want, ty) && assignable(&want, ty) {
                                *ty = want;
                            }
                        }
                    }
                }
                let parts = checked.iter().map(|c| c.id).collect();
                self.mk(e, Ty::Tuple(tys), hir::ExprKind::Tuple(parts))
            }
            ExprKind::Ref { mutable, expr } => {
                // What the reference is wanted to point at is the operand's context, so
                // `map.get(&7)` on a `HashMap<u8, …>` settles the literal as a `u8` (§2.5).
                let wanted = match expected {
                    Some(Ty::Ref { inner, .. }) | Some(Ty::Ptr { inner, .. }) => {
                        Some((**inner).clone())
                    }
                    // `&[1, 2]` where a `&[]u32` is wanted is two `u32`s, as `[1, 2]` is
                    // there: the literal reads its element type from the slice (T-0764).
                    Some(want) if matches!(expr.kind, ExprKind::ArrayLit(_)) => {
                        Some(self.subst(want)).filter(|t| matches!(t, Ty::Slice { .. }))
                    }
                    _ => None,
                };
                // Through a `&mut`, a `const &str` place is written, so it keeps its type.
                let inner = if *mutable && wanted.is_none() {
                    self.expr_inner(expr, None)
                } else {
                    self.expr(expr, wanted.as_ref())
                };
                if *mutable {
                    self.require_mutable(expr);
                }
                // A bit-field is a few bits inside a larger member: C++ has no pointer or
                // reference to one, so neither has Dazzle (spec §15.2). A member of a packed
                // class may sit at any byte, and a reference to it would be misaligned.
                if let Some(name) = self.bitfield_name(expr) {
                    let (what, help) = if self.bitfield_of(expr).is_some() {
                        (
                            "is a C bit-field",
                            "read it or assign it directly; what it names is a few bits inside \
                             another member (spec §15.2)",
                        )
                    } else {
                        (
                            "is a member of a packed C++ class",
                            "read it or assign it directly; it may sit at a byte its type's \
                             alignment does not allow, which no reference may point at \
                             (spec §15.2)",
                        )
                    };
                    self.cx.error_help(
                        codes::BITFIELD_ADDRESS,
                        e.span,
                        format!("`{name}` {what}, so it has no address"),
                        "cannot be referenced",
                        help,
                    );
                }
                // `&` of a reference refers to what that reference does, as reading through
                // it would (§5.2): there is no reference to a reference, so `&mut list[i]`,
                // whose `index_mut` already returns one, is a `&mut T`.
                let pointee = match inner.ty.defaulted() {
                    Ty::Ref { inner: to, .. } => (*to).clone(),
                    t => t,
                };
                let ty = Ty::Ref { mutable: *mutable, inner: Rc::new(pointee) };
                self.mk(
                    e,
                    ty,
                    hir::ExprKind::Ref { mutable: *mutable, place: inner.id, temporary: false },
                )
            }
            ExprKind::Deref(inner) => {
                let c = self.expr(inner, None);
                let ty = match &c.ty {
                    Ty::Ptr { inner: i, .. } | Ty::OwnPtr { inner: i, .. } => {
                        self.require_unsafe(e.span, "dereferencing a `^T`");
                        // A handle has no size here, so there is no value to read out of
                        // the pointer (spec §15.2, §18.40).
                        if self.cx.table.is_opaque(i) {
                            let n = self.cx.name_of(i);
                            self.cx.error_help(
                                codes::OPAQUE_BY_VALUE,
                                e.span,
                                format!("`{n}` cannot be read out of a pointer"),
                                "its size is unknown here",
                                format!(
                                    "its header only declares `{n}`, so it is a handle: pass \
                                     the `^{n}` on, and let the library's own functions work \
                                     on what it points at (spec §15.2)"
                                ),
                            );
                            Ty::Error
                        } else {
                            (**i).clone()
                        }
                    }
                    t if t.is_wildcard() => Ty::Error,
                    t => {
                        let n = self.cx.name_of(t);
                        self.cx.error_help(
                            codes::NOT_DEREFERENCEABLE,
                            e.span,
                            format!("`{n}` cannot be dereferenced"),
                            "not a pointer",
                            "postfix `^` dereferences a `^T`; `.` already reaches through \
                             pointers on its own (spec §5.2)",
                        );
                        Ty::Error
                    }
                };
                self.mk(e, ty, hir::ExprKind::Deref(c.id))
            }
            // `move` is gone (D-0106): a value that is not plain moves wherever it is used by
            // value, so `move(x)` is `x`, and reads on as that once reported.
            ExprKind::Move(inner) => {
                self.move_removed(e, inner);
                self.expr(inner, expected)
            }
            ExprKind::Unary { op, operand } => {
                // `-128` for an `i8` is one literal, whose range is checked as a whole: the
                // `128` alone does not fit, and checking it first rejected the most negative
                // value of every signed type (spec §2.5).
                if *op == UnaryOp::Neg {
                    if let ExprKind::Int(text) = &operand.kind {
                        let want = match crate::literal_suffix_type(text) {
                            Some(t) => Some(t),
                            None => expected.map(|t| self.subst(t)),
                        };
                        if let (Some(Ty::Int(i)), Some(v)) = (want, parse_int_literal(text)) {
                            let (lo, hi) = i.range(self.cx.ws.target.pointer_bits());
                            if -v < lo || -v > hi {
                                let n = i.name();
                                self.cx.error_help(
                                    codes::LITERAL_OUT_OF_RANGE,
                                    e.span,
                                    format!("`-{v}` does not fit in `{n}`"),
                                    format!("outside the range of `{n}`"),
                                    format!("valid values are {lo} to {hi}"),
                                );
                                return self.mk(e, Ty::Error, hir::ExprKind::Int(-v));
                            }
                            return self.mk(e, Ty::Int(i), hir::ExprKind::Int(-v));
                        }
                    }
                }
                let c = self.expr(operand, expected);
                let t = c.ty.clone();
                // `-v` on a struct is its `Neg` implementation (spec §11.2).
                if *op == UnaryOp::Neg && self.needs_operator_trait(t.peeled()) {
                    if let Some(call) = self.operator_call("Neg", "neg", &c, None, None, e.span) {
                        return call;
                    }
                    self.operator_needs_trait("-", t.peeled(), "Neg", e.span);
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                }
                let ty = match op {
                    UnaryOp::Not => {
                        self.require_bool(&t, operand.span, "`!`");
                        Ty::Bool
                    }
                    UnaryOp::Neg => {
                        if !t.is_wildcard() && !t.is_numeric() {
                            let n = self.cx.name_of(&t);
                            self.cx.error(
                                codes::INVALID_OPERANDS,
                                e.span,
                                format!("`-` cannot be applied to `{n}`"),
                                "not a numeric type",
                            );
                            Ty::Error
                        } else {
                            t
                        }
                    }
                    UnaryOp::BitNot => {
                        if !t.is_wildcard() && !t.is_integral() {
                            let n = self.cx.name_of(&t);
                            self.cx.error(
                                codes::INVALID_OPERANDS,
                                e.span,
                                format!("`~` cannot be applied to `{n}`"),
                                "not an integer type",
                            );
                            Ty::Error
                        } else {
                            t
                        }
                    }
                };
                self.mk(e, ty, hir::ExprKind::Unary { op: *op, operand: c.id })
            }
            ExprKind::Binary { op, lhs, rhs } => self.binary(*op, lhs, rhs, e, expected),
            ExprKind::Cast { expr, ty } => {
                let target = self.cx.lower_type(ty);
                let target = self.subst(&target);
                // `"x" as cstr`: a literal is typed by what it is cast to (spec §18.39). Only
                // for `cstr`, so a numeric literal still meets its cast as `{integer}`.
                let hint = matches!(target, Ty::CStr).then_some(&target);
                let mark = self.hir.mark();
                let from = self.expr(expr, hint);
                if matches!(target, Ty::Char) && !self.integer_as_char(&from.ty, expr, e.span) {
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                }
                if !self.builtin_cast(&from.ty, &target, e.span) {
                    return self.written_as(expr, from, mark, &target, e);
                }
                // Reinterpreting what a pointer points at is the whole of what makes a
                // pointer cast dangerous (spec §5.2, §10.6).
                if matches!(from.ty, Ty::Ptr { .. } | Ty::OwnPtr { .. })
                    && matches!(target, Ty::Ptr { .. })
                {
                    self.require_unsafe(e.span, "a pointer cast");
                }
                self.mk(e, target, hir::ExprKind::Cast { operand: from.id, explicit: true })
            }
            ExprKind::Range { start, end, inclusive } => {
                // Whether this range is a `for`'s head, asked before its bounds are checked,
                // so a range inside one of them is not taken for the head.
                let head = std::mem::take(&mut self.endless_head) == Some(e.span);
                // `for t in 1..20` with `t` wanted as a `u64` by its first use (T-0475).
                let found = self.literal_types.get(&(e.span.start, e.span.end)).cloned();
                let before = self.cx.diags.len();
                // `0..counts[0]`, a bound read from a list: a reference to a number is the
                // number, as an operator's operand is (spec §5.2, D-0132).
                let start = start.as_ref().map(|x| {
                    let c = self.expr(x, found.as_ref().map(|(t, _)| t));
                    self.read_operand(c, x)
                });
                let end = end.as_ref().map(|x| {
                    let c = self.expr(x, found.as_ref().map(|(t, _)| t));
                    self.read_operand(c, x)
                });
                if let Some((t, at)) = &found {
                    self.literal_typed_by_use(before, e.span, t, *at);
                }
                let (s, en) =
                    (start.as_ref().map(|c| c.ty.clone()), end.as_ref().map(|c| c.ty.clone()));
                let elem = match (s, en) {
                    (Some(a), Some(b)) => match join(&a, &b) {
                        Some(t) => t.defaulted(),
                        None => {
                            let (x, y) = (self.cx.name_of(&a), self.cx.name_of(&b));
                            self.cx.error(
                                codes::TYPE_MISMATCH,
                                e.span,
                                format!("range bounds differ: `{x}` and `{y}`"),
                                "both ends must have the same type",
                            );
                            Ty::Error
                        }
                    },
                    (Some(a), None) | (None, Some(a)) => a.defaulted(),
                    (None, None) => Ty::Int(IntTy::I32),
                };
                if !elem.is_wildcard() && !elem.is_integral() {
                    let n = self.cx.name_of(&elem);
                    self.cx.error(
                        codes::TYPE_MISMATCH,
                        e.span,
                        format!("a range needs integer bounds, found `{n}`"),
                        "not an integer",
                    );
                }
                // A range with no end is a `for`'s head or a cut (`slice_range`); anywhere
                // else it is a value, with no end to hold (T-0051).
                if end.is_none() && start.is_some() && !head {
                    self.cx.diags.push(
                        Diagnostic::error(
                            codes::RANGE_WITHOUT_END,
                            "a range with no end is not a value",
                        )
                        .at(self.cx.file, e.span, "this range has no end to hold")
                        .with_help(
                            "a range with no end is written only where its end is known: \
                             `for i in 5..`, which counts until the loop leaves, or `xs[5..]`, which \
                             ends at the length. Give this one an end, `5..n` (spec §10.4)",
                        ),
                    );
                }
                let kind = hir::ExprKind::Range {
                    start: start.map(|c| c.id),
                    end: end.map(|c| c.id),
                    inclusive: *inclusive,
                };
                self.mk(e, Ty::Range(Rc::new(elem)), kind)
            }
            ExprKind::Index { base, index }
                if matches!(index.kind, ExprKind::Range { inclusive: false, .. }) =>
            {
                let ExprKind::Range { start, end, .. } = &index.kind else { unreachable!() };
                self.slice_range(e, base, start.as_deref(), end.as_deref())
            }
            ExprKind::Index { base, index } => {
                let reached_into = std::mem::replace(&mut self.reaching_into, true);
                let b = self.expr(base, None);
                self.reaching_into = reached_into;
                // A literal index takes the type a user type's `Index` takes, when its
                // implementations agree on one: `grid[1]` on an `Index<i32>` is an `i32`
                // (spec §11.2). Anything else indexes with a `usize`.
                let mut want = Ty::Int(IntTy::Usize);
                // A user type's `Index` takes what its implementations say, any type (§11.2):
                // `grid[cell]` on an `Index<Cell>`. Which one, and whether any takes the index
                // given, is the operator's to say, below; the integer rule is for arrays,
                // slices and pointers (T-0687).
                let mut by_impl = false;
                if let Ty::Named { sym, .. } = b.ty.peeled_refs() {
                    if !matches!(self.cx.table.get(*sym), Some(ItemSig::Enum { .. })) {
                        let mut takes = self.assign_operands("Index", "index", &b.ty);
                        takes.extend(self.assign_operands("IndexMut", "index_mut", &b.ty));
                        takes.dedup();
                        by_impl = !takes.is_empty();
                        if let [one] = takes.as_slice() {
                            want = one.clone();
                        }
                    }
                }
                let i = self.expr(index, Some(&want));
                if !by_impl && !i.ty.is_wildcard() && !i.ty.is_integral() {
                    let n = self.cx.name_of(&i.ty);
                    self.cx.error(
                        codes::TYPE_MISMATCH,
                        index.span,
                        format!("an index must be an integer, found `{n}`"),
                        "not an integer",
                    );
                }
                if self.is_text(&b.ty) {
                    self.text_has_no_brackets(base.span, false);
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                }
                // `b[i]` on a user type is its `Index` — or, where the value may be written,
                // its `IndexMut` — which hands back a reference to the element (spec §11.2).
                if let Ty::Named { sym, .. } = b.ty.peeled_refs() {
                    if !matches!(self.cx.table.get(*sym), Some(ItemSig::Enum { .. })) {
                        let writable = match &b.ty {
                            Ty::Ref { mutable, .. } => *mutable,
                            _ => self.place_mutability(base) == Some(true),
                        };
                        if writable {
                            if let Some(c) = self.operator_call(
                                "IndexMut",
                                "index_mut",
                                &b,
                                Some(&i),
                                Some(index),
                                e.span,
                            ) {
                                return c;
                            }
                        }
                        if let Some(c) =
                            self.operator_call("Index", "index", &b, Some(&i), Some(index), e.span)
                        {
                            return c;
                        }
                        let n = self.cx.name_of(&b.ty);
                        self.cx.error_help(
                            codes::NOT_INDEXABLE,
                            base.span,
                            format!("`{n}` cannot be indexed"),
                            "no `Index` implementation",
                            format!("implement `Index` for `{n}`, and `IndexMut` to write through it (spec §11.2)"),
                        );
                        return self.mk(e, Ty::Error, hir::ExprKind::Error);
                    }
                }
                // Indexing a `^T` is pointer arithmetic, as in C: unchecked, since a pointer
                // carries no length. §8.3's own `m_data[i]` on an `own ^T` depends on it.
                // Kept out of `Ty::element` so that `for x in ptr` stays an error — a
                // pointer is indexable but it is not a sequence.
                let pointee = match b.ty.peeled_refs() {
                    Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. }
                        if !matches!(**inner, Ty::Array { .. } | Ty::Slice { .. }) =>
                    {
                        Some((**inner).clone())
                    }
                    _ => None,
                };
                if pointee.is_some() {
                    self.require_unsafe(e.span, "indexing a `^T`");
                }
                let ty = match pointee.as_ref().or(b.ty.element()) {
                    Some(t) => t.clone(),
                    None => {
                        if !b.ty.is_wildcard() {
                            let n = self.cx.name_of(&b.ty);
                            self.cx.error(
                                codes::NOT_INDEXABLE,
                                base.span,
                                format!("`{n}` cannot be indexed"),
                                "not an array or slice",
                            );
                        }
                        Ty::Error
                    }
                };
                self.mk(e, ty, hir::ExprKind::Index { base: b.id, index: i.id })
            }
            ExprKind::Field { base, name, .. } => {
                // Whether *this* access is reached into — `s.samples.len` — or taken as a
                // value. The base below is reached into either way (spec §15.2).
                let reached_into = std::mem::replace(&mut self.reaching_into, true);
                // `u.inner.n = 1` writes a part of `u.inner`, and `u.inner.n` reads only
                // `n`: what a C union's member check below asks about is the member read.
                let written = self.writing_member == Some(e.span);
                let reached = self.member_base == Some(e.span);
                let writing = self.writing_member.take();
                if written {
                    self.writing_member = Some(base.span);
                }
                let outer = self.member_base.replace(base.span);
                let called = self.method_callee.take() == Some(e.span);
                let b = self.expr(base, None);
                self.member_base = outer;
                self.writing_member = writing;
                self.reaching_into = reached_into;
                if called {
                    self.method_callee = Some(e.span);
                }
                if matches!(b.ty.peeled_refs(), Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
                    self.require_unsafe(e.span, "reaching through a `^T` with `.`");
                }
                let (ty, index) = self.field_type(&b.ty, name, base.span);
                // A C union's member is whatever was last written through any of them, so
                // reading one whose type not every bit pattern is, a `bool`, an enum, a
                // pointer, is undefined unless the program knows it was the one written
                // (spec §15.2, D-0041, T-0380). A number is safe to read: any bits are one.
                if !written
                    && !reached
                    && self.cx.table.has_invalid_values(&ty)
                    && self.in_c_union(base, &b.ty)
                {
                    let n = self.cx.name_of(&ty);
                    self.require_unsafe_because(
                        e.span,
                        &format!("reading `{}`, a `{n}` in a C union,", name.name),
                        format!(
                            "a `{n}` has bit patterns that are no value, and nothing records \
                             which member was written last. Wrap the read in `unsafe {{ … }}` \
                             where the program knows `{}` holds one; a number member is safe \
                             to read (spec §15.2)",
                            name.name
                        ),
                    );
                }
                // A view's `&mut` field reached through a `&` reads as `&` (spec §5.2).
                let ty = match read_only_view(&ty) {
                    Some(read_only) if self.reached_through_shared(base, &b.ty) => {
                        self.read_only_views.insert(e.span);
                        read_only
                    }
                    _ => ty,
                };
                // An imported C array member is a raw array in C++, which cannot be copied
                // or assigned as a whole — only indexed, iterated or pointed at (§15.2).
                if !reached_into && self.is_c_array_member(&b.ty, &ty) {
                    let n = self.cx.name_of(&ty);
                    self.cx.error_help(
                        codes::C_ARRAY_BY_VALUE,
                        e.span,
                        format!("`{}` is a C array member, so it is not a value here", name.name),
                        format!("a `{n}` in C cannot be copied"),
                        "index it, iterate it with `for`, or take `.ptr`; C has no way to \
                         copy or assign a whole array (spec §15.2)",
                    );
                }
                match index {
                    // Tuples are indexed by position, structs by field (spec §5.4).
                    Some(index) if matches!(b.ty.peeled(), Ty::Tuple(_)) => {
                        self.mk(e, ty, hir::ExprKind::TupleIndex { base: b.id, index })
                    }
                    Some(index) => self.mk(e, ty, hir::ExprKind::Field { base: b.id, index }),
                    // `.len` is the one successful member with no field index: the
                    // container knows its own length (spec §5.3). Every other `None` is a
                    // mistake `field_type` has already reported.
                    None if (name.name == "len" || name.name == "byte_len") && !ty.is_error() => {
                        self.mk(e, ty, hir::ExprKind::Len(b.id))
                    }
                    // `.ptr` is as writable as the view it comes from: a `[]mut T` or a
                    // writable array gives a `^mut T`, anything else a `^T` (spec §5.3).
                    None if name.name == "ptr" && !ty.is_error() => {
                        let writable = match (b.ty.peeled(), &b.ty) {
                            (Ty::Slice { mutable, .. }, _) | (_, Ty::Ref { mutable, .. }) => {
                                *mutable
                            }
                            _ => self.place_mutability(base) != Some(false),
                        };
                        let ty = match ty {
                            Ty::Ptr { inner, .. } => Ty::Ptr { mutable: writable, inner },
                            other => other,
                        };
                        self.mk(e, ty, hir::ExprKind::DataPtr(b.id))
                    }
                    None => self.mk(e, ty, hir::ExprKind::Error),
                }
            }
            ExprKind::Call { callee, args } => {
                let variant = match &callee.kind {
                    ExprKind::Path(p) => self.carried_variant_call(p, args, expected, e),
                    ExprKind::DotInfer { name, init: None } => {
                        self.carried_dot_call(name, args, expected, e)
                    }
                    _ => None,
                };
                match variant {
                    Some(c) => c,
                    None => self.call(callee, args, e),
                }
            }
            ExprKind::StructLit { path, fields } => {
                // `Shape::Circle{ … }` is a union value, not a struct: the path names a
                // variant, and `Shape::Circle` is not a type of its own (spec §7.5).
                if let Some((owner, index)) = self.union_variant_path(path) {
                    let args = self.variant_args(path, owner, expected, Some((index, fields)));
                    let kind = self.union_variant_literal(owner, &args, index, fields, e.span);
                    return self.mk(e, Ty::Named { sym: owner, args }, kind);
                }
                // `lower_path_type`, not `lower_type`: this is the type a path *names*,
                // not a type written in a declaration, and the by-value checks that
                // `lower_type` adds would report a literal of an abstract type twice —
                // once as "by value" and once as `struct_literal`'s better "cannot be
                // built" (spec §7.3, 18.32).
                let ty = self.cx.lower_path_type(path, path.span);
                let ty = self.subst(&ty);
                let kind = self.struct_literal(&ty, Some(path), fields, e.span);
                self.mk(e, ty, kind)
            }
            // `[1, 2, 3]` — an array of exactly this many elements (spec §5.3).
            ExprKind::ArrayLit(elems) => self.array_literal(elems, e, expected),
            // `.Variant{}` needs the expected type to know which type it belongs to.
            // A `.` whose name is missing, refused by the parser: typed as what is wanted, for
            // the editor's completion (T-0737), and said nothing more of.
            ExprKind::DotInfer { name, init: None } if name.name == "<error>" => {
                let want = match expected.map(|t| self.subst(t)) {
                    Some(Ty::Optional(inner)) => (*inner).clone(),
                    Some(t) => t,
                    None => Ty::Error,
                };
                self.mk(e, want, hir::ExprKind::Error)
            }
            ExprKind::DotInfer { name, init } => {
                let Some(want) = expected.map(|t| self.subst(t)) else {
                    self.cx.error_help(
                        codes::NO_CONTEXT_FOR_LITERAL,
                        e.span,
                        format!("cannot infer the type of `.{}`", name.name),
                        "no expected type here",
                        "annotate the binding, e.g. `let s: ButtonState = .Idle` (spec §7.3)",
                    );
                    if let Some(fields) = init {
                        for f in fields {
                            self.expr(&f.value, None);
                        }
                    }
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                };
                // Where a `T?` is wanted, `.Variant` is a `T`, which becomes the `T?` as any
                // value does (spec §7.4, §9.1, 18.53).
                let want = match want {
                    Ty::Optional(inner) => (*inner).clone(),
                    other => other,
                };
                // `.MAROON` where a `Color` is wanted is `Color::MAROON` (D-0175).
                if init.is_none() {
                    if let Some(c) = self.dot_const(&want, name, e.span) {
                        return c;
                    }
                }
                let kind = self.dot_infer(&want, name, init.as_deref(), e.span);
                self.mk(e, want, kind)
            }
            // `.{ x: 1, y: 2 }`: a literal of the type wanted (D-0175).
            ExprKind::DotLit(fields) => self.dot_literal(fields, e, expected),
            ExprKind::Closure(c) => self.closure(c, e, expected),
            ExprKind::Block(b) => {
                let wanted = self.value_wanted(expected);
                let c = self.block_valued(b, expected, wanted);
                // `{ let w = 2; w }`: the block's value stands for the literal-typed bindings
                // its last expression reads, so a type wanted of the block is wanted of them,
                // as of arithmetic (T-0627).
                if let Some(StmtKind::Expr(tail)) = b.stmts.last().map(|s| &s.kind) {
                    let reads = self.literal_reads_at(tail.span, false);
                    if wanted && !reads.is_empty() {
                        self.operand_reads.insert((e.span.start, e.span.end), reads);
                    }
                }
                let block = self.mk(e, c.ty, hir::ExprKind::Block(c.id));
                // `else { none }`: the block's value waits for its type with the `none`.
                if ty::is_pending_none(&block.ty) {
                    if let Some(scope) = self.pending_nones.last_mut() {
                        scope.push((block.id, e.span));
                    }
                }
                block
            }
            // Past checking, an `unsafe` block is an ordinary block: the permission it
            // grants is a compile-time fact, and nothing about it reaches C++ (spec §5.2).
            ExprKind::Unsafe(b) => {
                // Its value is wanted as a plain block's is: `let p = unsafe { q as ^u8 }`
                // wants it with no type written, and its last expression is no statement.
                let wanted = self.value_wanted(expected);
                self.unsafe_depth += 1;
                let c = self.block_valued(b, expected, wanted);
                self.unsafe_depth -= 1;
                self.hir.mark_unsafe(c.id);
                self.mk(e, c.ty, hir::ExprKind::Block(c.id))
            }
            ExprKind::If(i) => {
                // `if let name = value` (spec §9.4): `name` holds what `or` would produce
                // from the value — the `T` of a `T?`, or the `&mut T` of a `^T` — and exists
                // only in the `then` block.
                // Without an `else` there is no value, however the `if` is used.
                let wanted = self.value_wanted(expected) && i.else_branch.is_some();
                if wanted {
                    self.pending_nones.push(Vec::new());
                }
                // A condition already refused, `if a > b` with `a` and `b` of two types, is
                // the one error: arms that disagree because they are those same `a` and `b`,
                // as `max!(hp, "seven")`'s are, are not reported again (invariant 6).
                let mut cond_refused = false;
                let (head, then) = match &i.binding {
                    None => {
                        let before = self.cx.diags.len();
                        let cond = self.expr(&i.cond, Some(&Ty::Bool));
                        self.require_bool(&cond.ty, i.cond.span, "if");
                        cond_refused = self
                            .cx
                            .diags
                            .iter()
                            .skip(before)
                            .any(|d| matches!(d.severity, dz_diag::Severity::Error));
                        (Err(cond.id), self.block_valued(&i.then, expected, wanted))
                    }
                    Some(b) => {
                        let subject = self.expr(&i.cond, None);
                        let subject = match self.guarded_handle(&subject, &i.cond) {
                            Some((guarded, _, _)) => guarded,
                            None => subject,
                        };
                        let bound = match &subject.ty {
                            Ty::Optional(inner) => {
                                self.if_let_binding(b, &i.cond, inner, None, false)
                            }
                            // A reference to an optional — what `^T? or return` gives —
                            // reaches the optional it refers to (18.35).
                            Ty::Ref { mutable, inner } if matches!(**inner, Ty::Optional(_)) => {
                                let Ty::Optional(payload) = &**inner else { unreachable!() };
                                self.if_let_binding(b, &i.cond, payload, Some(*mutable), true)
                            }
                            Ty::Ptr { mutable, inner } | Ty::OwnPtr { mutable, inner } => {
                                self.if_let_binding(b, &i.cond, inner, Some(*mutable), true)
                            }
                            t if t.is_wildcard() => Ty::Error,
                            Ty::Fallible(_) => {
                                self.cx.error_help(
                                    codes::IF_LET_FALLIBLE,
                                    i.cond.span,
                                    "`if let` cannot take a fallible call",
                                    "this may fail with an `Error`",
                                    "`else` has no `Error` to hand over, so the failure would be \
                                     dropped unseen — handle it with `or` (spec §9.4)",
                                );
                                Ty::Error
                            }
                            t => {
                                let n = self.cx.name_of(t);
                                self.cx.error_help(
                                    codes::NOT_FALLIBLE,
                                    i.cond.span,
                                    format!("`if let` needs a `T?` or a `^T`, found `{n}`"),
                                    "this is always present",
                                    "`if let` takes the value out of something that may be \
                                     empty; for a `bool`, write a plain `if` (spec §9.4)",
                                );
                                Ty::Error
                            }
                        };
                        self.push();
                        let local = self.bind(
                            &b.name.name,
                            bound,
                            // With a pattern, the `mut` is its names', not the whole's.
                            b.mutable && b.pat.is_none(),
                            LocalKind::Binding,
                            b.name.span,
                        );
                        self.if_let_bindings.push(local);
                        // `if let (name, args) = …`: what was taken out is bound whole, then
                        // taken apart by a `let` of the pattern, as `let` takes one apart
                        // (spec §9.4, T-0455).
                        let then = match &b.pat {
                            Some(p) => {
                                let whole = Expr {
                                    span: b.name.span,
                                    kind: ExprKind::Path(Path {
                                        span: b.name.span,
                                        segments: vec![dz_ast::PathSegment {
                                            span: b.name.span,
                                            name: b.name.clone(),
                                            generics: Vec::new(),
                                        }],
                                    }),
                                };
                                let parts = Stmt {
                                    span: p.span,
                                    docs: Default::default(),
                                    kind: StmtKind::Let(dz_ast::LetStmt {
                                        span: p.span,
                                        mutable: b.mutable,
                                        pat: p.clone(),
                                        ty: None,
                                        init: Some(whole),
                                    }),
                                };
                                let mut then = i.then.clone();
                                then.stmts.insert(0, parts);
                                self.block_valued(&then, expected, wanted)
                            }
                            None => self.block_valued(&i.then, expected, wanted),
                        };
                        self.pop();
                        (Ok((local, subject.id)), then)
                    }
                };
                let (ty, else_branch) = match &i.else_branch {
                    Some(else_expr) => {
                        // Handed on to the `else` block or `else if`, which read it on entry.
                        self.stmt_position = !wanted;
                        let other = self.expr(else_expr, expected);
                        // The parser only ever produces a block or another `if` here, and
                        // both are single expressions, so the branch is one HIR block.
                        let block = self.hir.block(else_expr.span, vec![]);
                        let stmt = self.hir.stmt(else_expr.span, hir::StmtKind::Expr(other.id));
                        self.hir.set_block_stmts(block, vec![stmt]);
                        let ty = if cond_refused && join(&then.ty, &other.ty).is_none() {
                            Ty::Error
                        } else {
                            self.join_arms(&then.ty, &other.ty, else_expr.span, "if", wanted)
                        };
                        self.settle_literal_block(then.id, &ty, "arms");
                        self.settle_literal_arm(other.id, &ty, "arms");
                        (ty, Some(block))
                    }
                    // Without an `else` an `if` cannot produce a value.
                    None => (Ty::Void, None),
                };
                let kind = match head {
                    Err(cond) => hir::ExprKind::If { cond, then: then.id, else_branch },
                    Ok((binding, operand)) => {
                        hir::ExprKind::IfLet { binding, operand, then: then.id, else_branch }
                    }
                };
                let c = self.mk(e, ty, kind);
                self.settle_pending_nones(wanted, c, e.span)
            }
            ExprKind::Switch(s) => self.switch(s, e, expected),
            ExprKind::Or { expr, clause } => self.or_expr(expr, clause, e, expected),
            ExprKind::Return(v) => {
                if let Some(clause) = self.or_blocks.last_mut() {
                    clause.returns.get_or_insert(e.span);
                }
                self.refuse_return_in_base_init(e.span);
                self.leaves_pass(e.span, "return", None);
                let ret = self.ret.clone();
                let mut value = None;
                match v {
                    Some(expr) => {
                        // `return .Default{}` from a `-> ButtonState?` returns the success
                        // case, so the leading dot infers from the `T`, not the `T?` (spec
                        // §7.4, §9.1).
                        let want = match (&ret, &expr.kind) {
                            (Ty::Optional(inner), ExprKind::DotInfer { .. }) => (**inner).clone(),
                            _ => ret.clone(),
                        };
                        let c = self.expr(expr, Some(&want));
                        value = Some(c.id);
                        let t = c.ty;
                        if let Some(seen) = &mut self.body_returns {
                            seen.push(t.clone());
                        }
                        // `return error(...)` is the failure case of a `!->` function
                        // (spec §9.1); its payload is `Never`, so it unifies with any
                        // success type and only the signature has to be checked.
                        if let Ty::Fallible(_) = &t {
                            if !self.fallible {
                                self.cx.error_help(
                                    codes::TRY_OUTSIDE_FALLIBLE,
                                    expr.span,
                                    "this function cannot fail",
                                    "there is nowhere for this error to go",
                                    "mark the signature fallible by writing `!->` in place of `->` (spec §9.1)",
                                );
                            }
                        } else {
                            // Returning a plain `T` from a `T?` function is the success
                            // case — there is no wrapping step (spec §9.1).
                            let target = match &ret {
                                Ty::Optional(inner) if !assignable(&ret, &t) => (**inner).clone(),
                                other => other.clone(),
                            };
                            self.expect(&target, &t, expr.span);
                            // `return [1, 2, 3]` from a `-> []i32` is the same certain
                            // dangle as storing one (§5.3). Returning a slice of a *local*
                            // array dangles too, but that needs escape analysis to see,
                            // and §1.1 leaves it to the programmer as with a stale `^T`.
                            self.reject_temporary_slice(&target, expr, &t);
                        }
                    }
                    None => {
                        if !matches!(ret, Ty::Void | Ty::Error) {
                            let n = self.cx.name_of(&ret);
                            self.cx.error(
                                codes::TYPE_MISMATCH,
                                e.span,
                                format!("this function returns `{n}`"),
                                "`return` needs a value here",
                            );
                        }
                    }
                }
                self.mk(e, Ty::Never, hir::ExprKind::Return(value))
            }
            ExprKind::Break { label } => {
                let target = self.loop_jump(label.as_ref(), e.span, true);
                self.mk(e, Ty::Never, hir::ExprKind::Break(target))
            }
            ExprKind::Continue { label } => {
                let target = self.loop_jump(label.as_ref(), e.span, false);
                self.mk(e, Ty::Never, hir::ExprKind::Continue(target))
            }
            ExprKind::Intrinsic { name, args } if FORMAT_MACROS.contains(&name.name.as_str()) => {
                self.format_macro(e, name, args)
            }
            ExprKind::Intrinsic { name, args }
                if matches!(name.name.as_str(), "load" | "load_bytes") =>
            {
                self.load(e, name, args)
            }
            ExprKind::Intrinsic { name, args } => {
                let args = args.iter().map(|a| self.expr(a, None).id).collect();
                // spec §12.7
                let ty = match name.name.as_str() {
                    "line" | "column" => Ty::Int(IntTy::U32),
                    "file" | "function" | "module" | "expr_text" => Ty::Str,
                    "location" => Ty::Builtin(dz_hir::ty::BuiltinTy::SourceLocation),
                    "placement" => self.placement(e.span),
                    _ => Ty::Error,
                };
                let kind = hir::ExprKind::Intrinsic { name: name.name.clone(), args };
                self.mk(e, ty, kind)
            }
            // Invocations are expanded before checking; one still here failed to expand, and
            // its expansion said why (spec §12.11).
            ExprKind::MacroCall(_) | ExprKind::Error => self.mk(e, Ty::Error, hir::ExprKind::Error),
        }
    }

    /// `#load("path")`, a file's text as a `const &str`, or `#load_bytes("path")`, its bytes
    /// as a `const &[]u8` (spec §12.7, T-0441). The driver read the file before checking
    /// (`SourceMap::loaded`); the C holds its bytes, so it costs nothing at run time.
    fn load(&mut self, e: &Expr, name: &dz_ast::Ident, args: &[Expr]) -> Checked {
        let text = name.name == "load";
        let ty = if text { Ty::ConstStr } else { Ty::ConstSlice(Rc::new(Ty::Int(IntTy::U8))) };
        let literal = match args {
            [a] if matches!(a.kind, ExprKind::Str(_) | ExprKind::RawStr(_)) => Some(a),
            _ => None,
        };
        let Some(path) = literal else {
            let span = args.first().map_or(e.span, |a| a.span);
            self.cx.error_help(
                codes::LOAD_NOT_LITERAL,
                span,
                format!("`#{}` takes the path of a file, as one string literal", name.name),
                "not a string literal",
                format!(
                    "write the path out: `#{}(\"data/file.txt\")`, from the directory of this \
                     source file; it is read when the program is built (spec §12.7)",
                    name.name
                ),
            );
            for a in args {
                self.expr(a, None);
            }
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };
        let arg = self.expr(path, Some(&Ty::ConstStr)).id;
        let written = match &path.kind {
            ExprKind::RawStr(t) => crate::decode_raw_string_literal(t),
            ExprKind::Str(t) => crate::decode_string_literal(t),
            _ => String::new(),
        };
        // Where it was looked for, a note of its own: the directory it is read from is the
        // one mistake this cannot show at the literal.
        let looked = |at: &std::path::Path| {
            format!("looked for at {}", at.display().to_string().replace('\\', "/"))
        };
        let ok = match self.cx.map.loaded(self.cx.file, path.span.start) {
            Some(dz_span::Loaded { bytes: Ok(bytes), path: at }) => {
                if text && std::str::from_utf8(bytes).is_err() {
                    let d = Diagnostic::error(
                        codes::LOAD_NOT_UTF8,
                        format!("`{written}` is not UTF-8 text"),
                    )
                    .at(self.cx.file, path.span, "`#load` reads text")
                    .with_note(looked(at))
                    .with_help("`#load_bytes` reads any file, as a `const &[]u8` (spec §12.7)");
                    self.cx.diags.push(d);
                    false
                } else {
                    true
                }
            }
            Some(dz_span::Loaded { bytes: Err(why), path: at }) => {
                let d = Diagnostic::error(
                    codes::LOAD_UNREADABLE,
                    format!("cannot read `{written}`: {why}"),
                )
                .at(self.cx.file, path.span, "this file")
                .with_note(looked(at))
                .with_help(
                    "a path is read from the directory of the source file that names it \
                     (spec §12.7)",
                );
                self.cx.diags.push(d);
                false
            }
            // Not read: a pipeline that checks without the driver's `load::read`.
            None => {
                self.cx.error(
                    codes::LOAD_UNREADABLE,
                    path.span,
                    "this file was not read before the program was checked",
                    "this file",
                );
                false
            }
        };
        if !ok {
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        }
        self.mk(e, ty, hir::ExprKind::Intrinsic { name: name.name.clone(), args: vec![arg] })
    }

    /// Push the node the checker just decided on, tagged with its source expression.
    /// A closure (spec §7.8, D-0112): its body checked as a function's, in an arena of its
    /// own, with every name around it in scope as a capture. What the body uses of them is
    /// captured by reference, `&` where it only reads and `&mut` where it writes, and the
    /// closure's value is a `view fn` holding a reference to each.
    fn closure(&mut self, c: &dz_ast::Closure, e: &Expr, expected: Option<&Ty>) -> Checked {
        // A generic call inferring its type arguments asks what this closure returns: with no
        // result written, it is what the body's `return`s give, not the expected type's.
        let from_body = std::mem::take(&mut self.closure_ret_from_body) && c.ret.is_none();
        let wanted = match expected.map(|t| self.subst(t)) {
            Some(Ty::Fn { params, ret, kills, main_thread, .. }) => {
                Some((params, ret, kills, main_thread))
            }
            _ => None,
        };
        let mut params = Vec::new();
        for (i, p) in c.params.iter().enumerate() {
            let given = wanted.as_ref().and_then(|w| w.0.get(i).cloned());
            let ty = match (&p.ty, given) {
                (Some(t), _) => self.cx.lower_type(t),
                (None, Some(t)) => t,
                (None, None) => {
                    self.cx.error_help(
                        codes::CLOSURE_PARAM_TYPE,
                        p.name.span,
                        format!("the type of `{}` is not known here", p.name.name),
                        "nothing says what this parameter is",
                        format!(
                            "a closure's parameters take their types from the `view fn` it is \
                             passed as; where there is none, write it: `fn({}: T)` (spec §7.8)",
                            p.name.name
                        ),
                    );
                    Ty::Error
                }
            };
            params.push(ty);
        }
        let (ret, fallible) = match (&c.ret, wanted.as_ref().map(|w| (*w.1).clone())) {
            (Some(t), _) => (self.cx.lower_type(t), c.fallible),
            (None, Some(Ty::Fallible(t))) => ((*t).clone(), true),
            (None, Some(t)) => (t, c.fallible),
            // Nothing says the result: it is none, as a function's with no `->`, unless a
            // parameter's type was not known either, when what the call gives is unknown too
            // and the mistake is reported once, there.
            (None, None) if params.contains(&Ty::Error) => (Ty::Error, c.fallible),
            (None, None) => (Ty::Void, c.fallible),
        };
        // Read from the body below; until then any `return` fits.
        let ret = if from_body { Ty::Error } else { ret };
        let (kills, main_thread) = match &wanted {
            Some((_, _, k, m)) => (k.clone(), *m),
            None => (ty::FnKills::none(), ty::MainThread(false)),
        };
        let fn_ty = Ty::Fn {
            params: params.clone(),
            ret: std::rc::Rc::new(if fallible { Ty::fallible(ret.clone()) } else { ret.clone() }),
            kills,
            main_thread,
            view: true,
        };

        // Every name in scope, as the closure may capture it. One scope holds them all, and
        // the parameters after them, which shadow any of the same name.
        let mut visible: HashMap<String, Local> = HashMap::new();
        for scope in &self.scopes {
            for (name, local) in scope {
                visible.insert(name.clone(), local.clone());
            }
        }
        let mut sources = Vec::new();
        let mut scope = HashMap::new();
        for (name, local) in visible {
            let k = sources.len();
            let span = match local.slot {
                Slot::Local(id) => Some(self.hir.local_span(id)),
                Slot::Capture(k) => self.closure_frames.last().and_then(|f| f.sources[k].span),
                Slot::SelfField { .. } => None,
            };
            let source =
                CaptureSource { name: name.clone(), slot: local.slot, ty: local.ty.clone(), span };
            sources.push(source);
            scope.insert(
                name,
                Local { ty: local.ty, mutable: local.mutable, slot: Slot::Capture(k) },
            );
        }

        let index = self.hir.closures.len();
        let owner = BodyOwner::Closure { parent: Box::new(self.hir.owner().clone()), index };
        let file = self.cx.file;
        let parent =
            std::mem::replace(&mut self.hir, BodyBuilder::new(owner, file, e.span, ret.clone()));
        self.closure_frames.push(ClosureFrame { sources, parent });
        let scopes = std::mem::replace(&mut self.scopes, vec![scope]);
        let saved_ret = std::mem::replace(&mut self.ret, ret);
        let saved_fallible = std::mem::replace(&mut self.fallible, fallible);
        let loops = std::mem::take(&mut self.loops);
        let self_local = self.self_local.take();
        let self_local_ty = self.self_local_ty.take();
        let unbound = std::mem::take(&mut self.unbound);
        let binding_prefix = std::mem::replace(&mut self.binding_prefix, false);
        let in_base_init = std::mem::replace(&mut self.in_base_init, false);
        let stmt_position = std::mem::replace(&mut self.stmt_position, false);
        let pending_nones = std::mem::take(&mut self.pending_nones);
        let or_blocks = std::mem::take(&mut self.or_blocks);
        let body_returns = std::mem::replace(&mut self.body_returns, from_body.then(Vec::new));

        for (p, ty) in c.params.iter().zip(&params) {
            self.bind(&p.name.name, ty.clone(), false, LocalKind::Param, p.name.span);
        }
        let root = self.block(&c.body, None).id;

        let returned = std::mem::replace(&mut self.body_returns, body_returns);
        let fn_ty = match returned {
            // The first `return` with a value says the result: `error(…)` gives none, and a
            // fallible call returned from a fallible closure gives its success type.
            Some(seen) => {
                let ret = seen
                    .into_iter()
                    .map(|t| match t {
                        Ty::Fallible(inner) => (*inner).clone(),
                        t => t,
                    })
                    .find(|t| !matches!(t, Ty::Never | Ty::Error))
                    .map(|t| t.defaulted())
                    .unwrap_or(Ty::Void);
                match fn_ty {
                    Ty::Fn { params, kills, main_thread, view, .. } => Ty::Fn {
                        params,
                        ret: std::rc::Rc::new(if fallible { Ty::fallible(ret) } else { ret }),
                        kills,
                        main_thread,
                        view,
                    },
                    other => other,
                }
            }
            None => fn_ty,
        };

        self.pending_nones = pending_nones;
        self.or_blocks = or_blocks;
        self.stmt_position = stmt_position;
        self.in_base_init = in_base_init;
        self.binding_prefix = binding_prefix;
        self.unbound = unbound;
        self.self_local_ty = self_local_ty;
        self.self_local = self_local;
        self.loops = loops;
        self.fallible = saved_fallible;
        self.ret = saved_ret;
        self.scopes = scopes;
        let frame = self.closure_frames.pop().expect("the closure's own frame");
        let mut own = std::mem::replace(&mut self.hir, frame.parent);
        own.settle_captures();
        if let Ty::Fn { kills, .. } = &fn_ty {
            own.closure_kills = Some(kills.clone());
        }
        let captured = own.captured.clone();
        report_untyped_past_default(self.cx, &own);
        let mut body = own.finish(root, fallible);
        crate::moves::insert(&mut body, &self.cx.table);

        // The environment, built here, in the body around the closure: a reference to each
        // place captured, in the order of the closure's parameters for them.
        // Its nodes are the compiler's, at the closure's first byte, which no name or type
        // the editor is asked about is at.
        let at = Span { start: e.span.start, end: e.span.start };
        let mut env = Vec::new();
        for cap in &captured {
            let source = &frame.sources[cap.source];
            let ty = source.ty.clone();
            if cap.written {
                let local = match source.slot {
                    Slot::Local(id) => Some(Some(id)),
                    Slot::SelfField { .. } => Some(None),
                    Slot::Capture(_) => None,
                };
                if let Some(local) = local {
                    let name = source.name.clone();
                    self.parallel_capture_written(e.span, local, &name);
                }
            }
            let place = match source.slot {
                Slot::Local(id) => self.hir.expr(at, ty.clone(), hir::ExprKind::Local(id)).id,
                Slot::SelfField { index } => {
                    let self_ty = self.self_local_ty.clone().unwrap_or(Ty::Error);
                    let kind = match self.self_local {
                        Some(me) => {
                            let base = self.hir.expr(at, self_ty, hir::ExprKind::Local(me));
                            hir::ExprKind::Field { base: base.id, index }
                        }
                        None => hir::ExprKind::Error,
                    };
                    self.hir.expr(at, ty.clone(), kind).id
                }
                Slot::Capture(k) => {
                    if cap.written {
                        self.capture_written(k, at);
                    }
                    let outer = self.capture(k, at);
                    self.hir.expr(at, ty.clone(), hir::ExprKind::Deref(outer)).id
                }
            };
            let ref_ty = Ty::Ref { mutable: cap.written, inner: std::rc::Rc::new(ty) };
            let kind = hir::ExprKind::Ref { mutable: cap.written, place, temporary: false };
            env.push(self.hir.expr(at, ref_ty, kind).id);
        }
        self.hir.closures.push(body);
        let closure = self.mk(e, fn_ty, hir::ExprKind::Closure { index, env });
        let writes = captured.iter().any(|c| c.written);
        self.closure_writes.insert((self.closure_frames.len(), closure.id), writes);
        closure
    }

    /// A node naming the innermost closure's capture `k`, typed `&T` until the body is seen
    /// to write it.
    fn capture(&mut self, k: usize, span: Span) -> hir::ExprId {
        let cap = self.capture_local(k, span);
        let ty = self.hir.local_ty(cap).clone();
        self.hir.expr(span, ty, hir::ExprKind::Local(cap)).id
    }

    /// The parameter holding the innermost closure's capture `k`, made if it is not yet.
    fn capture_local(&mut self, k: usize, span: Span) -> hir::LocalId {
        match self.hir.captured.iter().find(|c| c.source == k) {
            Some(c) => c.local,
            None => {
                let frame = self.closure_frames.last().expect("a capture inside a closure");
                let source = &frame.sources[k];
                let name = source.name.clone();
                let ty = Ty::Ref { mutable: false, inner: std::rc::Rc::new(source.ty.clone()) };
                let at = source.span.unwrap_or(span);
                let local = self.hir.local(&name, ty, false, at, LocalKind::Param);
                self.hir.captured.push(crate::build::Captured { source: k, local, written: false });
                local
            }
        }
    }

    /// The innermost closure writes its capture `k`, which it therefore holds as `&mut`.
    fn capture_written(&mut self, k: usize, span: Span) {
        self.capture_local(k, span);
        if let Some(c) = self.hir.captured.iter_mut().find(|c| c.source == k) {
            c.written = true;
        }
    }

    fn mk(&mut self, e: &Expr, ty: Ty, kind: hir::ExprKind) -> Checked {
        if matches!(kind, hir::ExprKind::Call { .. } | hir::ExprKind::StructLit { .. }) {
            self.note_main_thread_value(e.span, &ty);
        }
        self.hir.expr(e.span, ty, kind)
    }

    // --- sub-checks -------------------------------------------------------

    fn binary(
        &mut self,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
        e: &Expr,
        expected: Option<&Ty>,
    ) -> Checked {
        use BinaryOp::*;
        let span = e.span;
        let (ty, a, b) = match op {
            And | Or => {
                let a = self.expr(lhs, Some(&Ty::Bool));
                let b = self.expr(rhs, Some(&Ty::Bool));
                self.require_bool(&a.ty, lhs.span, op.as_str());
                self.require_bool(&b.ty, rhs.span, op.as_str());
                (Ty::Bool, a, b)
            }
            Eq | Ne | Lt | Gt | Le | Ge => {
                // Whichever side can stand alone is checked first, so it can supply the
                // expected type for the other. That is what makes `.Left == s` work as
                // well as `s == .Left` (spec §7.4) — a comparison has no reason to prefer
                // one side, and without this the left operand of every comparison would be
                // the one place a variant could not be written with a leading dot.
                // `kept[i] != none`: an element read from a list of optionals is a reference to
                // one, and `none` takes the optional's type, so asking whether it is empty reads
                // through the reference as a comparison with a value does (spec §9.4, D-0141).
                let for_none = |other: &Expr, t: &Ty| match t {
                    Ty::Ref { inner, .. }
                        if matches!(other.kind, ExprKind::None)
                            && matches!(**inner, Ty::Optional(_)) =>
                    {
                        (**inner).clone()
                    }
                    t => t.clone(),
                };
                let (a, b) = if let Some(pair) = self.literal_on_left(lhs, rhs, None) {
                    pair
                } else if needs_context(lhs) && !needs_context(rhs) {
                    let b = self.expr(rhs, None);
                    let b = self.read_operand(b, rhs);
                    let a = self.expr(lhs, Some(&for_none(lhs, &b.ty)));
                    (self.read_operand(a, lhs), b)
                } else {
                    let a = self.expr(lhs, None);
                    let a = self.read_operand(a, lhs);
                    let b = self.expr(rhs, Some(&for_none(rhs, &a.ty)));
                    (a, self.read_operand(b, rhs))
                };
                let behind_ref = |t: &Ty| matches!(t, Ty::Ref { inner, .. } if matches!(**inner, Ty::Optional(_)));
                if matches!(op, Eq | Ne)
                    && ((matches!(rhs.kind, ExprKind::None) && behind_ref(&a.ty))
                        || (matches!(lhs.kind, ExprKind::None) && behind_ref(&b.ty)))
                {
                    return self.mk(
                        e,
                        Ty::Bool,
                        hir::ExprKind::Binary { op, lhs: a.id, rhs: b.id },
                    );
                }
                // A comparison only reads, so a writable reference or pointer is compared as
                // its read-only form: `xs[i] == name`, where `xs[i]` is `index_mut`'s
                // `&mut String` and `name` a `&String` (spec §5.2, §11.2).
                let read_only = |t: &Ty| match t {
                    Ty::Ref { inner, .. } => Ty::Ref { mutable: false, inner: inner.clone() },
                    Ty::Ptr { inner, .. } => Ty::Ptr { mutable: false, inner: inner.clone() },
                    other => other.clone(),
                };
                // `xs.get(i) == null`: a lookup gives `(&T)?` now, which is empty when it is
                // `none`, as every optional is (T-0323). Said with a fix, since every program that
                // compared the old `^T` with `null` meets it.
                let opt_ref = |t: &Ty| matches!(t, Ty::Optional(p) if matches!(**p, Ty::Ref { .. } | Ty::Str | Ty::Slice { .. }));
                let null_side = [rhs, lhs].into_iter().find(|x| matches!(x.kind, ExprKind::Null));
                if let (Some(n), true) =
                    (null_side, matches!(op, Eq | Ne) && (opt_ref(&a.ty) || opt_ref(&b.ty)))
                {
                    // On the right, `null` was checked against the left's type and has said
                    // this already, with the same fix: one mistake, one error (T-0590).
                    let file = self.cx.file;
                    let said =
                        self.cx.diags.iter().any(|d| {
                            d.primary_span().is_some_and(|(f, s)| f == file && s == n.span)
                        });
                    if said {
                        return self.mk(e, Ty::Bool, hir::ExprKind::Error);
                    }
                    let x = self.cx.name_of(if opt_ref(&a.ty) { &a.ty } else { &b.ty });
                    let edit =
                        dz_diag::Edit { file: self.cx.file, span: n.span, text: "none".to_owned() };
                    let d = Diagnostic::error(
                        codes::INVALID_OPERANDS,
                        format!("`{x}` is empty when it is `none`, not `null`"),
                    )
                    .at(self.cx.file, n.span, "`none` for an optional")
                    .with_help(
                        "a reference or nothing is an optional like any other, `none` when there \
                         is nothing; `null` is a C pointer's, `^T` (spec §9.4, T-0323)",
                    )
                    .with_fix("write `none`", vec![edit]);
                    self.cx.diags.push(d);
                    return self.mk(e, Ty::Bool, hir::ExprKind::Error);
                }
                // `cells[i] == Cell{ x: 1 }`: an element read by index is the element, as `let`
                // reads it (§11.2), whatever its type, where `index` gives a reference to it;
                // `==` takes both sides by reference all the same, so nothing is copied. A
                // reference written as one, `&c == value`, is still a mismatch (T-0690).
                let element = |x: &Expr, r: &Ty, v: &Ty| {
                    matches!(x.kind, ExprKind::Index { .. })
                        && matches!(r, Ty::Ref { inner, .. } if assignable(inner, v))
                        && !matches!(v, Ty::Ref { .. } | Ty::Ptr { .. })
                };
                let (a, b) = if element(lhs, &a.ty, &b.ty) {
                    let Ty::Ref { inner, .. } = a.ty.clone() else { unreachable!() };
                    (self.hir.expr(lhs.span, (*inner).clone(), hir::ExprKind::Deref(a.id)), b)
                } else if element(rhs, &b.ty, &a.ty) {
                    let Ty::Ref { inner, .. } = b.ty.clone() else { unreachable!() };
                    (a, self.hir.expr(rhs.span, (*inner).clone(), hir::ExprKind::Deref(b.id)))
                } else {
                    (a, b)
                };
                // `k < limit`: `k`'s first use may be this one (§2.5, T-0475).
                self.want_from_operand(lhs, rhs, &b.ty);
                self.want_from_operand(rhs, lhs, &a.ty);
                if join(&a.ty, &b.ty).is_none()
                    && join(&read_only(&a.ty), &read_only(&b.ty)).is_none()
                {
                    let (x, y) = (self.cx.name_of(&a.ty), self.cx.name_of(&b.ty));
                    // `key == player` with `key` bound `for &key in keys`: a reference to a
                    // value against a value of its type, where no cast helps (T-0327).
                    let referent = |r: &Ty, v: &Ty| matches!(r, Ty::Ref { inner, .. } if assignable(inner, v) && !matches!(v, Ty::Ref { .. }));
                    let help = if referent(&a.ty, &b.ty) || referent(&b.ty, &a.ty) {
                        "one side refers to a value and the other is one: compare like with like, \
                         by binding the value itself where it is plain data (`for key in keys`, \
                         not `for &key`), or by referring to the other, `&player` (spec §5.2, \
                         §10.4)"
                    } else {
                        "Dazzle has no implicit conversions (spec §5.1) — cast one side"
                    };
                    let d = Diagnostic::error(
                        codes::INVALID_OPERANDS,
                        format!("cannot compare `{x}` with `{y}`"),
                    )
                    .at(self.cx.file, span, "operands have different types");
                    // `ev.type == sdl::SDL_EventType::SDL_QUIT`: the enumerator is also a
                    // constant, untyped, that compares with the integer as it is (T-0413).
                    let (d, said) = self.with_c_enumerator_constant(d, (lhs.span, &a.ty, &b.ty));
                    let (d, said) = match said {
                        true => (d, true),
                        false => self.with_c_enumerator_constant(d, (rhs.span, &b.ty, &a.ty)),
                    };
                    let d = if said { d } else { d.with_help(help) };
                    self.cx.diags.push(d);
                    return self.mk(e, Ty::Bool, hir::ExprKind::Error);
                }
                // A `T?` is compared only with `none`, which asks whether it is empty (spec
                // §9). Two optionals have no comparison in the spec, and used to reach C++
                // as `Opt == Opt`, which does not compile (invariant 7).
                // `null` too, for `^str`, the text pointer (§5.6).
                let text = view_pointer(&a.ty) || view_pointer(&b.ty);
                let is_none = |x: &Expr| {
                    matches!(x.kind, ExprKind::None) || (text && matches!(x.kind, ExprKind::Null))
                };
                let optional = matches!(a.ty, Ty::Optional(_)) || matches!(b.ty, Ty::Optional(_));
                // `wielded == slot`: an optional against a value of what it holds, equal
                // when it holds that value (spec §9.4, D-0132). Where the payload compares as
                // the machine does; a struct's `Eq` takes its value out first, with `or`.
                let against_value = matches!(op, Eq | Ne)
                    && match (&a.ty, &b.ty) {
                        (Ty::Optional(p), other) | (other, Ty::Optional(p))
                            if !matches!(other, Ty::Optional(_)) =>
                        {
                            self.machine_comparable(p) && assignable(p, other)
                        }
                        _ => false,
                    };
                if optional
                    && !against_value
                    && !(matches!(op, Eq | Ne) && (is_none(lhs) || is_none(rhs)))
                {
                    let (x, y) = (self.cx.name_of(&a.ty), self.cx.name_of(&b.ty));
                    self.cx.error_help(
                        codes::INVALID_OPERANDS,
                        span,
                        format!("cannot compare `{x}` with `{y}`"),
                        "an optional is compared only with `none`",
                        "`x == none` asks whether it is empty, and `x == v` whether it holds `v` \
                         where `v` is a number, `bool`, `char`, enum or text; to use the value, take it out \
                         with `or` first (spec §9.4)",
                    );
                    return self.mk(e, Ty::Bool, hir::ExprKind::Error);
                }
                // `h == null` on a handle asks the handle, which for a `Weak` also means
                // "what it referred to is gone" (spec §14.5). Nothing else compares one with
                // `null`; two handles compare only through `Eq`, like any struct.
                let is_null = |x: &Expr| matches!(x.kind, ExprKind::Null);
                if matches!(op, Eq | Ne) && (is_null(lhs) || is_null(rhs)) {
                    let (handle, handle_ast) = if is_null(rhs) { (&a, lhs) } else { (&b, rhs) };
                    let handle_ty = handle.ty.peeled_refs().clone();
                    if let Some(r) = self.nullable(&handle_ty, handle_ast.span) {
                        let test = self.nullable_call(&r, handle.id, &handle_ty, "is_null", span);
                        if op == Eq {
                            return test;
                        }
                        let kind = hir::ExprKind::Unary { op: UnaryOp::Not, operand: test.id };
                        return self.mk(e, Ty::Bool, kind);
                    }
                }
                // A user type is compared through `Eq` or `Ord`, not by the machine
                // (spec §11.2). Without this the comparison would reach C++ and fail there
                // for a struct with no `operator==`, which invariant 7 forbids. Only through
                // references: two pointers compare as addresses, which is what `p != null`
                // asks, whatever they point at (spec §5.2).
                if self.needs_operator_trait(a.ty.peeled_refs()) {
                    return self.comparison_through_trait(op, &a, &b, rhs, e);
                }
                // Two plain functions are equal when they name the same function, which is how
                // C compares their pointers (spec §5.4, T-0612). A `view fn` may hold a closure
                // and what it captured, so it has no such answer; and functions have no order.
                if let Ty::Fn { view, .. } = a.ty.peeled_refs() {
                    let view = *view || matches!(b.ty.peeled_refs(), Ty::Fn { view: true, .. });
                    if view && matches!(op, Eq | Ne) {
                        let t = self.cx.name_of(&a.ty);
                        self.cx.error_help(
                            codes::VIEW_FN_COMPARED,
                            span,
                            format!("cannot compare two `{t}` values"),
                            "a `view fn` may hold a closure",
                            "a `view fn` may hold a closure and what it captured, so two have no \
                             one answer to `==`; compare plain `fn` values, which are equal when \
                             they name the same function (spec §5.4)",
                        );
                        return self.mk(e, Ty::Bool, hir::ExprKind::Error);
                    }
                    if !matches!(op, Eq | Ne) {
                        let t = self.cx.name_of(&a.ty);
                        self.cx.error_help(
                            codes::INVALID_OPERANDS,
                            span,
                            format!("cannot order two `{t}` values"),
                            "functions have no order",
                            "two functions are equal or not, by `==` and `!=`, and that is all \
                             (spec §5.4)",
                        );
                        return self.mk(e, Ty::Bool, hir::ExprKind::Error);
                    }
                }
                // A slice, an array or a tuple has no `Eq` or `Ord` (spec §11.2). Left to the
                // machine as a number is, it reached C++, which has no operator for it.
                if matches!(
                    a.ty.peeled_refs(),
                    Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Array { .. } | Ty::Tuple(_)
                ) {
                    let trait_name = if matches!(op, Eq | Ne) { "Eq" } else { "Ord" };
                    self.operator_needs_trait(op.as_str(), a.ty.peeled_refs(), trait_name, e.span);
                    return self.mk(e, Ty::Bool, hir::ExprKind::Error);
                }
                (Ty::Bool, a, b)
            }
            BitAnd | BitOr | BitXor | Shl | Shr => {
                let (a, b) = match self.literal_on_left(lhs, rhs, expected) {
                    Some(pair) => pair,
                    None => {
                        let a = self.expr(lhs, expected);
                        let a = self.read_operand(a, lhs);
                        let b = self.expr(rhs, Some(&a.ty));
                        (a, self.read_operand(b, rhs))
                    }
                };
                let mut ty = None;
                for (t, at) in [(&a.ty, lhs), (&b.ty, rhs)] {
                    if !t.is_wildcard() && !t.is_integral() {
                        let n = self.cx.name_of(t);
                        let o = op.as_str();
                        self.cx.error(
                            codes::INVALID_OPERANDS,
                            at.span,
                            format!("`{o}` needs integer operands, found `{n}`"),
                            "not an integer",
                        );
                        ty = Some(Ty::Error);
                        break;
                    }
                }
                let ty = match ty {
                    Some(t) => t,
                    // A shift's count is any integer, a number of places apart from the
                    // value's type, taken modulo its width (spec §11.1, T-0535): the result is
                    // the shifted value's type. `usize << u64` was the error type with no
                    // diagnostic, and reached the C backend.
                    None if matches!(op, Shl | Shr) => a.ty.clone(),
                    None => match join(&a.ty, &b.ty) {
                        Some(t) => t,
                        None => {
                            let (x, y) = (self.cx.name_of(&a.ty), self.cx.name_of(&b.ty));
                            let o = op.as_str();
                            self.cx.error_help(
                                codes::INVALID_OPERANDS,
                                span,
                                format!("`{o}` cannot mix `{x}` and `{y}`"),
                                "operands have different types",
                                "Dazzle has no implicit numeric conversions, not even widening \
                                 (spec §5.1) — cast one side with `as`",
                            );
                            Ty::Error
                        }
                    },
                };
                if !matches!(op, Shl | Shr) {
                    self.want_from_operand(lhs, rhs, &b.ty);
                    self.want_from_operand(rhs, lhs, &a.ty);
                    self.note_operand_reads(e, lhs, rhs);
                }
                (ty, a, b)
            }
            Add | Sub | Mul | Div | Rem => {
                let early = self.literal_on_left(lhs, rhs, expected);
                let a = match &early {
                    Some((a, _)) => a.clone(),
                    None => {
                        let a = self.expr(lhs, expected);
                        self.read_operand(a, lhs)
                    }
                };
                // `v1 + v2` and `v * scalar` on a user type go through the trait §11.2
                // names for the operator (spec §11.2).
                if self.needs_operator_trait(a.ty.peeled()) {
                    let (trait_name, method) = match op {
                        Add => ("Add", "add"),
                        Sub => ("Sub", "sub"),
                        Mul => ("Mul", "mul"),
                        Div => ("Div", "div"),
                        _ => ("Rem", "rem"),
                    };
                    // The right operand is *not* given the left's type as context: `v *
                    // scalar` is what §11.2's `Rhs` parameter exists for, so the sides may
                    // differ. It is checked twice — once without context to see which
                    // implementation applies, then against that implementation's `Rhs` so an
                    // untyped literal takes the right type. `3` in `v * 3` has to become an
                    // `f32` here, not an `i32` that C++ would quietly convert.
                    let probe = self.expr_quiet(rhs);
                    let want = self.operator_rhs_type(trait_name, method, &a.ty, &probe);
                    let b = self.expr(rhs, want.as_ref());
                    let call =
                        self.operator_call(trait_name, method, &a, Some(&b), Some(rhs), span);
                    return match call {
                        Some(c) => c,
                        None => {
                            let t = a.ty.peeled().clone();
                            self.operator_needs_trait(op.as_str(), &t, trait_name, span);
                            self.mk(e, Ty::Error, hir::ExprKind::Error)
                        }
                    };
                }
                let b = match early {
                    Some((_, b)) => b,
                    None => {
                        let b = self.expr(rhs, Some(&a.ty));
                        self.read_operand(b, rhs)
                    }
                };
                // `2.0 * v`: a number on the left of a type that needs its operator trait goes
                // through the number's implementation, `impl Mul<Vec2> for f32`, which the
                // right operand's module may write (spec §11.2, D-0087, T-0753).
                // Where there is none, it is the error it always was: `*` on a vector.
                let a = if a.ty.is_numeric() && self.needs_operator_trait(b.ty.peeled()) {
                    let (trait_name, method) = match op {
                        Add => ("Add", "add"),
                        Sub => ("Sub", "sub"),
                        Mul => ("Mul", "mul"),
                        Div => ("Div", "div"),
                        _ => ("Rem", "rem"),
                    };
                    match self.number_on_left(trait_name, method, &a, &b, lhs) {
                        Some(a) => {
                            if let Some(c) = self.operator_call(
                                trait_name,
                                method,
                                &a,
                                Some(&b),
                                Some(rhs),
                                span,
                            ) {
                                return c;
                            }
                            a
                        }
                        None => a,
                    }
                } else {
                    a
                };
                let mut ty = None;
                for (t, at) in [(&a.ty, lhs), (&b.ty, rhs)] {
                    if !t.is_wildcard() && !t.is_numeric() {
                        let n = self.cx.name_of(t);
                        let o = op.as_str();
                        self.cx.error(
                            codes::INVALID_OPERANDS,
                            at.span,
                            format!("`{o}` cannot be applied to `{n}`"),
                            "not a numeric type",
                        );
                        ty = Some(Ty::Error);
                        break;
                    }
                }
                self.want_from_operand(lhs, rhs, &b.ty);
                self.want_from_operand(rhs, lhs, &a.ty);
                let ty = match ty {
                    Some(t) => t,
                    None => match join(&a.ty, &b.ty) {
                        Some(t) => {
                            self.note_operand_reads(e, lhs, rhs);
                            t
                        }
                        None => {
                            let (x, y) = (self.cx.name_of(&a.ty), self.cx.name_of(&b.ty));
                            let o = op.as_str();
                            self.cx.error_help(
                                codes::INVALID_OPERANDS,
                                span,
                                format!("`{o}` cannot mix `{x}` and `{y}`"),
                                "operands have different types",
                                "Dazzle has no implicit numeric conversions, not even widening \
                                 (spec §5.1) — cast one side with `as`",
                            );
                            Ty::Error
                        }
                    },
                };
                if matches!(op, Div | Rem) && ty.is_integral() {
                    self.reject_zero_divisor(op.as_str(), rhs);
                }
                (ty, a, b)
            }
        };
        if matches!(op, Eq | Ne | Lt | Gt | Le | Ge) && self.same_place(a.id, b.id) {
            self.warn_self_compared(op, lhs, &a.ty, span);
        }
        self.mk(e, ty, hir::ExprKind::Binary { op, lhs: a.id, rhs: b.id })
    }

    /// Whether `a` and `b` read one place: a local, or a path of fields and dereferences
    /// from it (T-0622). An index is not one, since it may fail.
    fn same_place(&self, a: hir::ExprId, b: hir::ExprId) -> bool {
        use hir::ExprKind as K;
        match (self.hir.kind(a), self.hir.kind(b)) {
            (K::Local(x), K::Local(y)) => x == y,
            (K::Field { base: x, index: i }, K::Field { base: y, index: j })
            | (K::TupleIndex { base: x, index: i }, K::TupleIndex { base: y, index: j }) => {
                let (x, y, same) = (*x, *y, i == j);
                same && self.same_place(x, y)
            }
            (K::Deref(x), K::Deref(y)) => {
                let (x, y) = (*x, *y);
                self.same_place(x, y)
            }
            _ => false,
        }
    }

    /// `x == x`: a comparison whose answer does not depend on the value, as Clippy's
    /// `eq_op` warns (T-0622). On a float, `x != x` is how C asks for a NaN, and Dazzle
    /// asks with `x.is_nan()`.
    fn warn_self_compared(&mut self, op: BinaryOp, lhs: &Expr, ty: &Ty, span: Span) {
        use BinaryOp::*;
        let Some(file) = self.cx.map.try_get(self.cx.file) else { return };
        let Some(text) = file.text().get(lhs.span.start as usize..lhs.span.end as usize) else {
            return;
        };
        let text = text.to_owned();
        let o = op.as_str();
        let float = matches!(self.subst(ty).peeled_refs(), Ty::Float(_));
        let label = match (float, op) {
            (true, Eq | Le | Ge) => "`true` unless it is NaN".to_owned(),
            (true, Ne) => "`true` only when it is NaN".to_owned(),
            (_, Eq | Le | Ge) => "always `true`".to_owned(),
            _ => "always `false`".to_owned(),
        };
        let mut d = dz_diag::Diagnostic::warning(
            codes::SELF_COMPARED,
            format!("`{text}` is compared with itself"),
        )
        .at(self.cx.file, span, label);
        d = match (float, op) {
            (true, Eq | Ne) => {
                let ask =
                    if op == Eq { format!("!{text}.is_nan()") } else { format!("{text}.is_nan()") };
                d.with_help(format!("to ask whether it is NaN, write `{ask}`"))
            }
            _ => d.with_help(format!(
                "`{o}` with the same value on both sides does not depend on it: compare it with \
                 another value, or write the answer"
            )),
        };
        self.cx.diags.push(d);
    }

    /// `0.5 * x`: a number written on the left of an operator, with nothing else to type it,
    /// is checked after the right operand and takes that operand's type, as one written on
    /// the right takes the left's (spec §2.5). Checked first and with no context, it stayed
    /// `{float}` while the operator became `f32`, and settled on `f64` once checking was
    /// done: the C++ computed `0.5 * x` in `double` and narrowed the result, which is not
    /// `f32` arithmetic, and took `raytrace`'s sky colour through two conversions per ray
    /// (T-0222). The right operand lends its type only when it is a number, so a mistake
    /// such as `2.0 * v` for a vector `v` is reported as it always was.
    ///
    /// `None` when the left operand is not a written-out number, or the right one is too,
    /// or `expected` already types it.
    fn literal_on_left(
        &mut self,
        lhs: &Expr,
        rhs: &Expr,
        expected: Option<&Ty>,
    ) -> Option<(Checked, Checked)> {
        if expected.is_some() || !literal_shaped(lhs) || literal_shaped(rhs) {
            return None;
        }
        let b = self.expr(rhs, None);
        let b = self.read_operand(b, rhs);
        let want = matches!(b.ty, Ty::Int(_) | Ty::Float(_)).then(|| b.ty.clone());
        let a = self.expr(lhs, want.as_ref());
        let a = self.read_operand(a, lhs);
        Some((a, b))
    }

    /// An integer division whose divisor is a constant zero, which would panic every time it
    /// ran (spec §5.1, §11). A float's divides to an infinity or NaN, as IEEE 754 says.
    fn reject_zero_divisor(&mut self, op: &str, divisor: &Expr) {
        if self.cx.const_int(divisor) == Some(0) {
            self.cx.error_help(
                codes::DIVISION_BY_ZERO,
                divisor.span,
                format!("`{op}` by a constant zero"),
                "this divisor is always zero",
                "an integer division by zero panics when it runs (spec §5.1); divide by \
                 something else, or write `panic!` if failing here is the point",
            );
        }
    }

    /// `n as char` (spec §10.6, T-0394): a `char` is a Unicode scalar value (§5.1), and
    /// `as` never fails, so only an integer that is always one converts: a `u8`, every
    /// value of which is, or a constant that is one, `0x41 as char`. Any other is
    /// `char::from_u32(n)`, a `char?`. False, having said so, when `from` is refused.
    fn integer_as_char(&mut self, from: &Ty, operand: &Expr, span: Span) -> bool {
        if !from.peeled().is_integral() || matches!(from.peeled(), Ty::Int(IntTy::U8)) {
            return true;
        }
        let scalar = |n: i128| (0..0xD800).contains(&n) || (0xE000..=0x10FFFF).contains(&n);
        match self.cx.const_int(operand) {
            Some(n) if scalar(n) => true,
            Some(n) => {
                self.cx.error_help(
                    codes::INVALID_CAST,
                    span,
                    format!("{n:#X} is no Unicode scalar value, so no `char`"),
                    "not a character",
                    "a `char` is a Unicode scalar value, up to 0x10FFFF and none of the \
                     surrogates 0xD800 to 0xDFFF (spec §5.1)",
                );
                false
            }
            None => {
                let a = self.cx.name_of(from);
                self.cx.error_help(
                    codes::INVALID_CAST,
                    span,
                    format!("`{a} as char` may make a `char` that is no Unicode scalar value"),
                    "may be no character",
                    "`as` never fails, so it converts only a `u8` to a `char`; for a wider \
                     integer, `char::from_u32(n)` is a `char?`, `none` for a surrogate or a \
                     value past 0x10FFFF: `char::from_u32(n) or '?'` (spec §10.6)",
                );
                false
            }
        }
    }

    /// `x as T` where no cast of the language's own applies: the `As<T>` its type implements
    /// (spec §10.6), or an error.
    fn written_as(
        &mut self,
        operand: &Expr,
        mut from: Checked,
        mark: crate::build::Mark,
        to: &Ty,
        e: &Expr,
    ) -> Checked {
        // `2.5 as Meters`: `convert` takes the literal's address, so it has the type a `let`
        // would give it, as a method's receiver does (spec §2.5).
        if matches!(from.ty, Ty::IntLit | Ty::FloatLit) && literals_only(operand) {
            let wanted = from.ty.defaulted();
            self.hir.rollback(mark);
            from = self.expr(operand, Some(&wanted));
        }
        let Some(called) = self.converted(&from, to, "As", operand, e.span) else {
            self.refused_cast(&from.ty, to, e.span);
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };
        Checked { id: called, ty: to.clone() }
    }

    /// Whether `as` converts a `from` to a `to` by itself, with no code of a program's (spec
    /// §10.6). Such a cast always wins over an `As<T>` of the type's.
    fn builtin_cast(&mut self, from: &Ty, to: &Ty, span: Span) -> bool {
        if from.is_wildcard() || to.is_wildcard() {
            return true;
        }
        let ok = match (from.peeled(), to) {
            // Numbers convert to numbers, explicitly and possibly lossily.
            (a, b) if a.is_numeric() && b.is_numeric() => true,
            (Ty::Char, b) if b.is_integral() => true,
            (a, Ty::Char) if a.is_integral() => true,
            (Ty::Bool, b) if b.is_integral() => true,
            // A pointer's address, and — inside `unsafe` — an address back to a pointer
            // (spec §10.6, 18.49). Checked on `from` itself: `peeled` would see through it.
            _ if matches!(from, Ty::Ptr { .. } | Ty::OwnPtr { .. })
                && matches!(to, Ty::Int(IntTy::Usize)) =>
            {
                true
            }
            _ if matches!(from, Ty::Int(IntTy::Usize) | Ty::IntLit)
                && matches!(to, Ty::Ptr { .. }) =>
            {
                self.require_unsafe(span, "making a pointer from an address");
                true
            }
            // An enum converts to its backing type (spec §7.4).
            (Ty::Named { sym: id, .. }, b) if b.is_integral() => {
                matches!(self.cx.table.get(*id), Some(ItemSig::Enum { .. }))
            }
            // And any bits to a `#[flags]` enum, which C's flags are (D-0175).
            (a, b) if a.is_integral() && self.cx.table.is_flags_enum(b) => true,
            _ => matches!(
                (from, to),
                (Ty::Ptr { .. } | Ty::OwnPtr { .. }, Ty::Ptr { .. })
                    // `"x" as &cstr`: the literal already became one from the `as`.
                    | (Ty::CStr | Ty::ConstCStr, Ty::CStr | Ty::ConstCStr)
                    | (Ty::RawCStr, Ty::RawCStr)
                    // Measuring a C string costs nothing but a `strlen` (spec §5.3).
                    | (Ty::CStr | Ty::ConstCStr, Ty::Str)
            ),
        };
        // C's own pointer may be null, and points into memory nothing here tracks, so
        // reading it as text is the programmer's word (spec §15.2, T-0112).
        let ok = ok
            || match (from, to) {
                (Ty::RawCStr, Ty::Str) => {
                    self.require_unsafe(span, "reading C's `^cstr` as text");
                    true
                }
                _ => false,
            };
        // A function to and from a raw pointer, `dlsym`'s or `GetProcAddress`'s: the
        // programmer's word that the address is that function, as `p as ^T` is for data
        // (spec §10.6, §15.2; the user's call, T-0094).
        // A closure, `view fn`, is two words and not an address, so it is not one of them.
        // `(fn(i32) -> i32)?` is C's pointer with `none` as null, so the cast reaches it too:
        // a null address is `none`.
        let raw_ptr = |t: &Ty| matches!(t, Ty::Ptr { .. });
        let fn_like = |t: &Ty| match t {
            Ty::Fn { view, .. } => !view,
            Ty::Optional(inner) => matches!(**inner, Ty::Fn { view: false, .. }),
            _ => false,
        };
        let ok = ok
            || match (from, to) {
                (f, t) if fn_like(f) && raw_ptr(t) => {
                    self.require_unsafe(span, "taking a function's address as a pointer");
                    true
                }
                (f, t) if raw_ptr(f) && fn_like(t) => {
                    self.require_unsafe(span, "calling an address as a function");
                    true
                }
                _ => false,
            };
        // A string's bytes, viewed; and bytes or a pointer taken as text, which nothing
        // checks is UTF-8 or terminated — `str::from_utf8` is the checked way (spec §5.3).
        let u8_slice =
            |t: &Ty| matches!(t, Ty::Slice { elem, .. } if matches!(**elem, Ty::Int(IntTy::U8)));
        let u8_ptr = |t: &Ty| matches!(t, Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } if matches!(**inner, Ty::Int(IntTy::U8)));
        ok || match (from, to) {
            (Ty::Str, t) if u8_slice(t) && !matches!(t, Ty::Slice { mutable: true, .. }) => true,
            (f, Ty::Str) if u8_slice(f) => {
                self.require_unsafe(span, "taking bytes as a `str` without checking them");
                true
            }
            (f, Ty::CStr | Ty::RawCStr) if u8_ptr(f) => {
                self.require_unsafe(span, "taking a pointer as a C string");
                true
            }
            _ => false,
        }
    }

    /// `as` between types that neither the language nor an `As<T>` converts (spec §10.6).
    fn refused_cast(&mut self, from: &Ty, to: &Ty, span: Span) {
        if from.is_wildcard() || to.is_wildcard() {
            return;
        }
        if matches!((from, to), (Ty::Str, Ty::CStr)) {
            self.cx.error_help(
                codes::INVALID_CAST,
                span,
                "a runtime `str` cannot become a `cstr`",
                "not a string literal",
                "a `str` has no zero after its last byte, so a C string needs a copy of it: \
                 `String(s)` makes one, which a C function's `&cstr` parameter takes as it is, \
                 and `.as_cstr()` borrows it as a `&cstr` while the `String` lives (spec §5.3). \
                 A string literal is a `cstr` as it is",
            );
            return;
        }
        let (a, b) = (self.cx.name_of(from), self.cx.name_of(to));
        // `as` on a reference converts what it refers to, so that is what an `impl` is for.
        let source = match from {
            Ty::Ref { inner, .. } => (**inner).clone(),
            t => t.clone(),
        };
        let builtin = "`as` converts between numbers, between pointers, and from an enum to its \
                       backing type";
        // Only a type someone declares can be given a conversion (spec §7.6), and a parameter
        // has the ones its bounds say. No number implements `As`, whose casts are built in, so
        // a bound on a number would be met by nothing meant.
        let help = if ty::is_abstract(&source) && !to.is_numeric() {
            let s = self.cx.name_of(&source);
            format!("`{s}` has only what its bounds give it: bound it, `{s}: As<{b}>` (spec §10.6)")
        } else if matches!(source, Ty::Named { .. }) || matches!(to, Ty::Named { .. }) {
            format!(
                "{builtin}; from or to any other type it calls `As<{b}>`, which `{}` does not \
                 implement (spec §10.6)",
                self.cx.name_of(&source)
            )
        } else {
            format!("{builtin} (spec §10.6)")
        };
        self.cx.error_help(
            codes::INVALID_CAST,
            span,
            format!("cannot cast `{a}` to `{b}`"),
            "invalid conversion",
            help,
        );
    }

    /// The methods a type that is not a struct has through the traits implemented for it:
    /// `Text`'s for a `&str`, a slice's own trait's for a slice (spec §7.6).
    fn trait_method_names(&self, ty: &Ty) -> Vec<String> {
        let mut names = Vec::new();
        for (_, r, _) in self.cx.table.impls_for(ty) {
            if let Some(sig) = self.cx.table.struct_sig(r.trait_sym) {
                names.extend(sig.methods.keys().filter(|k| !k.contains('#')).cloned());
            }
        }
        names
    }

    fn field_type(&mut self, base: &Ty, name: &Ident, base_span: Span) -> (Ty, Option<usize>) {
        let peeled = match base.peeled() {
            // `.len` and `.ptr` of static text are those of text (spec §5.3).
            Ty::ConstStr => Ty::Str,
            t => t.clone(),
        };
        // Tuple access: `t.0`
        if let Ty::Tuple(parts) = &peeled {
            if let Ok(i) = name.name.parse::<usize>() {
                // A pack's elements have no positions the body can name: how many there are,
                // and so which one `.i` is, depends on the call (spec §8.7).
                if let Some((_, pack)) = ty::pack_in(parts).filter(|(at, _)| i >= *at) {
                    let p = pack.name.clone();
                    self.cx.error_help(
                        codes::BAD_PACK_USE,
                        name.span,
                        format!("element `{i}` is in the pack `..{p}`, which has no positions"),
                        "a pack's element named by position",
                        format!(
                            "how many types `{p}` holds is up to each call; pass the elements on \
                             together, spread: `f(..t)` (spec §8.7)"
                        ),
                    );
                    return (Ty::Error, None);
                }
                return match parts.get(i) {
                    Some(t) => (t.clone(), Some(i)),
                    None => {
                        let n = parts.len();
                        self.cx.error(
                            codes::NO_SUCH_FIELD,
                            name.span,
                            format!("this tuple has {n} elements"),
                            format!("no element `{i}`"),
                        );
                        (Ty::Error, None)
                    }
                };
            }
        }
        // Arrays and slices both carry a length, and hand out their first element as a
        // pointer for unchecked access (spec §5.3).
        if let Ty::Array { elem, .. } | Ty::Slice { elem, .. } = &peeled {
            if name.name == "len" {
                return (Ty::Int(IntTy::Usize), None);
            }
            // Writable or not depends on the place, which the caller sees and this does not.
            if name.name == "ptr" {
                return (Ty::ptr(false, (**elem).clone()), None);
            }
        }
        // A `str` is `{ ptr, byte_len }` (spec §5.3): its length in bytes, and its first byte.
        // Its length in characters is `len()`, a method, since it reads the text.
        if matches!(peeled, Ty::Str) {
            if name.name == "byte_len" {
                return (Ty::Int(IntTy::Usize), None);
            }
            if name.name == "len" {
                let d = dz_diag::Diagnostic::error(
                    codes::TEXT_LEN_FIELD,
                    "text's length says its unit: `byte_len` or `len()`",
                )
                .at(self.cx.file, name.span, "bytes or characters?")
                .with_help(
                    "`s.byte_len` is the length in bytes, what `s.len` was; `s.len()` counts \
                     the characters (spec §5.3)",
                );
                let d = match self.cx.written_fix(name.span, "len", "byte_len") {
                    Some(edit) => d.with_fix("write `byte_len`", vec![edit]),
                    None => d,
                };
                self.cx.diags.push(d);
                return (Ty::Int(IntTy::Usize), None);
            }
            if name.name == "ptr" {
                return (Ty::ptr(false, Ty::Int(IntTy::U8)), None);
            }
        }
        if peeled.is_wildcard() {
            return (Ty::Error, None);
        }
        // `Error` and `SourceLocation` have no declaration to look a field up in, so
        // their field lists come from the type itself (spec §9.2, §12.7).
        if let Ty::Builtin(b) = &peeled {
            let fields = b.fields();
            return match fields.iter().position(|(n, _)| *n == name.name) {
                Some(i) => (fields[i].1.clone(), Some(i)),
                None => {
                    let owner = b.name();
                    let names: Vec<&str> = fields.iter().map(|(n, _)| *n).collect();
                    let suggestion = dz_resolve::closest(&name.name, names.into_iter());
                    let mut d = dz_diag::Diagnostic::error(
                        codes::NO_SUCH_FIELD,
                        format!("`{owner}` has no field `{}`", name.name),
                    )
                    .at(self.cx.file, name.span, "unknown field");
                    if let Some(s) = suggestion {
                        d = d.did_you_mean(&s);
                    }
                    self.cx.diags.push(d);
                    (Ty::Error, None)
                }
            };
        }
        // A `case Circle(c)` binding: `c` is the variant's own field list (spec §7.5).
        if let Ty::Variant(owner, index, args) = &peeled {
            let variant = match self.cx.table.get(*owner) {
                Some(ItemSig::Union { variants, .. }) => variants.get(*index).cloned(),
                _ => None,
            };
            let Some(variant) = variant else { return (Ty::Error, None) };
            let found = variant.fields.iter().enumerate().find(|(_, f)| f.name == name.name);
            return match found {
                // Read through the union's arguments: `value: T` on a `Maybe<i32>` is `i32`.
                Some((i, _)) => {
                    let types = self.cx.table.field_types(*owner, args, &variant.fields);
                    (types[i].clone(), Some(i))
                }
                None => {
                    let owner_name = self.cx.res.symbol(*owner).name.clone();
                    let names: Vec<String> =
                        variant.fields.iter().map(|f| f.name.clone()).collect();
                    let suggestion =
                        dz_resolve::closest(&name.name, names.iter().map(String::as_str));
                    let mut d = dz_diag::Diagnostic::error(
                        codes::NO_SUCH_FIELD,
                        format!("`{owner_name}::{}` has no field `{}`", variant.name, name.name),
                    )
                    .at(self.cx.file, name.span, "unknown field");
                    if let Some(s) = suggestion {
                        d = d.did_you_mean(&s);
                    }
                    self.cx.diags.push(d);
                    (Ty::Error, None)
                }
            };
        }
        // A generic parameter has no fields of its own; what it has is what its bounds
        // give it, and a trait declares methods and associated types, never fields
        // (spec §7.6, §8.1).
        if ty::is_abstract(&peeled) {
            self.no_such_member_on_param(&peeled, name, "field");
            return (Ty::Error, None);
        }
        let Some(sym) = peeled.named() else {
            let t = self.cx.name_of(&peeled);
            // `n.signum()`: a number has no fields, so the name is a method it lacks, said as
            // one, with the nearest it has (D-0134; `sign`).
            if matches!(peeled, Ty::Int(_) | Ty::Float(_)) {
                let mut names: Vec<String> = Vec::new();
                for trait_name in ["Integer", "Float", "Number", "Hash", "Eq", "Ord", "Format"] {
                    let Some(tr) = self.cx.table.prelude_trait_named(trait_name) else {
                        continue;
                    };
                    if let Some(sig) = self.cx.table.struct_sig(tr) {
                        if trait_name == "Format"
                            || self.cx.table.builtin_implements(&peeled, trait_name, &[])
                        {
                            names.extend(sig.methods.keys().cloned());
                        }
                    }
                }
                let mut d = dz_diag::Diagnostic::error(
                    codes::NO_SUCH_FIELD,
                    format!("`{t}` has no field or method `{}`", name.name),
                )
                .at(self.cx.file, name.span, "not something a number has");
                d = match dz_resolve::closest(&name.name, names.iter().map(String::as_str)) {
                    Some(s) => d.did_you_mean(&s),
                    None => d.with_help(
                        "a number's methods are its `Integer` or `Float` and `Number`: \
                         `dz api Integer` lists them (spec §14.4)",
                    ),
                };
                self.cx.diags.push(d);
                return (Ty::Error, None);
            }
            // `p.health` where `p` is `find(…)`'s `(&Player)?`, or any optional: what it holds is
            // reached once the nothing is handled (spec §9.4).
            if matches!(peeled, Ty::Optional(_)) {
                self.cx.error_help(
                    codes::NO_SUCH_FIELD,
                    name.span,
                    format!("`{t}` has no field `{}`", name.name),
                    "this may be `none`",
                    "take out what it holds first, and say what happens when there is nothing: \
                     `let v = p or return`, or `if let v = p { … }` (spec §9.4)",
                );
                return (Ty::Error, None);
            }
            // `text.is_empty()` on a `&str`, `flags.any()` on a slice: called, the name is a
            // method the type lacks, said as one with the nearest its traits have (T-0454).
            if self.method_callee.is_some() {
                let names = self.trait_method_names(&peeled);
                let mut d = dz_diag::Diagnostic::error(
                    codes::NO_SUCH_FIELD,
                    format!("`{t}` has no method `{}`", name.name),
                )
                .at(self.cx.file, name.span, "no method by this name");
                d = match dz_resolve::closest(&name.name, names.iter().map(String::as_str)) {
                    Some(s) => d.did_you_mean(&s),
                    None if !names.is_empty() => {
                        let mut shown: Vec<&str> = names.iter().map(String::as_str).collect();
                        shown.sort_unstable();
                        shown.dedup();
                        let list: Vec<String> =
                            shown.iter().take(12).map(|n| format!("`{n}`")).collect();
                        let more = if shown.len() > 12 { ", …" } else { "" };
                        d.with_help(format!("its methods include {}{more}", list.join(", ")))
                    }
                    None => d,
                };
                self.cx.diags.push(d);
                return (Ty::Error, None);
            }
            self.cx.error(
                codes::NO_SUCH_FIELD,
                name.span,
                format!("`{t}` has no field `{}`", name.name),
                "not a struct",
            );
            return (Ty::Error, None);
        };
        // A field of an instantiation has the instantiated type: `Buffer<f32>.m_data` is
        // `^f32`, from the `^T` the declaration wrote (spec §8.4).
        let args: Vec<Ty> = match &peeled {
            Ty::Named { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let Some(sig) = self.cx.table.struct_sig(sym) else {
            let t = self.cx.name_of(&peeled);
            self.cx.error(
                codes::NO_SUCH_FIELD,
                name.span,
                format!("`{t}` has no fields"),
                "not a struct",
            );
            return (Ty::Error, None);
        };
        let found = sig.fields.iter().enumerate().find(|(_, f)| f.name == name.name);
        let Some((index, field)) = found.map(|(i, f)| (i, f.clone())) else {
            let owner = self.cx.res.symbol(sym).name.clone();
            let names: Vec<String> = sig.fields.iter().map(|f| f.name.clone()).collect();
            let has_method = sig.methods.contains_key(&name.name);
            let suggestion = dz_resolve::closest(&name.name, names.iter().map(String::as_str));
            let mut d = dz_diag::Diagnostic::error(
                codes::NO_SUCH_FIELD,
                format!("`{owner}` has no field `{}`", name.name),
            )
            .at(self.cx.file, name.span, "unknown field");
            if has_method {
                d = d.with_help(format!(
                    "`{}` is a method — call it as `.{}()`",
                    name.name, name.name
                ));
            } else if let Some(found) = self.cx.res.left_out_member(sym, &name.name) {
                d = dz_resolve::explain_left_out(d, &name.name, found);
            } else if let Some(s) = suggestion {
                d = d.did_you_mean(&s);
            }
            self.cx.diags.push(d);
            let _ = base_span;
            return (Ty::Error, None);
        };
        // A base's field is the base's to show: a private one is not the derived type's
        // (spec §4, T-0570).
        let declarer = self.cx.table.field_declarer(sym, &field.name);
        self.check_member_visible(declarer, &field.name, field.vis, field.span, name.span, "field");
        (self.cx.instantiate(sym, &args, &field.ty), Some(index))
    }

    // --- operators through traits (spec §11.2) -----------------------------

    /// Does this type need a trait to be compared or added, rather than being something the
    /// language handles itself?
    ///
    /// Everything except a user struct or union, and a generic parameter, keeps the built-in
    /// operator it has always had: integers, floats, `bool`, `char`, pointers, enums (which
    /// are named integers, §7.4) and slices are compared by the machine.
    /// An operand that is a `&T` of a type the machine compares and computes on — a number,
    /// `bool`, `char`, `str` or an enum — read as its `T`, as a reference reads as its value
    /// wherever one is wanted (spec §5.2). An operator has no type wanted of its operands,
    /// so without this `x > 2` on a `&i32` compared a reference with a number.
    fn read_operand(&mut self, c: Checked, at: &Expr) -> Checked {
        let Ty::Ref { inner, .. } = self.subst(&c.ty) else { return c };
        let machine = match &*inner {
            t if t.is_numeric() => true,
            Ty::Bool | Ty::Char | Ty::Str | Ty::ConstStr => true,
            Ty::Named { sym, .. } => {
                matches!(self.cx.table.get(*sym), Some(ItemSig::Enum { .. }))
            }
            _ => false,
        };
        if !machine {
            return c;
        }
        self.hir.expr(at.span, (*inner).clone(), hir::ExprKind::Deref(c.id))
    }

    /// `static_slice(p, n)`: the `n` elements `p` points at, as a `const &[]T`, which nothing
    /// ever kills. Only `unsafe` code calls it, promising the memory is never freed nor
    /// written for the rest of the program, as C keeps a table it never frees (spec §5.3,
    /// D-0176). A null `p` panics where it is called.
    fn static_slice_call(&mut self, e: &Expr, args: &[Expr]) -> Checked {
        let usize_ty = Ty::Int(IntTy::Usize);
        let p = self.expr(&args[0], None);
        let n = self.expr(&args[1], Some(&usize_ty));
        self.expect(&usize_ty, &n.ty, args[1].span);
        let elem = match self.subst(&p.ty) {
            Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } if *inner != Ty::Void => inner,
            t if t.is_wildcard() => return self.mk(e, Ty::Error, hir::ExprKind::Error),
            t => {
                let found = self.cx.name_of(&t);
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    args[0].span,
                    format!("`static_slice` takes a pointer to its elements, found `{found}`"),
                    "not a pointer to the elements",
                    "give it a `^T` to the first of the elements, `p as ^T` for a `^void` C \
                     gave (spec §5.3)",
                );
                return self.mk(e, Ty::Error, hir::ExprKind::Error);
            }
        };
        let name = "static_slice".to_owned();
        self.mk(e, Ty::ConstSlice(elem), hir::ExprKind::Builtin { name, args: vec![p.id, n.id] })
    }

    /// The left operand of `2.0 * v` as the implementation for a number that accepts `v`
    /// takes it, or `None` when there is none (spec §11.2, T-0753). An untyped number on
    /// the left, `2 * v`, takes the type of the one number that has one: it was checked
    /// with no context and settled on its own default, which may not be it.
    fn number_on_left(
        &mut self,
        trait_name: &str,
        method: &str,
        a: &Checked,
        b: &Checked,
        lhs: &Expr,
    ) -> Option<Checked> {
        let has = |this: &mut Self, t: &Ty| {
            let before = this.cx.diags.len();
            // The one an operand does not fit is returned too, for its diagnostic: not one.
            let found = this
                .select_operator_impl(trait_name, method, t, Some(&b.ty), Span::DUMMY)
                .is_some_and(|(_, sig)| {
                    sig.params.first().is_some_and(|p| assignable(&p.ty, &b.ty))
                });
            this.cx.diags.truncate(before);
            found
        };
        if has(self, &a.ty) {
            return Some(a.clone());
        }
        if !literal_shaped(lhs) {
            return None;
        }
        use dz_hir::ty::FloatTy::*;
        use IntTy::*;
        let mut numbers = vec![Ty::Float(F32), Ty::Float(F64)];
        if !matches!(a.ty, Ty::Float(_)) {
            numbers.extend([I32, I64, U32, U64, I8, I16, U8, U16, Isize, Usize].map(Ty::Int));
        }
        let fits: Vec<Ty> = numbers.into_iter().filter(|t| has(self, t)).collect();
        let [t] = fits.as_slice() else { return None };
        let a = self.expr(lhs, Some(t));
        Some(self.read_operand(a, lhs))
    }

    fn needs_operator_trait(&self, t: &Ty) -> bool {
        match t {
            Ty::Param(_) | Ty::Assoc(_) => true,
            Ty::Named { sym, .. } => matches!(
                self.cx.table.get(*sym),
                Some(ItemSig::Struct(_)) | Some(ItemSig::Union { .. })
            ),
            _ => false,
        }
    }

    /// The `Rhs` of whichever implementation of `trait_name` accepts `arg` (spec §11.2).
    ///
    /// Used as the expected type when the right operand is checked for real, so an untyped
    /// literal settles on the implementation's type rather than on its own default.
    fn operator_rhs_type(
        &mut self,
        trait_name: &str,
        method: &str,
        recv: &Ty,
        arg: &Ty,
    ) -> Option<Ty> {
        // A probe: the real call reports an ambiguity, so this one must not as well — and
        // an ambiguous operand is left untyped, or the real call would see it already
        // settled on the first implementation and have nothing to report.
        let before = self.cx.diags.len();
        let found = self.select_operator_impl(trait_name, method, recv, Some(arg), Span::DUMMY);
        let ambiguous = self.cx.diags.len() > before;
        self.cx.diags.truncate(before);
        if ambiguous {
            return None;
        }
        let (_, sig) = found?;
        sig.params.first().map(|p| p.ty.clone())
    }

    /// Which implementation of an operator's trait applies to this pair of operands.
    ///
    /// A type may implement `Mul<f32>` and `Mul<Vec2>` both, so the applicable one is the
    /// one whose `Rhs` accepts the right operand — not one built from the operand's type,
    /// which would miss `v * 3` where the literal is still untyped (spec §11.2).
    fn select_operator_impl(
        &mut self,
        trait_name: &str,
        method: &str,
        recv: &Ty,
        arg: Option<&Ty>,
        span: Span,
    ) -> Option<(TraitRef, FnSig)> {
        let trait_sym = self.cx.prelude_trait(trait_name)?;
        let self_ty = recv.peeled().clone();
        let declared = self.declared_traits_of(&self_ty);
        let found: Vec<(TraitRef, FnSig)> = self
            .cx
            .table
            .trait_closure(&declared, &self_ty)
            .into_iter()
            .filter(|r| r.trait_sym == trait_sym)
            .filter_map(|r| {
                let sig = self.cx.table.trait_method(&r, &self_ty, method)?;
                Some((r, sig))
            })
            .collect();
        if found.is_empty() {
            return None;
        }
        // An implementation that does not accept this operand is still returned when it is
        // the only one: the argument check then names both types, the better diagnostic.
        let sigs: Vec<FnSig> = found.iter().map(|(_, s)| s.clone()).collect();
        let i = self.pick_overload(&sigs, arg, span, method);
        found.into_iter().nth(i)
    }

    /// A method by name, read through `sym`'s instantiation — and when `sym` has several of
    /// that name, the one whose first parameter the first argument fits (spec §18.27).
    /// The method `name` of `sym` that a call with `args` reaches, and its method key when
    /// the name has several, which a call records (`mark_method_key`, T-0017).
    ///
    /// `recv_mut` is whether the receiver can be written, for a method call: a C++ class's
    /// `const` and non-`const` overloads with the same parameters are told apart by it, as
    /// C++ tells them apart by the object's constness (spec §15.3).
    fn method_by_args(
        &mut self,
        sym: SymbolId,
        type_args: &[Ty],
        name: &str,
        args: &[Expr],
        span: Span,
        recv_mut: Option<bool>,
    ) -> Option<(FnSig, Option<String>)> {
        let keys = self.cx.table.methods_sig(sym)?.overloads.get(name)?.clone();
        // A method of `Buffer<f32>` has `f32` wherever it wrote `T`.
        let found: Vec<(String, FnSig)> = keys
            .iter()
            .filter_map(|k| Some((k.clone(), self.cx.table.methods_sig(sym)?.methods.get(k)?)))
            .map(|(k, s)| (k, self.cx.instantiate_sig(sym, type_args, s)))
            .collect();
        if found.len() <= 1 {
            return found.into_iter().next().map(|(_, s)| (s, None));
        }
        let sigs: Vec<FnSig> = found.iter().map(|(_, s)| s.clone()).collect();
        // A C++ class's overloads are chosen as its free functions' are, by how many
        // arguments the call gives and then by their types (spec §15.3): C++ overloads on
        // arity, `widest(a, b)` and `widest(a, b, c)`, where Dazzle's own never do.
        let i = if self.cx.ws.module(self.cx.res.symbol(sym).module).foreign.is_some() {
            // `GetBodyInterface()` and `GetBodyInterface() const`: the receiver chooses.
            let twin = |i: usize| {
                (0..sigs.len()).any(|j| {
                    j != i
                        && sigs[j].is_mut != sigs[i].is_mut
                        && sigs[j].params.len() == sigs[i].params.len()
                        && sigs[j].params.iter().zip(&sigs[i].params).all(|(a, b)| a.ty == b.ty)
                })
            };
            let kept: Vec<usize> = match recv_mut {
                Some(m) => (0..sigs.len()).filter(|&i| !twin(i) || sigs[i].is_mut == m).collect(),
                None => (0..sigs.len()).collect(),
            };
            let narrowed: Vec<FnSig> = kept.iter().map(|&i| sigs[i].clone()).collect();
            kept[self.pick_by_args(&narrowed, args, span, &format!("`{name}`"), true)]
        } else {
            let arg = args.first().map(|a| self.expr_quiet(a));
            self.pick_overload(&sigs, arg.as_ref(), span, name)
        };
        found.into_iter().nth(i).map(|(k, s)| (s, Some(k)))
    }

    /// Which of several same-named methods a first argument picks (spec §18.27): the one
    /// its type fits, preferring an exact match and then the type an untyped literal would
    /// default to. A literal that fits several and defaults to none of them is ambiguous.
    /// With nothing fitting, the first is returned and the argument check reports.
    fn pick_overload(&mut self, sigs: &[FnSig], arg: Option<&Ty>, span: Span, name: &str) -> usize {
        let Some(arg) = arg else { return 0 };
        let first = |s: &FnSig| s.params.first().map(|p| p.ty.peeled().clone());
        let fits: Vec<usize> = (0..sigs.len())
            .filter(|&i| first(&sigs[i]).is_some_and(|p| assignable(&p, arg.peeled())))
            .collect();
        if fits.len() <= 1 {
            return fits.first().copied().unwrap_or(0);
        }
        for want in [arg.peeled().clone(), arg.defaulted()] {
            let exact: Vec<usize> =
                fits.iter().copied().filter(|&i| first(&sigs[i]).as_ref() == Some(&want)).collect();
            if exact.len() == 1 {
                return exact[0];
            }
        }
        let shown = self.cx.name_of(arg);
        self.cx.error_help(
            codes::AMBIGUOUS_CALL,
            span,
            format!("more than one `{name}` accepts `{shown}`"),
            "ambiguous call",
            "give the argument a type — `3 as i64`, say — so that exactly one fits \
             (spec §18.27)",
        );
        fits[0]
    }

    /// Which of a type's constructors a call reaches (spec §7.2): one that takes this many
    /// arguments — counting the ones its defaults supply — and whose parameters each
    /// argument fits. Several fitting is settled by exact types, as for an overload set
    /// (§18.27), and is otherwise ambiguous. With none fitting, the first that takes this
    /// many arguments is returned, and checking the arguments against it reports why.
    fn pick_ctor(&mut self, ctors: &[FnSig], args: &[Expr], span: Span, name: &str) -> usize {
        self.pick_by_args(ctors, args, span, &format!("constructor of `{name}`"), false)
    }

    /// An imported C++ function's overload, chosen as a constructor is (spec §15.3): by
    /// how many arguments the call gives, counting defaults, and then by their types,
    /// exact matches settling a tie. Returns `sym` itself when it is not overloaded.
    fn pick_foreign_overload(&mut self, sym: SymbolId, args: &[Expr], span: Span) -> SymbolId {
        let Some(set) = self.cx.res.overloads.get(&sym).cloned() else { return sym };
        let sigs: Vec<FnSig> = set
            .iter()
            .filter_map(|s| match self.cx.table.get(*s) {
                Some(ItemSig::Fn(f)) => Some(f.clone()),
                _ => None,
            })
            .collect();
        if sigs.len() != set.len() {
            return sym;
        }
        let name = self.cx.res.symbol(sym).name.clone();
        let index = self.pick_by_args(&sigs, args, span, &format!("`{name}`"), true);
        set[index]
    }

    /// The shared half of [`Self::pick_ctor`] and [`Self::pick_foreign_overload`]; `what`
    /// names the candidates in the ambiguity error, and `by_param` types each argument
    /// against each candidate's parameter rather than once on its own.
    fn pick_by_args(
        &mut self,
        ctors: &[FnSig],
        args: &[Expr],
        span: Span,
        what: &str,
        by_param: bool,
    ) -> usize {
        if ctors.len() <= 1 {
            return 0;
        }
        let positional = args.iter().take_while(|a| !matches!(a.kind, ExprKind::Named { .. }));
        let positional: Vec<&Expr> = positional.collect();
        let n = positional.len();
        // The names passed, which a candidate must have, past those given by position, and
        // with them every parameter it has no default for (spec §7.2).
        let names: Vec<&str> = args[n..]
            .iter()
            .filter_map(|a| match &a.kind {
                ExprKind::Named { name, .. } => Some(name.name.as_str()),
                _ => None,
            })
            .collect();
        let takes = |s: &FnSig| match s.variadic {
            Some(v) => n >= v,
            None if names.is_empty() => s.required() <= n && n <= s.params.len(),
            None => {
                let at = |m: &str| s.params.iter().position(|p| p.name == m);
                n <= s.params.len()
                    && names.iter().all(|m| at(m).is_some_and(|k| k >= n))
                    && s.params
                        .iter()
                        .enumerate()
                        .all(|(k, p)| k < n || p.has_default || names.contains(&p.name.as_str()))
            }
        };
        let by_count: Vec<usize> = (0..ctors.len()).filter(|&i| takes(&ctors[i])).collect();
        if by_count.len() <= 1 {
            return by_count.first().copied().unwrap_or(0);
        }
        let tys: Vec<Ty> = positional.iter().map(|a| self.expr_quiet(a)).collect();
        // An imported overload's arguments are typed as its own parameters would type them,
        // so a literal takes the type its context gives it: `"Flag"` is a `cstr` where one
        // is wanted, and a `str` with no context at all (spec §15.3).
        let per: Vec<Vec<Ty>> = (0..ctors.len())
            .map(|i| {
                if !by_param {
                    return tys.clone();
                }
                let params = &ctors[i].params;
                positional
                    .iter()
                    .enumerate()
                    .map(|(k, a)| match params.get(k) {
                        Some(p) => self.expr_quiet_as(a, &p.ty),
                        None => tys[k].clone(),
                    })
                    .collect()
            })
            .collect();
        // A generic struct's type parameter fits anything here: what it is solved to is
        // decided once the constructor is chosen. The type around it still has to fit, so
        // `items: List<T>` is not a candidate for `BinaryHeap(16)`, which only
        // `capacity: usize` takes.
        let fits = |i: usize, exact: bool| {
            let s = &ctors[i];
            s.params.iter().zip(&per[i]).take(s.variadic.unwrap_or(usize::MAX)).all(|(p, a)| {
                if p.ty.has_params() || a.is_wildcard() {
                    return !exact && (a.is_wildcard() || shape_fits(&p.ty, a));
                }
                if exact {
                    p.ty == *a || p.ty == a.defaulted()
                } else {
                    assignable(&p.ty, a)
                }
            })
        };
        let fitting: Vec<usize> = by_count.iter().copied().filter(|&i| fits(i, false)).collect();
        match fitting.as_slice() {
            [] => return by_count[0],
            [one] => return *one,
            _ => {}
        }
        let exact: Vec<usize> = fitting.iter().copied().filter(|&i| fits(i, true)).collect();
        if let [one] = exact.as_slice() {
            return *one;
        }
        let shown: Vec<String> = tys.iter().map(|t| self.cx.name_of(t)).collect();
        self.cx.error_help(
            codes::AMBIGUOUS_CALL,
            span,
            format!("more than one {what} accepts ({})", shown.join(", ")),
            if by_param { "ambiguous call" } else { "ambiguous constructor call" },
            if by_param {
                "give an argument a type — `3 as i64`, say — or pass the argument a default \
                 would have supplied, so that exactly one overload fits (spec §15.3)"
            } else {
                "give an argument a type — `3 as i64`, say — or pass the argument a default \
                 would have supplied, so that exactly one constructor fits (spec §7.2)"
            },
        );
        fitting[0]
    }

    /// Find the trait method an operator dispatches to, and build the call (spec §11.2).
    ///
    /// `None` means the operand does not implement the trait; the caller reports that,
    /// because only it knows which operator was written.
    fn operator_call(
        &mut self,
        trait_name: &str,
        method: &str,
        recv: &Checked,
        arg: Option<&Checked>,
        arg_expr: Option<&Expr>,
        span: Span,
    ) -> Option<Checked> {
        let arg_ty = arg.map(|a| a.ty.clone());
        let (r, sig) =
            self.select_operator_impl(trait_name, method, &recv.ty, arg_ty.as_ref(), span)?;
        let trait_sym = r.trait_sym;
        // A C++ operator from a header no recipe vouches for may keep the object it is
        // given, as any C++ method may (spec §15.2, D-0094), and one its recipe does not
        // mark `thread_safe` runs on the main thread only (§22.5). `sig` is the trait's, so
        // the implementation says which.
        let imp = self.cx.table.impl_of(&r, recv.ty.peeled()).and_then(|(idx, _)| {
            let imp = &self.cx.table.impls()[idx];
            imp.foreign.and(imp.methods.get(method).cloned())
        });
        if let Some(f) = imp {
            let name = format!("{trait_name}::{method}");
            self.require_unsafe_call(span, &f, &name);
            self.note_main_thread_call(span, &f, &name);
        }

        let mut arg_ids = Vec::new();
        if let (Some(a), Some(e)) = (arg, arg_expr) {
            let want = sig.params.first().map(|p| p.ty.clone()).unwrap_or(Ty::Error);
            // `Eq::eq` takes `&Self`, so borrow the operand rather than passing it —
            // otherwise a move-only type would be consumed by `==`. A temporary has nothing
            // to borrow and nothing to consume, so it goes by value and C++ binds it to the
            // `const T&` parameter itself.
            let id = match (&want, self.place_mutability(e).is_some()) {
                // `a == Vec3{…}`: a temporary goes by value, bound by C++ to the `const T&`.
                (Ty::Ref { mutable: false, inner }, false) if assignable(inner, &a.ty) => a.id,
                (Ty::Ref { mutable: false, .. }, true) => {
                    self.hir
                        .expr(
                            e.span,
                            Ty::reference(false, a.ty.clone()),
                            hir::ExprKind::Ref { mutable: false, place: a.id, temporary: false },
                        )
                        .id
                }
                _ => {
                    self.expect(&want, &a.ty, e.span);
                    a.id
                }
            };
            arg_ids.push(id);
        }

        let callee = hir::Callee::Method {
            recv: recv.id,
            owner: trait_sym,
            name: method.to_owned(),
            method_args: Vec::new(),
        };
        let node =
            self.hir.expr(span, sig.ret.clone(), hir::ExprKind::Call { callee, args: arg_ids });
        Some(node)
    }

    /// `a == b` and `a < b` on a user type (spec §11.2).
    ///
    /// `==`/`!=` go to `Eq::eq`. The four orderings go to `Ord::cmp` and then compare its
    /// `Ordering` against the variant that answers the question — so a type implements one
    /// method and gets four operators, and `<` and `>=` cannot disagree with each other.
    fn comparison_through_trait(
        &mut self,
        op: BinaryOp,
        a: &Checked,
        b: &Checked,
        rhs: &Expr,
        e: &Expr,
    ) -> Checked {
        use BinaryOp::*;
        let equality = matches!(op, Eq | Ne);
        let (trait_name, method) = if equality { ("Eq", "eq") } else { ("Ord", "cmp") };
        let Some(call) = self.operator_call(trait_name, method, a, Some(b), Some(rhs), e.span)
        else {
            self.operator_needs_trait(op.as_str(), a.ty.peeled(), trait_name, e.span);
            return self.mk(e, Ty::Bool, hir::ExprKind::Error);
        };

        if equality {
            // `!=` is `!eq(...)`; there is no separate `ne` to get out of step with `eq`.
            return match op {
                Ne => self.mk(
                    e,
                    Ty::Bool,
                    hir::ExprKind::Unary { op: UnaryOp::Not, operand: call.id },
                ),
                _ => call,
            };
        }

        // `cmp` yields an `Ordering`; each operator is one comparison against one variant.
        // `<` and `>` test for the variant, `<=` and `>=` test for its opposite.
        let (variant, negate) = match op {
            Lt => ("Less", false),
            Gt => ("Greater", false),
            Le => ("Greater", true),
            _ => ("Less", true),
        };
        let Some(ordering) = self.cx.prelude_enum("Ordering") else {
            return self.mk(e, Ty::Bool, hir::ExprKind::Error);
        };
        let index = match self.cx.table.get(ordering) {
            Some(ItemSig::Enum { variants, .. }) => variants.iter().position(|v| v.name == variant),
            _ => None,
        };
        let Some(index) = index else {
            return self.mk(e, Ty::Bool, hir::ExprKind::Error);
        };
        let want = self.hir.expr(
            e.span,
            Ty::plain(ordering),
            hir::ExprKind::EnumVariant { owner: ordering, index },
        );
        self.mk(
            e,
            Ty::Bool,
            hir::ExprKind::Binary { op: if negate { Ne } else { Eq }, lhs: call.id, rhs: want.id },
        )
    }

    /// An operator its operand's type does not provide (spec §11.2).
    /// `a += b` where `a` is not a number: `a.add_assign(b)`, through the trait the operator
    /// names, which changes `a` in place (spec §11.2, D-0131). The value is evaluated first,
    /// as for every assignment (§18.49), into a local no source can name, then the call is
    /// made on the place: `{ let rhs·assign = b; a.add_assign(rhs·assign) }`.
    fn assign_through_trait(
        &mut self,
        op: AssignOp,
        target: &Checked,
        target_ast: &Expr,
        value: &Expr,
        span: Span,
    ) -> hir::StmtKind {
        let (trait_name, method) = match op {
            AssignOp::Sub => ("SubAssign", "sub_assign"),
            AssignOp::Mul => ("MulAssign", "mul_assign"),
            AssignOp::Div => ("DivAssign", "div_assign"),
            AssignOp::Rem => ("RemAssign", "rem_assign"),
            _ => ("AddAssign", "add_assign"),
        };
        // As `v * 2` is checked (spec §11.2): once to see which implementation applies, then
        // against its `Rhs`, so the `2` of `v *= 2` is the `f32` of `MulAssign<f32>` and
        // not an `i32` handed to `MulAssign<Vec2>` (T-0753).
        let probe = self.expr_quiet(value);
        let want = self.operator_rhs_type(trait_name, method, &target.ty, &probe);
        self.push();
        let v = self.expr(value, want.as_ref());
        self.require_mutable(target_ast);
        let rhs = self.bind("rhs·assign", v.ty.clone(), false, LocalKind::Let, value.span);
        let held = hir::StmtKind::Let { local: Some(rhs), init: Some(v.id) };
        let held = self.hir.stmt(value.span, held);
        let read = self.hir.expr(value.span, v.ty.clone(), hir::ExprKind::Local(rhs)).id;
        let arg = Checked { ty: v.ty.clone(), id: read };
        // What the type takes on the right, so a value none of them accepts is named as
        // such, not as a mismatch with whichever implementation was nearest.
        let accepted = self.assign_operands(trait_name, method, &target.ty);
        let fits = v.ty.is_wildcard() || accepted.iter().any(|t| assignable(t, &v.ty));
        let call = if fits {
            self.operator_call(trait_name, method, target, Some(&arg), Some(value), span)
        } else {
            None
        };
        self.pop();
        let Some(call) = call else {
            if !v.ty.is_wildcard() {
                let shown = self.cx.name_of(target.ty.peeled());
                let rhs_ty = self.cx.name_of(&v.ty);
                let o = op.as_str();
                let takes: Vec<String> =
                    accepted.iter().map(|t| format!("`{}`", self.cx.name_of(t))).collect();
                let help = if takes.is_empty() {
                    format!(
                        "on a type that is not a number, `{o}` is its `{trait_name}` (spec \
                         §11.2): implement `impl {trait_name}<{rhs_ty}> for {shown} {{ … }}`"
                    )
                } else {
                    format!(
                        "`{shown}` takes {} on the right of `{o}` (spec §11.2)",
                        takes.join(", ")
                    )
                };
                self.cx.error_help(
                    codes::INVALID_OPERANDS,
                    target_ast.span,
                    format!("`{o}` cannot be applied to `{shown}` with a `{rhs_ty}`"),
                    format!("`{shown}` does not implement `{trait_name}<{rhs_ty}>`"),
                    help,
                );
            }
            return hir::StmtKind::Error;
        };
        let call = self.hir.stmt(span, hir::StmtKind::Expr(call.id));
        let block = self.hir.block(span, vec![held, call]);
        let block = self.hir.expr(span, Ty::Void, hir::ExprKind::Block(block)).id;
        hir::StmtKind::Expr(block)
    }

    /// The right-hand types `recv`'s implementations of the operator trait `trait_name` take,
    /// found as `select_operator_impl` finds them, and reporting nothing.
    fn assign_operands(&mut self, trait_name: &str, method: &str, recv: &Ty) -> Vec<Ty> {
        let Some(trait_sym) = self.cx.prelude_trait(trait_name) else { return Vec::new() };
        let self_ty = recv.peeled().clone();
        let declared = self.declared_traits_of(&self_ty);
        self.cx
            .table
            .trait_closure(&declared, &self_ty)
            .into_iter()
            .filter(|r| r.trait_sym == trait_sym)
            .filter_map(|r| self.cx.table.trait_method(&r, &self_ty, method))
            .filter_map(|sig| sig.params.first().map(|p| p.ty.clone()))
            .collect()
    }

    /// Whether `==` on `t` is the machine's own: a number, `bool`, `char`, an enum or text,
    /// so an optional of it compares with a value of it directly (D-0132).
    fn machine_comparable(&self, t: &Ty) -> bool {
        matches!(
            t,
            Ty::Int(_)
                | Ty::Float(_)
                | Ty::Bool
                | Ty::Char
                | Ty::Str
                | Ty::ConstStr
                | Ty::IntLit
                | Ty::FloatLit
        ) || self.cx.table.is_enum(t)
    }

    fn operator_needs_trait(&mut self, op: &str, t: &Ty, trait_name: &str, span: Span) {
        let shown = self.cx.name_of(t);
        let skipped = self
            .cx
            .prelude_trait(trait_name)
            .and_then(|tr| Some((tr, self.cx.table.not_inherited_from(t, tr)?)));
        // A type parameter is given a trait by its bound, not by an `impl` (T-0593).
        let help = if let Some((tr, base)) = skipped {
            self.not_inherited_help(t, tr, base)
        } else if matches!(t, Ty::Param(_)) {
            format!(
                "operators are traits (spec §11.2): bound `{shown}` by it, `{shown}: \
                 {trait_name}`, and the body may use `{op}` on it (spec §8.2)"
            )
        } else {
            format!(
                "operators are traits (spec §11.2) — implement it: `impl {trait_name} for \
                 {shown} {{ … }}`"
            )
        };
        self.cx.error_help(
            codes::UNSATISFIED_BOUND,
            span,
            format!("`{op}` cannot be applied to `{shown}`"),
            format!("`{shown}` does not implement `{trait_name}`"),
            help,
        );
    }

    /// The help for `t`, which does not inherit `base`'s implementation of a
    /// `#[not_inherited]` trait because it adds fields (spec §7.3, T-0619): the
    /// implementation to write, with the base's part through the base's own.
    fn not_inherited_help(&self, t: &Ty, trait_sym: SymbolId, base: SymbolId) -> String {
        let shown = self.cx.name_of(t);
        let base_name = self.cx.res.symbol(base).name.clone();
        let tr = self.cx.res.symbol(trait_sym).name.clone();
        let field = t
            .named()
            .and_then(|sym| self.cx.table.struct_sig(sym))
            .and_then(|s| s.fields.get(s.inherited))
            .map(|f| f.name.clone());
        let example = match (self.cx.table.prelude_names_of(trait_sym), field) {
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

    // --- calling a generic (spec §8.1, §8.4) -------------------------------

    /// Work out a generic call's type arguments and return the concrete signature.
    ///
    /// Arguments may be written (`largest<Score>(a, b)`) or inferred from the argument
    /// types. Inference is deliberately simple — one pass, structural, no backtracking —
    /// because definition-site checking has already done the hard part: the body was
    /// verified against the bounds, so all that is left here is to pick the types and check
    /// they satisfy those bounds.
    fn solve_call(
        &mut self,
        sig: &FnSig,
        seg: &PathSegment,
        args: &[Expr],
        span: Span,
        name: &str,
        handle: bool,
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
        } else {
            // Each argument is checked once, without an expected type, and its type is
            // matched against the parameter's to solve for the parameters it mentions.
            // A closure is looked at last, with the types solved by then: its parameters'
            // types come from where it is passed, and its result, when it writes none, from
            // its body, `it.map(fn(x) { return x * 2 })` solving `U` (spec §7.8, §8.1).
            let is_closure = |a: &Expr| matches!(a.kind, ExprKind::Closure(_));
            let paired = paired_args(sig, args);
            for &(a, k) in &paired {
                let p = &sig.params[k];
                if !p.ty.has_params() || is_closure(a) {
                    continue;
                }
                let actual = self.expr_quiet(a);
                unify(&p.ty, &actual.defaulted(), &mut map);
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
                    format!("write it out: `{name}<{t}>(…)` (spec §8.1)"),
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
    fn no_method_type_args(&mut self, generics: &[Type], name: &Ident) {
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
    fn fn_value_type_args(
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
    fn solve_method(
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
        self.solve_call(&sig, seg, args, span, name, false)
    }

    /// Does the type chosen for a parameter satisfy the parameter's bounds (spec §8.1)? Each
    /// one it does not is reported, and the answer is `false`.
    ///
    /// The bounds are written in terms of the parameter, so `T: Mul` is `T: Mul<T>`; when
    /// `T` is solved to `Vec3` the obligation becomes `Mul<Vec3>`, which is why the bound is
    /// substituted before it is checked, with every parameter the call solved, so a bound
    /// naming another, `B: From<A>`, is checked against what `A` was solved to.
    fn check_bounds(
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
    fn trait_out_of_reach(&self, tr: SymbolId) -> bool {
        let s = self.cx.res.symbol(tr);
        !dz_resolve::visible_from(s.vis, s.module, self.cx.module)
    }

    /// The help for a bound on such a trait, in place of telling the program to implement it.
    fn out_of_reach_help(&self, tr: SymbolId) -> String {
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
    fn satisfies(&self, t: &Ty, wanted: &TraitRef) -> bool {
        self.cx.table.implements(t, wanted)
    }

    /// What `t` is known to implement: a parameter's bounds, or the traits the `impl`s that
    /// apply to it implement (spec §7.6).
    fn declared_traits_of(&self, t: &Ty) -> Vec<TraitRef> {
        if ty::is_abstract(t) {
            self.cx.table.abstract_bounds(t)
        } else {
            self.cx.table.traits_of(t)
        }
    }

    /// What `for x in it` binds `x` to when `it` implements the prelude's `Iterate`: the
    /// implementer's chosen `Item`, read off `get` (spec §8.5, §10.4). `None` when the type
    /// does not implement it at all.
    fn iterate_item(&mut self, t: &Ty, span: Span) -> Option<Ty> {
        let t = self.subst(t);
        let iterate = self.cx.prelude_trait("Iterate")?;
        let r = TraitRef { trait_sym: iterate, args: Vec::new(), span };
        if !self.satisfies(&t, &r) {
            return None;
        }
        // Through a bound, `T: Iterate`, this is the projection `T::Item`, which
        // monomorphization replaces with the implementer's choice (spec §8.5).
        let sig = self.cx.table.trait_method(&r, &t, "get")?;
        Some(sig.ret)
    }

    /// `v.name(…)` reaching a trait's method through an implementation for `v`'s type (spec
    /// §7.6) — one the `impl` writes, or a default the trait supplies. `None` when no
    /// implementation provides `name`.
    ///
    /// A type's own methods have already been tried, so they win over a trait's. Two
    /// implementations of one trait at different arguments are chosen between by the first
    /// argument (§18.27); two *traits* both providing `name` is ambiguous, and the answer is
    /// to name the trait: `Describe::name(&v)`.
    #[allow(clippy::too_many_arguments)]
    fn trait_method_call(
        &mut self,
        recv: &Checked,
        base: &Expr,
        peeled: &Ty,
        name: &Ident,
        generics: &[Type],
        args: &[Expr],
        e: &Expr,
    ) -> Option<Checked> {
        let span = e.span;
        if self.is_special_trait_method(peeled, name) {
            return Some(self.special_member_called(name, args, e));
        }
        let mut found: Vec<(SymbolId, FnSig)> = Vec::new();
        for (idx, r, _) in self.cx.table.impls_for(peeled) {
            let own = self.cx.table.impls()[idx].methods.get(&name.name);
            let written = own.is_some();
            // Called on the type, the method is the implementation's, and its parameters
            // are passed by the names it gives them (spec §7.2).
            let own_names: Option<Vec<String>> =
                own.map(|m| m.params.iter().map(|p| p.name.clone()).collect());
            let default = self
                .cx
                .table
                .struct_sig(r.trait_sym)
                .and_then(|s| s.methods.get(&name.name))
                .is_some_and(|m| m.has_body);
            if !written && !default {
                continue;
            }
            if let Some(mut sig) = self.cx.table.trait_method(&r, peeled, &name.name) {
                if let Some(names) = own_names.filter(|n| n.len() == sig.params.len()) {
                    for (p, n) in sig.params.iter_mut().zip(names) {
                        p.name = n;
                    }
                }
                found.push((r.trait_sym, sig));
            }
        }
        if found.is_empty() {
            return None;
        }
        let (trait_sym, sig) = if found.len() == 1 {
            found.remove(0)
        } else if found.iter().all(|(t, _)| *t == found[0].0) {
            let sigs: Vec<FnSig> = found.iter().map(|(_, s)| s.clone()).collect();
            let arg = args.first().map(|a| self.expr_quiet(a));
            let i = self.pick_overload(&sigs, arg.as_ref(), span, &name.name);
            found.swap_remove(i)
        } else {
            let traits: Vec<String> =
                found.iter().map(|(t, _)| self.cx.res.symbol(*t).name.clone()).collect();
            let first = traits[0].clone();
            self.cx.error_help(
                codes::AMBIGUOUS_CALL,
                name.span,
                format!("`{}` is provided by both `{}`", name.name, traits.join("` and `")),
                "ambiguous method",
                format!(
                    "name the trait to choose one: `{first}::{}(&v, …)` (spec §7.6)",
                    name.name
                ),
            );
            found.remove(0)
        };
        if sig.is_mut {
            self.require_mutable_receiver(base, &recv.ty, &name.name);
        }
        if sig.is_unsafe {
            self.require_unsafe_call(span, &sig, &name.name);
        }
        // A trait's method may have type parameters of its own, solved here as a struct
        // method's are; the implementation's instance is chosen by monomorphization (D-0108).
        let written =
            PathSegment { span: name.span, name: name.clone(), generics: generics.to_vec() };
        let (sig, method_args) = self.solve_method(sig, Some(&written), args, span, &name.name);
        let args = self.check_args(&sig, args, span, &name.name);
        let ty = fallible_result(&sig, self.subst(&sig.ret));
        let callee = hir::Callee::Method {
            recv: recv.id,
            owner: trait_sym,
            name: name.name.clone(),
            method_args,
        };
        Some(self.mk(e, ty, hir::ExprKind::Call { callee, args }))
    }

    /// `move(x)`, written where `x` alone now means the same (D-0106): `DZ0423`, with the fix
    /// that unwraps it. Certain: where `x` owns something it moves anyway, and where it is
    /// plain data the move and the copy are the same bytes, the source unread after either.
    fn move_removed(&mut self, e: &Expr, inner: &Expr) {
        let edits = vec![
            dz_diag::Edit {
                file: self.cx.file,
                span: Span { start: e.span.start, end: inner.span.start },
                text: String::new(),
            },
            dz_diag::Edit {
                file: self.cx.file,
                span: Span { start: inner.span.end, end: e.span.end },
                text: String::new(),
            },
        ];
        self.cx.diags.push(
            dz_diag::Diagnostic::error(codes::MOVE_REMOVED, "`move` is no longer written")
                .at(self.cx.file, e.span, "write the value alone")
                .with_help(
                    "a value that is not plain data moves wherever it is used by value, and \
                     plain data copies, so `move(x)` is `x`; write `x.clone()` to keep a copy \
                     (D-0106)",
                )
                .with_fix("remove `move(…)`", edits),
        );
    }

    /// `a.clone()`: the value `a` reaches, read by value as a copy (spec §6.3, D-0106). It
    /// is the place itself, through any reference or pointer the receiver is, so every
    /// later phase sees the copy it always built — in its placement, by the type's `impl
    /// Clone` or field by field — and the body lists it so that no read of it is a move.
    fn clone_call(&mut self, recv: Checked, name: &Ident, e: &Expr) -> Checked {
        let mut value = recv;
        while let Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } =
            &value.ty
        {
            let inner = (**inner).clone();
            value = self.hir.expr(e.span, inner, hir::ExprKind::Deref(value.id));
        }
        let ty = self.subst(&value.ty);
        if ty.is_wildcard() {
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        }
        if !self.cx.table.copyable(&ty) {
            let shown = self.cx.name_of(&ty);
            let why = self
                .cx
                .table
                .move_only_because(&ty)
                .unwrap_or_else(|| "it owns a resource".to_owned());
            let help = if ty::is_abstract(&ty) {
                format!("{why}: bound it by `Clone`, or move the value instead")
            } else {
                format!(
                    "{why}: move the value instead, or give `{shown}` an `impl Clone` (spec \
                     §6.3)"
                )
            };
            self.cx.error_help(
                codes::IMPLICIT_COPY,
                name.span,
                format!("`{shown}` cannot be cloned"),
                "not `Clone`",
                help,
            );
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        }
        // The read is the receiver's own node: a second node for it would leave the first
        // one built and unreachable, which every pass walking the arena would then meet.
        self.hir.mark_clone(value.id);
        value
    }

    /// Is `name` `drop` or `clone` on a type whose `impl Drop` / `impl Clone` provides it?
    /// Those are the destructor and the copy constructor, and nothing calls them by name:
    /// `a.clone()`, with no argument, is the clone, and never reaches here.
    fn is_special_trait_method(&self, ty: &Ty, name: &Ident) -> bool {
        let trait_named = match name.name.as_str() {
            "drop" => "Drop",
            "clone" => "Clone",
            _ => return false,
        };
        let Some(special) = self.cx.prelude_trait(trait_named) else { return false };
        self.cx.table.traits_of(ty).iter().any(|r| r.trait_sym == special)
    }

    /// `x.drop()` or `x.clone(y)`: both run by themselves — at the end of the scope, and on
    /// every clone (spec §6.4, §6.5) — so calling one would run it twice.
    fn special_member_called(&mut self, name: &Ident, args: &[Expr], e: &Expr) -> Checked {
        let help = if name.name == "drop" {
            "a value's `drop` runs by itself at the end of its scope; to end its life early, \
             write `let _ = x`, which moves it nowhere and drops it there (spec §6.5)"
        } else {
            "an `impl Clone`'s `clone` fills in a value at its defaults, and runs by itself: \
             write `a.clone()`, with no argument, for a copy of `a` (spec §6.3)"
        };
        self.cx.error_help(
            codes::NO_SUCH_METHOD,
            name.span,
            format!("`{}` cannot be called by name", name.name),
            "runs by itself",
            help,
        );
        for a in args {
            self.expr(a, None);
        }
        self.mk(e, Ty::Error, hir::ExprKind::Error)
    }

    /// Is `name` on `sym` a function with no receiver? Overloads of one name agree on it:
    /// a receiver-less overload beside a method would make `T::name(x)` mean two things.
    fn is_associated_fn(&self, sym: SymbolId, name: &str) -> bool {
        let Some(s) = self.cx.table.methods_sig(sym) else { return false };
        let Some(keys) = s.overloads.get(name) else { return false };
        keys.iter().filter_map(|k| s.methods.get(k)).any(|m| m.takes_self.is_none())
    }

    /// `T::zero()`, `Self::zero()` and `Small::zero()`: a function a trait declares with no
    /// receiver, called on a type that implements the trait (spec §7.6, D-0123). On a type
    /// parameter, or `Self` in a trait's default, through its bounds; on a concrete type,
    /// through its implementations, where a function of the type's own of that name wins.
    /// `None` when the path is not one of these, so the caller goes on as before; and for
    /// a concrete type that has no such function, after reporting it (DZ0305), since the
    /// resolver left the name for this to decide.
    fn trait_fn_call(
        &mut self,
        prefix: &Path,
        seg: &PathSegment,
        args: &[Expr],
        e: &Expr,
    ) -> Option<Checked> {
        let span = e.span;
        let name = &seg.name;
        let head = prefix.segments.last()?;
        let single = prefix.segments.len() == 1;
        let is_param = single
            && (head.name.name == "Self" || self.cx.param_in_scope(&head.name.name).is_some());
        let declared = if is_param { None } else { self.path_symbol(prefix) };
        let builtin =
            single && declared.is_none() && crate::builtin_type(&head.name.name).is_some();
        let concrete_type = declared.filter(|s| {
            matches!(
                self.cx.res.symbol(*s).kind,
                SymbolKind::Struct | SymbolKind::Union | SymbolKind::Enum
            )
        });
        if !is_param && concrete_type.is_none() && !builtin {
            return None;
        }
        // A type's own member of the name is the type's: its function, method or variant.
        if let Some(sym) = concrete_type {
            if self.cx.res.symbol(sym).member(&name.name).is_some()
                || self
                    .cx
                    .table
                    .methods_sig(sym)
                    .is_some_and(|s| s.overloads.contains_key(&name.name))
            {
                return None;
            }
        }
        // A builtin is named as itself: `str` alone is not a type a value has (§5.3).
        let ty = match builtin.then(|| crate::builtin_type(&head.name.name)).flatten() {
            Some(t) => t,
            None => self
                .cx
                .lower_type(&Type { span: prefix.span, kind: TypeKind::Path(prefix.clone()) }),
        };
        let ty = self.subst(&ty);
        if ty.is_wildcard() {
            return None;
        }
        // In a trait's own default body `Self` is spelled as the trait, and each
        // implementer's copy says itself (`replace_ty`): its functions are the trait's.
        let own_trait = match &ty {
            Ty::Named { sym, .. } if self.cx.res.symbol(*sym).kind == SymbolKind::Trait => {
                Some(*sym)
            }
            _ => None,
        };
        let abstract_ty = ty::is_abstract(&ty) || own_trait.is_some();
        let refs: Vec<TraitRef> = if let Some(t) = own_trait {
            let args = self.cx.table.type_params(t).iter().map(ParamDef::as_arg).collect();
            let root = TraitRef { trait_sym: t, args, span: prefix.span };
            self.cx.table.trait_closure(&[root], &ty)
        } else if ty::is_abstract(&ty) {
            let bounds = self.cx.table.abstract_bounds(&ty);
            self.cx.table.trait_closure(&bounds, &ty)
        } else {
            let mut refs = self.cx.table.traits_of(&ty);
            // `Kind::from_value(n)`: an enum has `Enum` with no `impl` to find (D-0130).
            if let Some(t) = self.cx.table.prelude_trait_named("Enum") {
                if self.cx.table.is_dazzle_enum(&ty) {
                    refs.push(TraitRef { trait_sym: t, args: Vec::new(), span: prefix.span });
                }
            }
            refs
        };
        let mut found: Vec<(SymbolId, FnSig)> = Vec::new();
        for r in &refs {
            let Some(declared) =
                self.cx.table.struct_sig(r.trait_sym).and_then(|s| s.methods.get(&name.name))
            else {
                continue;
            };
            if declared.takes_self.is_some() || found.iter().any(|(t, _)| *t == r.trait_sym) {
                continue;
            }
            // A concrete type's implementation writes it, or the trait gives a body, or the
            // type has the trait with no `impl` at all, as an enum has `Enum`.
            let built_in = self
                .cx
                .table
                .prelude_names_of(r.trait_sym)
                .is_some_and(|n| self.cx.table.builtin_implements(&ty, n, &r.args));
            if !abstract_ty && !declared.has_body && !built_in {
                let written = self.cx.table.impls_for(&ty).iter().any(|(idx, ir, _)| {
                    ir.trait_sym == r.trait_sym
                        && self.cx.table.impls()[*idx].methods.contains_key(&name.name)
                });
                if !written {
                    continue;
                }
            }
            if let Some(sig) = self.cx.table.trait_method(r, &ty, &name.name) {
                found.push((r.trait_sym, sig));
            }
        }
        let shown = self.cx.name_of(&ty);
        if found.is_empty() && concrete_type.is_some() {
            if let Some(c) = self.type_trait_method_call(&ty, &refs, seg, args, e) {
                return Some(c);
            }
        }
        if found.is_empty() {
            // A builtin's own functions, `str::from_utf8`, are found where they always were.
            if is_param || builtin {
                return None;
            }
            self.cx.error(
                codes::NO_SUCH_MEMBER,
                name.span,
                format!("`{shown}` has no member `{}`", name.name),
                "not found",
            );
            for a in args {
                self.expr(a, None);
            }
            return Some(self.mk(e, Ty::Error, hir::ExprKind::Error));
        }
        if found.len() > 1 {
            let traits: Vec<String> =
                found.iter().map(|(t, _)| self.cx.res.symbol(*t).name.clone()).collect();
            self.cx.error_help(
                codes::AMBIGUOUS_CALL,
                name.span,
                format!("`{}` is provided by both `{}`", name.name, traits.join("` and `")),
                "ambiguous function",
                format!(
                    "the call names only the type, `{shown}`, so it cannot choose between them; \
                     rename one of the functions (spec §7.6)"
                ),
            );
        }
        let (trait_sym, sig) = found.swap_remove(0);
        if sig.is_unsafe {
            self.require_unsafe_call(span, &sig, &name.name);
        }
        let shown = format!("{shown}::{}", name.name);
        let (sig, method_args) = self.solve_method(sig, Some(seg), args, span, &shown);
        let checked_args = self.check_args(&sig, args, span, &name.name);
        let ret = fallible_result(&sig, self.subst(&sig.ret));
        let callee =
            hir::Callee::TraitFn { trait_sym, self_ty: ty, name: name.name.clone(), method_args };
        Some(self.mk(e, ret, hir::ExprKind::Call { callee, args: checked_args }))
    }

    /// `Vec2::eq(self, rhs)`: a trait's method with a receiver, named through a concrete
    /// type, is that type's implementation, called on a receiver that is one or inherits
    /// from one, as `Base::method(self, …)` is a base's own method (spec §7.3, T-0619). It is
    /// how a derived struct that adds fields writes `Eq`, which it does not inherit, on its
    /// base's. The receiver is converted to the type, so the base's implementation runs, not
    /// the derived one that is calling it. `None` when no trait the type has gives it one.
    fn type_trait_method_call(
        &mut self,
        ty: &Ty,
        refs: &[TraitRef],
        seg: &PathSegment,
        args: &[Expr],
        e: &Expr,
    ) -> Option<Checked> {
        let name = &seg.name;
        let span = e.span;
        let mut found: Vec<(SymbolId, FnSig)> = Vec::new();
        for r in refs {
            let takes_self = self
                .cx
                .table
                .struct_sig(r.trait_sym)
                .and_then(|s| s.methods.get(&name.name))
                .is_some_and(|m| m.takes_self.is_some());
            if !takes_self || found.iter().any(|(t, _)| *t == r.trait_sym) {
                continue;
            }
            if let Some(sig) = self.cx.table.trait_method(r, ty, &name.name) {
                found.push((r.trait_sym, sig));
            }
        }
        if found.len() != 1 {
            return None;
        }
        let (trait_sym, sig) = found.swap_remove(0);
        let shown = format!("{}::{}", self.cx.name_of(ty), name.name);
        let Some((first, rest)) = args.split_first() else {
            self.cx.error_help(
                codes::WRONG_ARG_COUNT,
                span,
                format!("`{shown}` needs the value to call it on"),
                "no receiver",
                format!("pass it first: `{shown}(self, …)` (spec §7.3)"),
            );
            return Some(self.mk(e, Ty::Error, hir::ExprKind::Error));
        };
        let recv_expr = match &first.kind {
            ExprKind::Ref { expr, .. } => expr.as_ref(),
            _ => first,
        };
        let recv = self.expr(recv_expr, None);
        let peeled = recv.ty.peeled().clone();
        let fits = peeled == *ty
            || match (ty, &peeled) {
                (Ty::Named { sym: b, args: ba }, Ty::Named { sym: d, args: da }) => {
                    self.is_base_of(*b, ba, *d, da)
                }
                _ => false,
            };
        if !fits {
            if !peeled.is_wildcard() {
                let have = self.cx.name_of(&recv.ty);
                let want = self.cx.name_of(ty);
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    first.span,
                    format!("`{have}` is not a `{want}`"),
                    format!("not a `{want}`"),
                    format!(
                        "`{shown}` is called on a `{want}` or on something that inherits from \
                         one (spec §7.3)"
                    ),
                );
            }
            for a in rest {
                self.expr(a, None);
            }
            return Some(self.mk(e, Ty::Error, hir::ExprKind::Error));
        }
        if sig.is_mut {
            self.require_mutable_receiver(recv_expr, &recv.ty, &name.name);
        }
        if sig.is_unsafe {
            self.require_unsafe_call(span, &sig, &name.name);
        }
        // As `ty` itself, so the call reaches its implementation: a reference to the
        // derived value, converted to one to its base, which it begins with.
        let recv_id = if peeled == *ty {
            recv.id
        } else {
            let mutable = sig.is_mut;
            let reference = if matches!(recv.ty, Ty::Ref { .. }) {
                recv.id
            } else {
                let r = Ty::reference(mutable, peeled.clone());
                let kind = hir::ExprKind::Ref { mutable, place: recv.id, temporary: false };
                self.hir.expr(first.span, r, kind).id
            };
            let as_base = Ty::reference(mutable, ty.clone());
            let cast = hir::ExprKind::Cast { operand: reference, explicit: false };
            self.hir.expr(first.span, as_base, cast).id
        };
        let (sig, method_args) = self.solve_method(sig, Some(seg), rest, span, &shown);
        let checked_args = self.check_args(&sig, rest, span, &name.name);
        let ret = fallible_result(&sig, self.subst(&sig.ret));
        let callee = hir::Callee::Method {
            recv: recv_id,
            owner: trait_sym,
            name: name.name.clone(),
            method_args,
        };
        Some(self.mk(e, ret, hir::ExprKind::Call { callee, args: checked_args }))
    }

    /// `Quat::identity()`, `Buffer<f32>::with_capacity(8)` (spec §7.3).
    fn associated_call(
        &mut self,
        owner: SymbolId,
        prefix: &Path,
        seg: &PathSegment,
        args: &[Expr],
        e: &Expr,
    ) -> Checked {
        let span = e.span;
        let name = &seg.name;
        // Written on the path, or — inside the type's own body — its parameters in scope.
        let generic = !self.cx.table.type_params(owner).is_empty();
        let type_args = match prefix.segments.last() {
            Some(seg) if generic => self.cx.type_args(owner, seg),
            _ => Vec::new(),
        };
        let Some((sig, key)) = self.method_by_args(owner, &type_args, &name.name, args, span, None)
        else {
            for a in args {
                self.expr(a, None);
            }
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };
        self.check_member_visible(owner, &name.name, sig.vis, sig.span, name.span, "function");
        if sig.is_unsafe {
            self.require_unsafe_call(span, &sig, &name.name);
        }
        // Named as it is written, so "write it out" says `Crate::fresh<T>(…)`.
        let shown = format!("{}::{}", self.cx.res.symbol(owner).name, name.name);
        let (sig, method_args) = self.solve_method(sig, Some(seg), args, span, &shown);
        let checked_args = self.check_args(&sig, args, span, &name.name);
        let ty = fallible_result(&sig, self.subst(&sig.ret));
        let callee = hir::Callee::Assoc { owner, type_args, name: name.name.clone(), method_args };
        let call = self.mk(e, ty, hir::ExprKind::Call { callee, args: checked_args });
        if let Some(key) = key {
            self.hir.mark_method_key(call.id, key);
        }
        call
    }

    /// `UiElement::draw(self, …)` — a base's version of a method (spec §7.3, 18.32).
    ///
    /// The receiver is the first argument, as it is for a trait's qualified call. The
    /// point is the *static* dispatch: inside `override fn draw`, `UiElement::draw(self)`
    /// runs the base's body, where `self.draw()` would call this one again forever.
    fn qualified_base_call(
        &mut self,
        base: SymbolId,
        method: &Ident,
        args: &[Expr],
        e: &Expr,
    ) -> Checked {
        let span = e.span;
        let bname = self.cx.res.symbol(base).name.clone();
        let Some((first, rest)) = args.split_first() else {
            self.cx.error_help(
                codes::WRONG_ARG_COUNT,
                span,
                format!("`{bname}::{}` needs the value to call it on", method.name),
                "no receiver",
                format!("write `{bname}::{}(self, …)` (spec §7.3)", method.name),
            );
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };

        let recv = self.expr(first, None);
        let peeled = recv.ty.peeled().clone();
        // The receiver must actually *be* one of these: the base itself, or something
        // that inherits from it. Otherwise this names a method of an unrelated type.
        let ok = match peeled.named() {
            Some(s) => s == base || self.cx.table.inherits_from(s, base),
            None => false,
        };
        if !ok {
            let shown = self.cx.name_of(&recv.ty);
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                first.span,
                format!("`{shown}` does not inherit from `{bname}`"),
                format!("not a `{bname}`"),
                format!(
                    "`{bname}::{}` is called on a `{bname}` or on something that inherits \
                     from one (spec §7.3)",
                    method.name
                ),
            );
            for a in rest {
                self.expr(a, None);
            }
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        }

        let Some((sig, _)) = self.method_by_args(base, &[], &method.name, rest, span, None) else {
            self.cx.error(
                codes::NO_SUCH_METHOD,
                method.span,
                format!("`{bname}` has no method `{}`", method.name),
                "unknown method",
            );
            for a in rest {
                self.expr(a, None);
            }
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };
        self.check_member_visible(base, &method.name, sig.vis, sig.span, method.span, "method");
        if sig.is_mut {
            self.require_mutable_receiver(first, &recv.ty, &method.name);
        }
        if sig.is_unsafe {
            self.require_unsafe_call(span, &sig, &method.name);
        }
        let args = self.check_args(&sig, rest, span, &method.name);
        let ty = fallible_result(&sig, self.subst(&sig.ret));
        let callee =
            hir::Callee::BaseMethod { recv: recv.id, owner: base, name: method.name.clone() };
        self.mk(e, ty, hir::ExprKind::Call { callee, args })
    }

    /// `Describe::name(&v, …)` — a trait's method named through the trait, the way to choose
    /// between two traits that both provide `name` (spec §7.6). The first argument is the
    /// receiver, borrowed as a method call would borrow it.
    fn qualified_trait_call(
        &mut self,
        tsym: SymbolId,
        seg: &PathSegment,
        args: &[Expr],
        e: &Expr,
    ) -> Checked {
        let method = &seg.name;
        let span = e.span;
        let tname = self.cx.res.symbol(tsym).name.clone();
        if Some(tsym) == self.cx.prelude_trait("Drop")
            || Some(tsym) == self.cx.prelude_trait("Clone")
        {
            return self.special_member_called(method, args, e);
        }
        // A function with no receiver is the implementer's, named through the type, since
        // the trait alone cannot say which implementation is meant (spec §7.6, D-0123).
        let receiverless = self
            .cx
            .table
            .struct_sig(tsym)
            .and_then(|s| s.methods.get(&method.name))
            .is_some_and(|m| m.takes_self.is_none());
        if receiverless {
            self.cx.error_help(
                codes::WRONG_ARG_COUNT,
                span,
                format!("`{tname}::{}` does not say which type's to call", method.name),
                "no type",
                format!(
                    "a trait's function with no receiver is called on a type that implements \
                     it: `T::{0}()`, `Self::{0}()` or the type's own name (spec §7.6)",
                    method.name
                ),
            );
            for a in args {
                self.expr(a, None);
            }
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        }
        let Some((first, rest)) = args.split_first() else {
            self.cx.error_help(
                codes::WRONG_ARG_COUNT,
                span,
                format!("`{tname}::{}` needs the value to call it on", method.name),
                "no receiver",
                format!("pass it first: `{tname}::{}(&v)` (spec §7.6)", method.name),
            );
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };
        let recv_expr = match &first.kind {
            ExprKind::Ref { expr, .. } => expr.as_ref(),
            _ => first,
        };
        let recv = self.expr(recv_expr, None);
        let peeled = recv.ty.peeled().clone();
        let refs: Vec<TraitRef> = if ty::is_abstract(&peeled) {
            let bounds = self.cx.table.abstract_bounds(&peeled);
            self.cx.table.trait_closure(&bounds, &peeled)
        } else {
            self.cx.table.traits_of(&peeled)
        };
        let found: Vec<FnSig> = refs
            .iter()
            .filter(|r| r.trait_sym == tsym)
            .filter_map(|r| self.cx.table.trait_method(r, &peeled, &method.name))
            .collect();
        if found.is_empty() {
            if !peeled.is_wildcard() {
                let t = self.cx.name_of(&peeled);
                self.cx.error_help(
                    codes::UNSATISFIED_BOUND,
                    first.span,
                    format!("`{t}` does not implement `{tname}::{}`", method.name),
                    format!("no `impl {tname}` for this"),
                    format!("`{tname}::{}` can only be called on a type that implements `{tname}` (spec §7.6)", method.name),
                );
            }
            for a in rest {
                self.expr(a, None);
            }
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        }
        let i = if found.len() == 1 {
            0
        } else {
            let arg = rest.first().map(|a| self.expr_quiet(a));
            self.pick_overload(&found, arg.as_ref(), span, &method.name)
        };
        let sig = found[i].clone();
        if sig.is_mut {
            self.require_mutable_receiver(recv_expr, &recv.ty, &method.name);
        }
        if sig.is_unsafe {
            self.require_unsafe_call(span, &sig, &method.name);
        }
        // Through a trait object, a generic method has no slot to call (D-0108).
        if sig.is_generic() && peeled.named() == Some(tsym) && !self.is_own_self(recv.id, tsym) {
            self.cx.error_help(
                codes::GENERIC_METHOD_THROUGH_OBJECT,
                method.span,
                format!(
                    "`{tname}::{}` has type parameters of its own, and cannot be called through \
                     a `^{tname}`",
                    method.name
                ),
                "called through a trait object",
                format!(
                    "a trait object's vtable has one function per method, and this one is a \
                     function per type argument: call it on a value whose type is known, or a \
                     parameter bounded by `{tname}` (D-0108)"
                ),
            );
            for a in rest {
                self.expr(a, None);
            }
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        }
        let (sig, method_args) = self.solve_method(sig, Some(seg), rest, span, &method.name);
        let args = self.check_args(&sig, rest, span, &method.name);
        let ty = fallible_result(&sig, self.subst(&sig.ret));
        let callee = hir::Callee::Method {
            recv: recv.id,
            owner: tsym,
            name: method.name.clone(),
            method_args,
        };
        self.mk(e, ty, hir::ExprKind::Call { callee, args })
    }

    /// `.x` or `.x()` on a generic parameter that its bounds do not provide (spec §8.1).
    ///
    /// The message names the bounds, because that is the actionable part: the fix is
    /// either to use something the bound already has, or to add a bound. This is reported
    /// at the line inside the generic body, never at an instantiation (§8.6).
    fn no_such_member_on_param(&mut self, on: &Ty, name: &Ident, what: &str) {
        let bounds = self.cx.table.abstract_bounds(on);
        let t = &self.cx.name_of(on);
        let member = &name.name;
        let (label, help) = if let (true, Ty::Assoc(p)) = (bounds.is_empty(), on) {
            let tr = self.cx.res.symbol(p.trait_sym).name.clone();
            (
                format!("`{tr}` puts no bounds on `{}`", p.name),
                format!(
                    "`{t}` is whatever the implementation chooses, so it supports only being \
                     moved, default-initialised and dropped — a bound on `type {}` in `{tr}` \
                     is what would give it more (spec §8.5)",
                    p.name
                ),
            )
        } else if bounds.is_empty() {
            (
                format!("`{t}` has no bounds, so it has no {what}s"),
                format!(
                    "an unbounded `{t}` supports only being moved, default-initialised, \
                     dropped, and queried with `{t}::` — add a bound like `{t}: SomeTrait` \
                     to give it more (spec §8.2)"
                ),
            )
        } else {
            let names: Vec<String> = bounds.iter().map(|b| self.cx.trait_ref_name(b)).collect();
            let listed = names.join(" + ");
            (
                format!("not provided by `{listed}`"),
                format!(
                    "`{t}` is bounded by `{listed}`, and that is the whole of what it can \
                     do here — add `{member}` to one of those traits, or add a bound to \
                     `{t}` (spec §8.1)"
                ),
            )
        };
        self.cx.error_help(
            codes::UNSATISFIED_BOUND,
            name.span,
            format!("`{t}` has no {what} `{member}`"),
            label,
            help,
        );
    }

    /// A method one of a generic parameter's bounds provides, already read through that
    /// bound (spec §8.1).
    ///
    /// Supertraits count: a `T: Ord` may use `Eq`'s methods, because `trait Ord : Eq` means
    /// every `Ord` is an `Eq` (spec §7.6). The returned signature has both the trait's own
    /// parameters and `Self` substituted, so it is stated in terms the caller can check
    /// arguments against directly.
    ///
    /// A parameter bounded by one trait at several arguments, `T: Mul<f32> + Mul<i32>`, has
    /// a method for each, and the first argument picks between them as it does for a
    /// concrete type (§18.27).
    fn param_method(
        &mut self,
        self_ty: &Ty,
        name: &str,
        args: &[Expr],
        span: Span,
    ) -> Option<(SymbolId, FnSig)> {
        // A parameter's bounds, or, for `Self` in a trait's default body, the trait.
        let bounds = self
            .cx
            .table
            .self_trait_bounds(self_ty)
            .unwrap_or_else(|| self.cx.table.abstract_bounds(self_ty));
        let mut found: Vec<(TraitRef, FnSig)> = Vec::new();
        for r in self.cx.table.trait_closure(&bounds, self_ty) {
            if found.iter().any(|(x, _)| x.trait_sym == r.trait_sym && x.args == r.args) {
                continue;
            }
            if let Some(sig) = self.cx.table.trait_method(&r, self_ty, name) {
                found.push((r, sig));
            }
        }
        // The closure comes off a stack, so put the bounds back in the order they were
        // written: with nothing fitting, the one the argument check reports against is then
        // the first the reader wrote, not an accident of the traversal.
        let written = |r: &TraitRef| {
            bounds.iter().position(|b| b.trait_sym == r.trait_sym && b.args == r.args)
        };
        found.sort_by_key(|(r, _)| written(r).unwrap_or(bounds.len()));
        let trait_sym = found.first()?.0.trait_sym;
        // Only one trait's implementations are chosen between by argument; a second trait
        // providing the same name keeps the first, as before.
        found.retain(|(r, _)| r.trait_sym == trait_sym);
        let sigs: Vec<FnSig> = found.iter().map(|(_, s)| instantiate_self(s, self_ty)).collect();
        let i = if sigs.len() == 1 {
            0
        } else {
            let arg = args.first().map(|a| self.expr_quiet(a));
            self.pick_overload(&sigs, arg.as_ref(), span, name)
        };
        Some((trait_sym, found.swap_remove(i).1))
    }

    fn check_member_visible(
        &mut self,
        owner: SymbolId,
        member: &str,
        vis: Vis,
        decl_span: Span,
        use_span: Span,
        what: &str,
    ) {
        let symbol = self.cx.res.symbol(owner);
        let owner_module = symbol.module;
        let owner_name = symbol.name.clone();
        // A method written in an `impl World { … }` block is declared in that block's file
        // (spec §7.3, D-0139).
        let block_file = self.cx.table.struct_sig(owner).and_then(|s| s.method_files.get(member));
        let decl_file = block_file.copied().unwrap_or(symbol.file);

        // Inside the struct's own methods everything is reachable (spec §4). A trait's
        // methods are as visible as the trait: they are its whole interface, and seeing the
        // trait is already the visibility check (spec §4, §7.6).
        if self.self_ty == Some(owner) || symbol.kind == SymbolKind::Trait {
            return;
        }
        let ok = match vis {
            Vis::Public => true,
            // `protected` is reachable from the type that declares it and from the types
            // that inherit from it — wherever those are written, since inheriting is what
            // grants the access, not sharing a module (spec §4, §7.3, 18.32).
            Vis::Protected => self.self_ty.is_some_and(|s| self.cx.table.inherits_from(s, owner)),
            Vis::Module | Vis::Private => owner_module == self.cx.module && vis == Vis::Module,
        };
        if ok {
            return;
        }
        let module_name = self.cx.ws.module(owner_module).name.clone();
        let help = match vis {
            Vis::Module => format!("`pub(module)` is visible inside module `{module_name}` only; mark it `pub` to export it (spec §4)"),
            Vis::Protected => format!(
                "`protected` is visible to `{owner_name}` and the types that inherit from \
                 it, and to nothing else — inherit from `{owner_name}`, or mark this \
                 {what} `pub` (spec §4, §7.3)"
            ),
            // A type that inherits it is what `protected` opens a member to.
            _ if self.self_ty.is_some_and(|s| self.cx.table.inherits_from(s, owner)) => format!(
                "this {what} is private to `{owner_name}`, and a type that inherits from it \
                 does not see it; mark it `protected` to open it to them (spec §4, §7.3)"
            ),
            _ => format!("this {what} is private to `{owner_name}`; mark it `pub` or `pub(module)` (spec §4)"),
        };
        // What the member is, said at the use (T-0686): `private` only for a private one.
        let label = match vis {
            Vis::Protected => format!("protected {what}"),
            Vis::Module => format!("{what} of module `{module_name}` only"),
            _ => format!("private {what}"),
        };
        self.cx.diags.push(
            dz_diag::Diagnostic::error(
                codes::PRIVATE_FIELD,
                format!("{what} `{owner_name}::{member}` is not visible here"),
            )
            .at(self.cx.file, use_span, label)
            .with_label(dz_diag::Label::secondary(decl_file, decl_span, "declared here"))
            .with_help(help),
        );
    }

    fn call(&mut self, callee: &Expr, args: &[Expr], e: &Expr) -> Checked {
        let span = e.span;
        // A method call parses as a call on a field access.
        if let ExprKind::Field { base, name, generics } = &callee.kind {
            let mark = self.hir.mark();
            let mut recv = self.expr(base, None);
            // `5.hash()`, `2.5.sqrt()`: a literal receiver has nothing else to give it a type,
            // so it takes the one `let` would — `i32` or `f64` (spec §2.5) — and is checked
            // again with it, leaving no untyped node behind for codegen.
            // So does arithmetic on literals alone, `(3 - 3).sign()` (D-0134).
            if matches!(recv.ty, Ty::IntLit | Ty::FloatLit) && literals_only(base) {
                let wanted = recv.ty.defaulted();
                self.hir.rollback(mark);
                recv = self.expr(base, Some(&wanted));
            }
            let base_ty = recv.ty.clone();
            let peeled = base_ty.peeled().clone();
            if matches!(base_ty.peeled_refs(), Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
                self.require_unsafe(callee.span, "calling a method through a `^T`");
            }
            // A member with no address has none to hand a method (T-0399).
            self.refuse_unaddressable_receiver(base);
            // `a.clone()`: every `Clone` type has it, plain data included, and nothing
            // declares it as a method — the `clone` an `impl Clone` writes fills a value in
            // from `other` (spec §6.3, D-0106). A type with a `clone` method of its own
            // keeps it.
            if name.name == "clone" && args.is_empty() && !self.has_own_method(base, "clone") {
                self.no_method_type_args(generics, name);
                return self.clone_call(recv, name, e);
            }

            // A method on a generic parameter comes from its bounds, and from nothing else
            // (spec §8.1). Resolution is static: the bound names one trait method, and
            // monomorphization turns the call into a direct one (§7.6).
            // `self` in a trait's default body reaches a method the trait requires through
            // a supertrait as a bound does (spec §7.6, T-0242). A trait object does not: its
            // vtable has the trait's own methods.
            let via_supertrait = match &peeled {
                Ty::Named { sym, .. } => {
                    self.cx.res.symbol(*sym).kind == SymbolKind::Trait
                        && self.is_own_self(recv.id, *sym)
                        && !self
                            .cx
                            .table
                            .struct_sig(*sym)
                            .is_some_and(|s| s.overloads.contains_key(&name.name))
                        && self.cx.table.self_trait_bounds(&peeled).is_some_and(|own| {
                            self.cx.table.trait_closure(&own, &peeled).iter().any(|r| {
                                self.cx
                                    .table
                                    .struct_sig(r.trait_sym)
                                    .is_some_and(|s| s.overloads.contains_key(&name.name))
                            })
                        })
                }
                _ => false,
            };
            if ty::is_abstract(&peeled) || via_supertrait {
                let found = self.param_method(&peeled, &name.name, args, span);
                let Some((trait_sym, sig)) = found else {
                    self.no_such_member_on_param(&peeled, name, "method");
                    for a in args {
                        self.expr(a, None);
                    }
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                };
                if sig.is_mut {
                    self.require_mutable_receiver(base, &base_ty, &name.name);
                }
                // `Self` in the trait's signature is this parameter.
                let sig = instantiate_self(&sig, &peeled);
                // The method's own type parameters, if it has any (D-0108).
                let written =
                    PathSegment { span: name.span, name: name.clone(), generics: generics.clone() };
                let (sig, method_args) =
                    self.solve_method(sig, Some(&written), args, span, &name.name);
                let args = self.check_args(&sig, args, span, &name.name);
                let ty = fallible_result(&sig, self.subst(&sig.ret));
                let callee = hir::Callee::Method {
                    recv: recv.id,
                    owner: trait_sym,
                    name: name.name.clone(),
                    method_args,
                };
                return self.mk(e, ty, hir::ExprKind::Call { callee, args });
            }

            // `n.hash()`, `a.cmp(&b)` on a primitive: the prelude traits the machine's own
            // types implement without an `impl` (spec §11.2, §14.2). Codegen lowers the call
            // to the operator or the shim function it stands for.
            let builtin_receiver =
                matches!(peeled, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Str)
                    || self.cx.table.is_enum(&peeled);
            if builtin_receiver {
                for trait_name in
                    ["Hash", "Eq", "Ord", "Float", "Integer", "Number", "Enum", "Flags"]
                {
                    let Some(trait_sym) = self.cx.table.prelude_trait_named(trait_name) else {
                        continue;
                    };
                    if !self.cx.table.builtin_implements(&peeled, trait_name, &[]) {
                        continue;
                    }
                    let Some(sig) = self
                        .cx
                        .table
                        .struct_sig(trait_sym)
                        .and_then(|s| s.methods.get(&name.name))
                        .cloned()
                    else {
                        continue;
                    };
                    self.no_method_type_args(generics, name);
                    let sig = instantiate_self(&sig, &peeled);
                    let args = self.check_args(&sig, args, span, &name.name);
                    let ty = fallible_result(&sig, self.subst(&sig.ret));
                    let callee = hir::Callee::Method {
                        recv: recv.id,
                        owner: trait_sym,
                        name: name.name.clone(),
                        method_args: Vec::new(),
                    };
                    return self.mk(e, ty, hir::ExprKind::Call { callee, args });
                }
                // `n.sqrt()` on an integer: the method exists, on the other kind of number.
                let other = match peeled {
                    Ty::Int(_) => Some(("Float", "`f32` and `f64`", "as f32")),
                    Ty::Float(_) => Some(("Integer", "the integer types", "as i32")),
                    _ => None,
                };
                let declared_there = other.and_then(|(trait_name, owners, cast)| {
                    let t = self.cx.table.prelude_trait_named(trait_name)?;
                    let sig = self.cx.table.struct_sig(t)?;
                    sig.methods.contains_key(&name.name).then_some((owners, cast))
                });
                if let Some((owners, cast)) = declared_there {
                    let shown = self.cx.name_of(&peeled);
                    self.cx.error_help(
                        codes::NO_SUCH_METHOD,
                        name.span,
                        format!("`{shown}` has no method `{}`", name.name),
                        format!("`{}` is a method of {owners}", name.name),
                        format!(
                            "convert first — `(value {cast}).{}(…)` — since numbers never \
                             convert on their own (spec §5.1, §14.4)",
                            name.name
                        ),
                    );
                    for a in args {
                        self.expr(a, None);
                    }
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                }
            }

            if let Some(sym) = peeled.named() {
                {
                    let type_args: Vec<Ty> = match &peeled {
                        Ty::Named { args, .. } => args.clone(),
                        _ => Vec::new(),
                    };
                    // A base's methods are the derived type's, so the lookup walks the
                    // chain; the type that declared it is the one whose visibility applies
                    // and the one the HIR records (spec §7.3, 18.32).
                    let owner = self.cx.table.method_owner(sym, &name.name).unwrap_or(sym);
                    // A generic base's method reads its `T` as the base's argument (T-0035).
                    let type_args = self.cx.table.args_as(sym, &type_args, owner);
                    let recv_mut = self.receiver_mutable(base, &base_ty);
                    if let Some((sig, key)) = self.method_by_args(
                        owner,
                        &type_args,
                        &name.name,
                        args,
                        span,
                        Some(recv_mut),
                    ) {
                        self.check_member_visible(
                            owner, &name.name, sig.vis, sig.span, name.span, "method",
                        );
                        // No receiver: it is the type's function, not the value's (§7.3).
                        if sig.takes_self.is_none() {
                            let tname = self.cx.res.symbol(owner).name.clone();
                            self.cx.error_help(
                                codes::NO_SUCH_METHOD,
                                name.span,
                                format!("`{tname}::{}` takes no `self`", name.name),
                                "called on a value",
                                format!(
                                    "call it through the type: `{tname}::{}(…)` (spec §7.3)",
                                    name.name
                                ),
                            );
                            for a in args {
                                self.expr(a, None);
                            }
                            return self.mk(e, Ty::Error, hir::ExprKind::Error);
                        }
                        if sig.is_mut {
                            self.require_mutable_receiver(base, &base_ty, &name.name);
                        }
                        self.require_unsafe_call(span, &sig, &name.name);
                        // A trait's generic method is one function per implementation and
                        // type argument, chosen where the receiver's type is known; a trait
                        // object's vtable has no slot for it (D-0108). Only `self` in the
                        // trait's own default body names the trait and is not one.
                        if sig.is_generic()
                            && self.cx.res.symbol(owner).kind == SymbolKind::Trait
                            && !self.is_own_self(recv.id, owner)
                        {
                            let tname = self.cx.res.symbol(owner).name.clone();
                            let r = if sig.is_mut { "&mut " } else { "&" };
                            self.cx.error_help(
                                codes::GENERIC_METHOD_THROUGH_OBJECT,
                                name.span,
                                format!(
                                    "`{tname}::{}` has type parameters of its own, and cannot \
                                     be called through a `^{tname}`",
                                    name.name
                                ),
                                "called through a trait object",
                                format!(
                                    "a trait object's vtable has one function per method, and \
                                     this one is a function per type argument: call it on a \
                                     value whose type is known, or a parameter bounded by \
                                     `{tname}`, `fn f<W: {tname}>(w: {r}W)` (D-0108)"
                                ),
                            );
                            for a in args {
                                self.expr(a, None);
                            }
                            return self.mk(e, Ty::Error, hir::ExprKind::Error);
                        }
                        let written = PathSegment {
                            span: name.span,
                            name: name.clone(),
                            generics: generics.clone(),
                        };
                        let (sig, method_args) =
                            self.solve_method(sig, Some(&written), args, span, &name.name);
                        let args = self.check_args(&sig, args, span, &name.name);
                        let ty = fallible_result(&sig, self.subst(&sig.ret));
                        let callee = hir::Callee::Method {
                            recv: recv.id,
                            owner,
                            name: name.name.clone(),
                            method_args,
                        };
                        let call = self.mk(e, ty, hir::ExprKind::Call { callee, args });
                        if let Some(key) = key {
                            self.hir.mark_method_key(call.id, key);
                        }
                        return call;
                    }
                    // A trait's method, through an implementation for this type (spec §7.6).
                    if let Some(c) =
                        self.trait_method_call(&recv, base, &peeled, name, generics, args, e)
                    {
                        return c;
                    }
                    // Not a method: fall through so the field-access path reports.
                    let sig_has_field = self
                        .cx
                        .table
                        .struct_sig(sym)
                        .map(|s| s.fields.iter().any(|f| f.name == name.name))
                        .unwrap_or(false);
                    // A generic implementation would provide it, but the arguments miss its
                    // bound: `List<Plain>.sort()` wants `Plain: Ord` (spec §7.6, §8.1).
                    if !sig_has_field {
                        if let Some((tr, arg, bound)) =
                            self.cx.table.unmet_bound_for(&peeled, &name.name)
                        {
                            let t = self.cx.name_of(&peeled);
                            let a = self.cx.name_of(&arg);
                            let b = self.cx.trait_ref_name(&bound);
                            let tname = self.cx.res.symbol(tr).name.clone();
                            self.cx.error_help(
                                codes::UNSATISFIED_BOUND,
                                name.span,
                                format!(
                                    "`{t}` has `{}` only when `{a}` implements `{b}`",
                                    name.name
                                ),
                                format!("`{a}` does not implement `{b}`"),
                                if self.trait_out_of_reach(bound.trait_sym) {
                                    self.out_of_reach_help(bound.trait_sym)
                                } else {
                                    format!(
                                        "`{}` comes from `{tname}`, implemented for `{t}` when \
                                         its argument is `{b}`: implement `{b}` for `{a}` (spec \
                                         §7.6)",
                                        name.name
                                    )
                                },
                            );
                            for a in args {
                                self.expr(a, None);
                            }
                            return self.mk(e, Ty::Error, hir::ExprKind::Error);
                        }
                    }
                    if !sig_has_field {
                        let owner = self.cx.res.symbol(sym).name.clone();
                        // A base's methods are among the ones this type has, so they are
                        // among the ones worth suggesting (spec §7.3).
                        let names: Vec<String> = self
                            .cx
                            .table
                            .with_bases(sym)
                            .iter()
                            .filter_map(|s| self.cx.table.methods_sig(*s))
                            .flat_map(|s| s.overloads.keys().cloned())
                            .collect();
                        let suggestion =
                            dz_resolve::closest(&name.name, names.iter().map(String::as_str));
                        // Implemented for another instance only — `get_str` is for a map
                        // whose keys are `String` (spec §7.6, §14.2).
                        let elsewhere = self.cx.table.impl_for_other_instance(&peeled, &name.name);
                        let mut d = match &elsewhere {
                            Some(_) => dz_diag::Diagnostic::error(
                                codes::NO_SUCH_METHOD,
                                format!(
                                    "`{}` has no method `{}`",
                                    self.cx.name_of(&peeled),
                                    name.name
                                ),
                            ),
                            None => dz_diag::Diagnostic::error(
                                codes::NO_SUCH_METHOD,
                                format!("`{owner}` has no method `{}`", name.name),
                            ),
                        }
                        .at(self.cx.file, name.span, "unknown method");
                        if let Some((tr, for_ty)) = elsewhere {
                            let tname = self.cx.res.symbol(tr).name.clone();
                            let shown = self.cx.name_of(&for_ty);
                            d = d.with_help(format!(
                                "`{}` comes from `{tname}`, which is implemented for `{shown}` \
                                 and not for this type (spec §7.6)",
                                name.name
                            ));
                        } else if let Some(found) = self.cx.res.left_out_member(sym, &name.name) {
                            // An imported class's member the header has and the import left
                            // out: its reason, and no "did you mean" (T-0015).
                            d = dz_resolve::explain_left_out(d, &name.name, found);
                        } else if let Some(new) = (self.cx.res.symbol(sym).module
                            == self.cx.res.prelude)
                            .then(|| renamed_positional(&owner, &name.name))
                            .flatten()
                        {
                            // A name `std` gave up when its positional methods took `_at`:
                            // the new name takes the same arguments, so the rename is certain.
                            d = d
                                .with_help(format!(
                                    "a method that takes a position ends in `_at`: this is \
                                     `{new}` (spec §14.4)"
                                ))
                                .with_fix(
                                    format!("rename to `{new}`"),
                                    vec![dz_diag::Edit {
                                        file: self.cx.file,
                                        span: name.span,
                                        text: new.to_owned(),
                                    }],
                                );
                        } else if let Some(s) = suggestion {
                            d = d.did_you_mean(&s);
                        }
                        self.cx.diags.push(d);
                        for a in args {
                            self.expr(a, None);
                        }
                        return self.mk(e, Ty::Error, hir::ExprKind::Error);
                    }
                }
            } else if let Some(c) =
                self.trait_method_call(&recv, base, &peeled, name, generics, args, e)
            {
                // A type with no methods of its own — `f32`, say — has a trait's, through an
                // implementation for it (spec §7.6).
                return c;
            } else if let Ty::Array { elem, .. } = &peeled {
                // An array has its slice's methods: `arr.get(i)` is `arr[..].get(i)`, a
                // writable slice's first where the array may be written (spec §5.3).
                let writable = match &base_ty {
                    Ty::Ref { mutable, .. } => *mutable,
                    _ => self.place_mutability(base) == Some(true),
                };
                for mutable in [true, false] {
                    if mutable && !writable {
                        continue;
                    }
                    let mark = self.hir.mark();
                    let ty = Ty::Slice { mutable, elem: elem.clone() };
                    let whole = self.hir.expr(
                        base.span,
                        ty.clone(),
                        hir::ExprKind::SliceRange { base: recv.id, start: None, end: None },
                    );
                    if let Some(c) =
                        self.trait_method_call(&whole, base, &ty, name, generics, args, e)
                    {
                        return c;
                    }
                    self.hir.rollback(mark);
                }
            } else if let Ty::Slice { mutable: true, elem } = &peeled {
                // A writable slice reads as a read-only one, so it has that one's methods:
                // `get` and `slice` beside its own `get_mut` and `slice_mut` (spec §5.3).
                // Read as `xs[..]`, so the implementation is the read-only slice's.
                let mark = self.hir.mark();
                let read = Ty::Slice { mutable: false, elem: elem.clone() };
                let whole = self.hir.expr(
                    base.span,
                    read.clone(),
                    hir::ExprKind::SliceRange { base: recv.id, start: None, end: None },
                );
                if let Some(c) =
                    self.trait_method_call(&whole, base, &read, name, generics, args, e)
                {
                    return c;
                }
                self.hir.rollback(mark);
            }
        }

        // `Describe::name(&v)` — a trait's method named through the trait (spec §7.6).
        if let ExprKind::Path(p) = &callee.kind {
            if p.segments.len() >= 2 {
                let prefix =
                    Path { span: p.span, segments: p.segments[..p.segments.len() - 1].to_vec() };
                // `T::zero()`, `Self::zero()`, `Small::zero()`: a trait's function with no
                // receiver (spec §7.6, D-0123).
                let last = &p.segments[p.segments.len() - 1];
                if let Some(c) = self.trait_fn_call(&prefix, last, args, e) {
                    return c;
                }
                if let Some(tsym) = self.path_symbol(&prefix) {
                    if self.cx.res.symbol(tsym).kind == SymbolKind::Trait {
                        let method = &p.segments[p.segments.len() - 1];
                        return self.qualified_trait_call(tsym, method, args, e);
                    }
                    // `ButtonState::initial()` — a union's function with no receiver
                    // (spec §7.5).
                    if self.cx.res.symbol(tsym).kind == SymbolKind::Union {
                        let seg = &p.segments[p.segments.len() - 1];
                        if self.is_associated_fn(tsym, &seg.name.name) {
                            return self.associated_call(tsym, &prefix, seg, args, e);
                        }
                    }
                    // `UiElement::draw(self)` — a base's version, called without virtual
                    // dispatch, which is how an `override` builds on what it replaces
                    // (spec §7.3, 18.32).
                    if self.cx.res.symbol(tsym).kind == SymbolKind::Struct
                        && self
                            .cx
                            .table
                            .struct_sig(tsym)
                            .is_some_and(|s| !s.ctors.is_empty() || !s.method_keys.is_empty())
                    {
                        let method = p.segments[p.segments.len() - 1].name.clone();
                        if self
                            .cx
                            .table
                            .struct_sig(tsym)
                            .is_some_and(|s| s.overloads.contains_key(&method.name))
                        {
                            // A function with no receiver is the type's own, called with
                            // exactly its arguments (spec §7.3).
                            if self.is_associated_fn(tsym, &method.name) {
                                let seg = &p.segments[p.segments.len() - 1];
                                return self.associated_call(tsym, &prefix, seg, args, e);
                            }
                            return self.qualified_base_call(tsym, &method, args, e);
                        }
                    }
                }
            }
        }

        // A constructor call: `Buffer(8)`, or `Buffer<f32>(8)` for a generic struct.
        if let ExprKind::Path(p) = &callee.kind {
            if let Some(sym) = self.path_symbol(p) {
                if self.cx.res.symbol(sym).kind == SymbolKind::Struct {
                    let last = p.segments.last().expect("a path has segments");
                    if let Some(c) = self.ctor_call(sym, last, callee.span, args, e) {
                        return c;
                    }
                }
            }
            // A named function: use its signature, which knows about default arguments
            // (spec §7.2). The generic `Ty::Fn` path below cannot, since a function type
            // does not record which parameters have defaults.
            if let Some(sym) = self.path_symbol(p) {
                let sym = self.pick_foreign_overload(sym, args, span);
                if let Some(ItemSig::Fn(sig)) = self.cx.table.get(sym) {
                    let mut sig = sig.clone();
                    let name = self.cx.res.symbol(sym).name.clone();
                    // A generic function is called with concrete types, so its parameters
                    // are solved from the arguments before the call is checked (spec §8.1).
                    // The solution is kept on the call: it is what monomorphization
                    // instantiates the function with.
                    let mut type_args = Vec::new();
                    if sig.is_generic() {
                        let last = p.segments.last().expect("a path has segments");
                        let (solved, targs) = self.solve_call(&sig, last, args, span, &name, false);
                        sig = solved;
                        type_args = targs;
                    }
                    if sig.is_unsafe {
                        self.require_unsafe_call(span, &sig, &name);
                    }
                    let args = self.check_args(&sig, args, span, &name);
                    let ty = fallible_result(&sig, self.subst(&sig.ret));
                    let callee = hir::Callee::Fn { sym, type_args };
                    return self.mk(e, ty, hir::ExprKind::Call { callee, args });
                }
            }

            // Builtins are untyped until the stdlib exists: arity is checked by
            // `builtin_arity`, and a formatting call's literal by `check_format` (§12.9).
            // `str::from_utf8(bytes)`: the checked way from bytes to text — `none` when they
            // are not valid UTF-8 (spec §5.3). `bytes as str` is the unchecked one.
            if p.segments.len() == 2
                && p.segments[0].name.name == "str"
                && p.segments[1].name.name == "from_utf8"
            {
                let want = Ty::Slice { mutable: false, elem: Rc::new(Ty::Int(IntTy::U8)) };
                if args.len() != 1 {
                    self.cx.error(
                        codes::WRONG_ARG_COUNT,
                        span,
                        format!("`str::from_utf8` takes 1 argument, found {}", args.len()),
                        "wrong number of arguments",
                    );
                    for a in args {
                        self.expr(a, None);
                    }
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                }
                let c = self.expr(&args[0], Some(&want));
                self.expect(&want, &c.ty, args[0].span);
                let kind =
                    hir::ExprKind::Builtin { name: "str_from_utf8".to_owned(), args: vec![c.id] };
                return self.mk(e, Ty::Optional(Rc::new(Ty::Str)), kind);
            }
            // `char::from_u32(n)`: the checked way from a number to a `char`, `none` when it
            // is no Unicode scalar value (spec §5.1, §10.6, T-0394). `n as char` takes a `u8`.
            if p.segments.len() == 2
                && p.segments[0].name.name == "char"
                && p.segments[1].name.name == "from_u32"
            {
                let want = Ty::Int(IntTy::U32);
                if args.len() != 1 {
                    self.cx.error(
                        codes::WRONG_ARG_COUNT,
                        span,
                        format!("`char::from_u32` takes 1 argument, found {}", args.len()),
                        "wrong number of arguments",
                    );
                    for a in args {
                        self.expr(a, None);
                    }
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                }
                let c = self.expr(&args[0], Some(&want));
                let c = self.read_operand(c, &args[0]);
                self.expect(&want, &c.ty, args[0].span);
                let kind =
                    hir::ExprKind::Builtin { name: "char_from_u32".to_owned(), args: vec![c.id] };
                return self.mk(e, Ty::Optional(Rc::new(Ty::Char)), kind);
            }
            // `std`'s own, which resolution accepts nowhere else.
            if p.segments.len() == 1
                && (dz_resolve::BUILTIN_FNS.contains(&p.segments[0].name.name.as_str())
                    || dz_resolve::STD_BUILTIN_FNS.contains(&p.segments[0].name.name.as_str()))
            {
                let name = p.segments[0].name.name.clone();
                if name == "typeof" {
                    return self.typeof_call(e, &p.segments[0], args, span);
                }
                if name == "dz_type_row" {
                    return self.type_row_call(e, args);
                }
                // `sizeof(T)` and `alignof(T)` take a *type*, and are spellings of `T::size`
                // and `T::align` (spec §5.5).
                if matches!(name.as_str(), "sizeof" | "alignof" | "counted_across_threads")
                    && args.len() == 1
                {
                    if let Some(q) = self.type_argument_query(&name, &args[0]) {
                        return self.mk(e, q.0, q.1);
                    }
                }
                // `countof(A)`: how many types a pack holds, C++'s `sizeof...(A)` (§8.7).
                if name == "countof" && args.len() == 1 {
                    let (ty, kind) = self.count_query(&args[0]);
                    return self.mk(e, ty, kind);
                }
                // Codegen reads these by position, so a missing argument must be a Dazzle
                // diagnostic rather than a panic in the compiler or bad C++ (invariant 7).
                if let Some((lo, hi)) = builtin_arity(&name) {
                    if args.len() < lo || args.len() > hi {
                        let want = if lo == hi { lo.to_string() } else { format!("{lo} or {hi}") };
                        let msg = format!(
                            "`{name}` takes {want} {}, found {}",
                            plural(hi, "argument"),
                            args.len()
                        );
                        if name == "construct" && args.len() > hi {
                            // A constructor's arguments make the value, which `construct`
                            // then stores (spec §14.3, T-0588).
                            self.cx.error_help(
                                codes::WRONG_ARG_COUNT,
                                span,
                                msg,
                                "wrong number of arguments",
                                "`construct` stores one value: give it the constructor's call, \
                                 `construct(dst, T(a, b))` (spec §14.3)",
                            );
                        } else {
                            self.cx.error(
                                codes::WRONG_ARG_COUNT,
                                span,
                                msg,
                                "wrong number of arguments",
                            );
                        }
                        for a in args {
                            self.expr(a, None);
                        }
                        return self.mk(e, Ty::Error, hir::ExprKind::Error);
                    }
                }
                // The placement primitives write memory nothing tracks (spec §5.2, §14.3).
                if matches!(
                    name.as_str(),
                    "construct" | "destroy" | "move_out" | "memcpy" | "memmove" | "static_slice"
                ) {
                    self.require_unsafe(span, &format!("`{name}`"));
                }
                if name == "static_slice" {
                    return self.static_slice_call(e, args);
                }
                if name == "error" {
                    return self.error_call(e, args, span);
                }
                let checked: Vec<Checked> = args.iter().map(|a| self.expr(a, None)).collect();
                // What they write has to be writable: a `^T` promises its pointee is only
                // read (spec §5.2).
                if matches!(name.as_str(), "construct" | "destroy" | "move_out") {
                    if let Some(dst) = args.first() {
                        self.require_writable(dst, &name);
                    }
                }
                if name == "memcpy" || name == "memmove" {
                    if let (Some(dst), Some(c)) = (args.first(), checked.first()) {
                        if matches!(
                            c.ty,
                            Ty::Ptr { mutable: false, .. } | Ty::OwnPtr { mutable: false, .. }
                        ) {
                            let n = self.cx.name_of(&c.ty);
                            self.cx.error_help(
                                codes::NOT_MUTABLE,
                                dst.span,
                                format!("`{name}` writes through its first argument"),
                                format!("this is a read-only `{n}`"),
                                "the destination must be a `^mut` pointer (spec §5.2, §14.3)",
                            );
                        }
                    }
                }
                let ids = checked.iter().map(|c| c.id).collect();
                // `blackbox` hands back exactly what it was given (spec §19 M15). Its type
                // cannot come from the fixed table: the whole point is that the value
                // survives, and a benchmark passes whatever it is measuring.
                // `move_out(p[i])` hands back the value that was in the storage (spec §14.3):
                // through a reference, `move_out(x)` on an `x: &mut T`, the `T` it refers to,
                // as the storage a reference names is its referent's (D-0141).
                let ty = if name == "blackbox" {
                    checked.first().map(|c| c.ty.clone()).unwrap_or(Ty::Void)
                } else if name == "move_out" {
                    match checked.first().map(|c| &c.ty) {
                        Some(Ty::Ref { inner, .. }) => (**inner).clone(),
                        Some(t) => t.clone(),
                        None => Ty::Void,
                    }
                } else {
                    builtin_call_type(&name)
                };
                return self.mk(e, ty, hir::ExprKind::Builtin { name, args: ids });
            }
        }

        let outer = self.method_callee.replace(callee.span);
        let c = self.expr(callee, None);
        self.method_callee = outer;
        let callee_ty = c.ty.clone();
        let (ty, arg_ids) = match &callee_ty {
            Ty::Fn { params, ret, main_thread, .. } => {
                if main_thread.0 {
                    self.needs_main_thread(
                        span,
                        "calls a `#[main_thread] fn`, which runs on the main thread only"
                            .to_owned(),
                    );
                }
                let params = params.clone();
                let ids = self.fn_value_args(&params, args, span);
                ((**ret).clone(), ids)
            }
            t => {
                if matches!(t, Ty::Optional(inner) if matches!(**inner, Ty::Fn { .. })) {
                    // A C function pointer, which may be null (spec §15.2, T-0381).
                    let n = self.cx.name_of(t);
                    self.cx.error_help(
                        codes::NOT_CALLABLE,
                        callee.span,
                        format!("`{n}` is not callable"),
                        "a function or `none`",
                        "it may be `none`, as a C function pointer may be null: call what it \
                         holds through `or`, `(f or return)(x)`, or bind it with `if let g = f` \
                         (spec §15.2)",
                    );
                } else if !t.is_wildcard() {
                    let n = self.cx.name_of(t);
                    self.cx.error(
                        codes::NOT_CALLABLE,
                        callee.span,
                        format!("`{n}` is not callable"),
                        "not a function",
                    );
                }
                let ids = args.iter().map(|a| self.expr(a, None).id).collect();
                (Ty::Error, ids)
            }
        };
        let callee = hir::Callee::Value(c.id);
        self.mk(e, ty, hir::ExprKind::Call { callee, args: arg_ids })
    }

    /// `Buffer(8)`: a call of one of `sym`'s constructors, `last` the path's segment that
    /// may write its type arguments. `None` where no constructor was picked, which
    /// `pick_ctor` has reported.
    fn ctor_call(
        &mut self,
        sym: SymbolId,
        last: &dz_ast::PathSegment,
        callee_span: Span,
        args: &[Expr],
        e: &Expr,
    ) -> Option<Checked> {
        let span = e.span;
        let ctors = self.cx.table.struct_sig(sym).map(|s| s.ctors.clone()).unwrap_or_default();
        let name = self.cx.res.symbol(sym).name.clone();
        let index = self.pick_ctor(&ctors, args, span, &name);
        let sig = ctors.get(index).cloned()?;
        // A constructor is a member, private unless it says otherwise, so a type can make
        // its values only through its own functions (spec §4).
        self.check_member_visible(sym, &name, sig.vis, sig.span, callee_span, "constructor");
        // A generic struct's parameters are solved exactly as a generic function's are:
        // written (`Buffer<f32>(8)`) or inferred from the arguments (spec §8.1). The result
        // is the instantiation.
        let (sig, ty) = if self.cx.table.is_generic(sym) {
            let generic = FnSig { generics: self.cx.table.type_params(sym).to_vec(), ..sig };
            let handle = self.cx.is_prelude_handle(sym);
            let (solved, targs) = self.solve_call(&generic, last, args, span, &name, handle);
            (solved, Ty::Named { sym, args: targs })
        } else {
            (sig, Ty::plain(sym))
        };
        // A C++ constructor is given the object it makes, and may keep it.
        self.require_unsafe_call(span, &sig, &format!("{name}::{name}"));
        let args = self.check_args(&sig, args, span, &name);
        self.refuse_abstract(sym, span);
        let callee = hir::Callee::Ctor { owner: sym, index };
        Some(self.mk(e, ty, hir::ExprKind::Call { callee, args }))
    }

    /// `Event::Sound(5)`: a variant carrying a struct is built as its struct is, so the
    /// call is that struct's constructor's, and `Event::Sound(s)` wraps a `Sound` already
    /// made (spec §7.5; the user's call, T-0041). `None` where the path is not such a
    /// variant.
    fn carried_variant_call(
        &mut self,
        p: &Path,
        args: &[Expr],
        expected: Option<&Ty>,
        e: &Expr,
    ) -> Option<Checked> {
        let (owner, index) = self.union_variant_path(p)?;
        self.carried(owner, index)?;
        let union_args = self.variant_args(p, owner, expected, None);
        let last = p.segments.last().expect("a path has segments");
        Some(self.variant_from_call(owner, index, union_args, last, args, e))
    }

    /// `.Sound(5)` where an `Event` is wanted: [`Self::carried_variant_call`] with the union
    /// taken from what is expected, as `.Sound{ id: 5 }` takes it (spec §7.5).
    fn carried_dot_call(
        &mut self,
        name: &Ident,
        args: &[Expr],
        expected: Option<&Ty>,
        e: &Expr,
    ) -> Option<Checked> {
        let want = match expected.map(|t| self.subst(t))? {
            Ty::Optional(inner) => (*inner).clone(),
            t => t,
        };
        let Ty::Named { sym: owner, args: union_args } = want else { return None };
        let index = match self.cx.table.get(owner) {
            Some(ItemSig::Union { variants, .. }) => {
                variants.iter().position(|v| v.name == name.name)?
            }
            _ => return None,
        };
        self.carried(owner, index)?;
        let last =
            dz_ast::PathSegment { span: name.span, name: name.clone(), generics: Vec::new() };
        Some(self.variant_from_call(owner, index, union_args, &last, args, e))
    }

    /// The struct `owner`'s variant `index` carries, if it is a bare one.
    fn carried(&self, owner: SymbolId, index: usize) -> Option<SymbolId> {
        match self.cx.table.get(owner) {
            Some(ItemSig::Union { variants, .. }) => variants.get(index)?.carries,
            _ => None,
        }
    }

    /// The variant `index` of `owner`, carrying a struct, from a call's arguments: the one
    /// value wrapped when it is that struct, its constructor's arguments otherwise.
    fn variant_from_call(
        &mut self,
        owner: SymbolId,
        index: usize,
        union_args: Vec<Ty>,
        last: &dz_ast::PathSegment,
        args: &[Expr],
        e: &Expr,
    ) -> Checked {
        let carried = self.carried(owner, index).expect("a bare variant");
        let union_ty = Ty::Named { sym: owner, args: union_args };
        let carried_ty = Ty::plain(carried);
        let wraps = args.len() == 1
            && matches!(self.expr_quiet_as(&args[0], &carried_ty),
                Ty::Named { sym, .. } if sym == carried);
        let value = if wraps {
            let c = self.expr(&args[0], Some(&carried_ty));
            self.expect(&carried_ty, &c.ty, args[0].span);
            c
        } else {
            match self.ctor_call(carried, last, last.span, args, e) {
                Some(c) => c,
                None => {
                    for a in args {
                        self.expr(a, None);
                    }
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                }
            }
        };
        let kind = hir::ExprKind::UnionVariant {
            owner,
            index,
            payload: vec![Some(value.id)],
            whole: true,
        };
        self.mk(e, union_ty, kind)
    }

    /// Whether a method called on `base` may take `&mut self`, as
    /// [`Self::require_mutable_receiver`] decides, saying nothing.
    fn receiver_mutable(&mut self, base: &Expr, base_ty: &Ty) -> bool {
        match base_ty {
            Ty::Ref { mutable, .. } | Ty::Ptr { mutable, .. } | Ty::OwnPtr { mutable, .. } => {
                *mutable
            }
            _ => {
                let asking = std::mem::replace(&mut self.asking_mutability, true);
                let m = self.place_mutability(base).unwrap_or(true);
                self.asking_mutability = asking;
                m
            }
        }
    }

    fn require_mutable_receiver(&mut self, base: &Expr, base_ty: &Ty, method: &str) {
        self.parallel_write(base);
        if !matches!(base_ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. })
            && self.refuse_const_member(base)
        {
            return;
        }
        let (ok, help) = match base_ty {
            Ty::Ref { mutable, .. } => (*mutable, None),
            Ty::Ptr { mutable, .. } | Ty::OwnPtr { mutable, .. } => (
                *mutable,
                Some(
                    "the method takes `&mut self`, and a `^T` is only read through — \
                     take a `^mut T` (spec §5.2)",
                ),
            ),
            _ => {
                let ok = self.place_mutability(base).unwrap_or(true);
                (ok, None)
            }
        };
        if !ok {
            let param = match &base.kind {
                ExprKind::Path(p) if p.segments.len() == 1 => {
                    self.param_write_help(&p.segments[0].name.name)
                }
                _ => None,
            };
            let help = match self.read_only_view_help(base).or(param) {
                Some(h) => h,
                None => help
                    .unwrap_or(
                        "the method takes `&mut self` — bind with `let mut`, or take `&mut` \
                         here (spec §7.3)",
                    )
                    .to_owned(),
            };
            self.cx.error_help(
                codes::NOT_MUTABLE,
                base.span,
                format!("`{method}` needs a mutable receiver"),
                "this is not mutable",
                help,
            );
        }
    }

    /// Check a call's arguments against a signature, returning the nodes built for them.
    fn check_args(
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
    fn own_store(&mut self, want: &Ty, value: &Expr, id: hir::ExprId) {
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
    fn argument(&mut self, a: &Expr, want: &Ty) -> hir::ExprId {
        let c = self.expr(a, Some(want));
        if let Some(converted) = self.implicit_as(&c, want, a) {
            return converted;
        }
        self.expect(want, &c.ty, a.span);
        c.id
    }

    /// The argument `a`, checked as `c`, converted where its type implements
    /// `ImplicitAs<want>` and is not already a `want`. A temporary lives until the call it
    /// is an argument of returns.
    ///
    /// Never to a parameter's own type parameter: the conversion is chosen by the
    /// type wanted, and a generic call's arguments are what decide that type (§8.1).
    fn implicit_as(&mut self, c: &Checked, want: &Ty, a: &Expr) -> Option<hir::ExprId> {
        let want = self.subst(want);
        let got = self.subst(&c.ty);
        if want.is_wildcard() || got.is_wildcard() || want.has_params() {
            return None;
        }
        if assignable(&want, &got) || self.base_convertible(&want, &got) {
            return None;
        }
        // A C `const char*` parameter, `^cstr`, takes a borrowed `&cstr`, so a `String` or a
        // `Path` converts to that for it (spec §7.2, §15.2).
        let want = if want == Ty::RawCStr { Ty::CStr } else { want };
        self.converted(c, &want, "ImplicitAs", a, a.span)
    }

    /// `As<want>::convert` called on `c`, the value of `place`, when its type, or what a
    /// reference to it refers to, implements `by`: `As` where the conversion is written, and
    /// `ImplicitAs`, which requires `As` and has no method of its own, where it is not. The
    /// value is the receiver, so it is borrowed as any `&self` method borrows it.
    fn converted(
        &mut self,
        c: &Checked,
        want: &Ty,
        by: &str,
        place: &Expr,
        span: Span,
    ) -> Option<hir::ExprId> {
        let (want, got) = (self.subst(want), self.subst(&c.ty));
        let source = match &got {
            Ty::Ref { inner, .. } => (**inner).clone(),
            t => t.clone(),
        };
        let trait_sym = self.cx.prelude_trait(by)?;
        let r = TraitRef { trait_sym, args: vec![want.clone()], span: Span::DUMMY };
        if !self.cx.table.implements(&source, &r) {
            return None;
        }
        self.refuse_unaddressable_receiver(place);
        let callee = hir::Callee::Method {
            recv: c.id,
            owner: self.cx.prelude_trait("As")?,
            name: "convert".to_owned(),
            method_args: Vec::new(),
        };
        Some(self.hir.expr(span, want, hir::ExprKind::Call { callee, args: Vec::new() }).id)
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
                ids.push(c.id);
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

    /// The arguments after a variadic call's own, which can only be passed by name —
    /// `total("a", 1, 2, scale = 10)` — since a positional one would be taken as
    /// one more variadic argument (spec §7.2). Each is pushed onto `ids` in parameter order.
    /// One left out before a later one given gets its default as a `DefaultArg`; those left
    /// out at the end are filled in by C++, as any trailing default is.
    fn named_args(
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
    fn variadic_element(&mut self, a: &Expr, elem: &Ty) -> hir::ExprId {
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

    /// The declaration a path's *owner* segment names: the item itself for `f`, and the
    /// type or module member for `Type::Variant` and `module::f`.
    /// `Head::query` where `Head` names a type (spec §5.5). `None` when `Head` is not a type,
    /// or is a type whose own member of that name should win.
    fn path_type_query(&mut self, head: &PathSegment, q: &Ident) -> Option<(Ty, hir::ExprKind)> {
        let name = &head.name.name;
        let is_param = self.cx.param_in_scope(name).is_some();
        let is_builtin = crate::builtin_type(name).is_some();
        if !is_param && !is_builtin {
            // A declared type answers only if it has no member of that name.
            let sym = self.cx.res.lookup_in_file(self.cx.module, self.cx.file, name)?;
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

    /// `error(code?, "…", args…)` (spec §9.1, §9.2): the `Error` it builds, a literal of
    /// `std`'s struct — its code, its message formatted as `format!` formats one, so any
    /// `Format` argument is written, and its `#location` — handed to `error`, which fails
    /// with it. The message is placed as `format!`'s `String` is, where the caller keeps
    /// the error (§14.6, T-0617).
    fn error_call(&mut self, e: &Expr, args: &[Expr], span: Span) -> Checked {
        let fails = Ty::Fallible(Rc::new(Ty::Never));
        // The code is optional and comes first: a first argument that is not the format
        // string is the code (§9.1).
        let has_code = args.len() > 1 && format_literal(&args[0]).is_none();
        let at = usize::from(has_code);
        let error = self.cx.prelude_decl("Error", SymbolKind::Struct);
        let (Some(error), true) = (error, args.len() > at) else {
            if args.len() <= at {
                self.cx.error_help(
                    codes::BAD_FORMAT_STRING,
                    span,
                    "`error` needs a format string",
                    "no format string",
                    "write `error(\"…\")` (spec §9.1)",
                );
            }
            for a in args {
                self.expr(a, None);
            }
            return self.mk(e, fails, hir::ExprKind::Error);
        };
        let code = if has_code {
            let c = self.expr(&args[0], None);
            let integral = c.ty.is_integral() || self.cx.table.is_enum(&c.ty);
            if !integral && !c.ty.is_wildcard() && !c.ty.mentions_error() {
                let shown = self.cx.name_of(&c.ty);
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    args[0].span,
                    format!("an error's code is a `u32`, and this is a `{shown}`"),
                    "not an integer or an enum",
                    "give a number, or a variant of an enum of your own (spec §9.2)",
                );
            }
            let cast = hir::ExprKind::Cast { operand: c.id, explicit: false };
            Some(self.hir.expr(args[0].span, Ty::Int(IntTy::U32), cast).id)
        } else {
            None
        };
        let format = Ident { span, name: "format".to_owned() };
        let message = self.format_macro(e, &format, &args[at..]);
        let location = hir::ExprKind::Intrinsic { name: "location".into(), args: Vec::new() };
        let location = self.hir.expr(span, Ty::Builtin(ty::BuiltinTy::SourceLocation), location);
        let names: Vec<String> = self
            .cx
            .table
            .struct_sig(error)
            .map(|s| s.fields.iter().map(|f| f.name.clone()).collect())
            .unwrap_or_default();
        let fields = names
            .iter()
            .map(|n| match n.as_str() {
                "code" => code,
                "message" => Some(message.id),
                "location" => Some(location.id),
                _ => None,
            })
            .collect();
        let value = hir::ExprKind::StructLit { ty: error, fields };
        let value = self.hir.expr(span, Ty::plain(error), value).id;
        self.mk(e, fails, hir::ExprKind::Builtin { name: "error".into(), args: vec![value] })
    }

    /// `println!("…", args)` and the rest of the formatting macros (spec §12.9).
    ///
    /// The format string is parsed here, so a wrong argument count, an unknown `{:spec}` or
    /// an argument with no `Format` is an ordinary compile error pointing into the literal.
    /// The invocation then lowers to what it means — with no intermediate string and nothing
    /// parsed at run time — as a block: a `Formatter` on the output, and per placeholder the
    /// literal text before it and one `Format::format` call, so each argument is evaluated
    /// as its placeholder is written, left to right.
    fn format_macro(&mut self, e: &Expr, name: &Ident, args: &[Expr]) -> Checked {
        let which = name.name.as_str();
        let string = self.cx.prelude_decl("String", SymbolKind::Struct);
        let result = match which {
            "panic" => Ty::Never,
            "format" => string.map_or(Ty::Error, Ty::plain),
            _ => Ty::Void,
        };
        let split = args
            .iter()
            .position(|a| matches!(a.kind, ExprKind::Named { .. }))
            .unwrap_or(args.len());
        let (positional, named) = args.split_at(split);
        self.format_named_args(which, named);

        let Some(fmt) = positional.first() else {
            self.cx.error_help(
                codes::BAD_FORMAT_STRING,
                e.span,
                format!("`{which}!` needs a format string"),
                "no format string",
                format!("write `{which}!(\"…\")` (spec §12.9)"),
            );
            return self.mk(e, result, hir::ExprKind::Error);
        };
        // `println!("{}", ..xs)` gives a slice whose length is not known until it runs.
        if let Some(a) = positional[1..].iter().find(|a| spread(a).is_some()) {
            self.cx.error_help(
                codes::BAD_FORMAT_STRING,
                a.span,
                "a format string cannot be checked against a spread",
                "how many values `..` gives is not known here",
                "pass the values one by one, so each `{}` has its own; for however many there \
                 are, write a loop — `for x in xs { print!(\"{} \", x) }` — and a macro that \
                 forwards its arguments repeats them in its pattern (spec §12.9)",
            );
            for a in &positional[1..] {
                self.expr(spread(a).unwrap_or(a), None);
            }
            return self.mk(e, result, hir::ExprKind::Error);
        }
        let checked: Vec<Checked> = positional[1..].iter().map(|a| self.expr(a, None)).collect();
        let mut values: &[Checked] = &checked;
        let mut value_args = &positional[1..];
        // `panic!("…", args…, loc)`: a final `SourceLocation` is where the panic reports it
        // happened, not something to write — which is how `assert` names its caller's line
        // (spec §9.8, §12.7). It cannot be mistaken for a value, since it has no `Format`.
        let mut loc = None;
        if which == "panic" && values.last().is_some_and(|v| is_source_location(&v.ty)) {
            loc = values.last().map(|v| v.id);
            values = &values[..values.len() - 1];
            value_args = &value_args[..value_args.len() - 1];
        }
        let Some(raw) = format_literal(fmt) else {
            self.expr(fmt, None);
            self.not_a_format_literal(fmt);
            return self.mk(e, result, hir::ExprKind::Error);
        };
        let raw_string = matches!(fmt.kind, ExprKind::RawStr(_));
        let Some(holes) = self.format_holes(fmt, raw) else {
            return self.mk(e, result, hir::ExprKind::Error);
        };
        if holes.iter().any(|h| h.spec.is_none()) {
            let args: Vec<Span> = value_args.iter().map(|a| a.span).collect();
            self.names_in_format(which, fmt, raw, &holes, &args, loc.is_some());
            return self.mk(e, result, hir::ExprKind::Error);
        }
        let typed: Vec<(Span, Ty)> = values
            .iter()
            .zip(value_args)
            .map(|(v, a)| (a.span, self.subst(&v.ty).defaulted()))
            .collect();
        let (Some(formatter), Some(format_trait)) = (
            self.cx.prelude_decl("Formatter", SymbolKind::Struct),
            self.cx.prelude_trait("Format"),
        ) else {
            return self.mk(e, result, hir::ExprKind::Error);
        };
        if !self.check_format_args(&holes, &typed, fmt.span, format_trait) {
            return self.mk(e, result, hir::ExprKind::Error);
        }

        let span = e.span;
        let piece = |from: usize, to: usize| format_piece(&raw[from..to], raw_string);

        // A panic with nothing to fill in says its text as it is: nothing to build.
        if which == "panic" && holes.is_empty() {
            let text = self.hir.expr(fmt.span, Ty::Str, hir::ExprKind::Str(piece(0, raw.len())));
            let args = std::iter::once(text.id).chain(loc).collect();
            return self.mk(e, Ty::Never, hir::ExprKind::Builtin { name: "panic".into(), args });
        }

        // The text around the placeholders, split here; `println!`'s line break joins the
        // last piece.
        let mut pieces = Vec::with_capacity(holes.len() + 1);
        let mut at = 0;
        for hole in &holes {
            pieces.push(piece(at, hole.start));
            at = hole.end;
        }
        let mut tail = piece(at, raw.len());
        if which.ends_with("ln") {
            tail.push('\n');
        }
        pieces.push(tail);
        let stream = i128::from(which.starts_with('e'));

        // With nothing to fill in, the text is all there is: written as it is, or copied.
        if values.is_empty() {
            let text = self.hir.expr(fmt.span, Ty::Str, hir::ExprKind::Str(pieces.concat()));
            return match (which, string) {
                ("format", Some(string)) => {
                    let args = vec![text.id];
                    let callee = hir::Callee::Ctor { owner: string, index: 0 };
                    self.mk(e, result, hir::ExprKind::Call { callee, args })
                }
                ("format", None) => self.mk(e, result, hir::ExprKind::Error),
                _ => match self.cx.prelude_decl("stream_write", SymbolKind::Fn) {
                    Some(sym) => {
                        let which =
                            self.hir.expr(span, Ty::Int(IntTy::I32), hir::ExprKind::Int(stream));
                        let callee = hir::Callee::Fn { sym, type_args: Vec::new() };
                        let args = vec![which.id, text.id];
                        self.mk(e, Ty::Void, hir::ExprKind::Call { callee, args })
                    }
                    None => self.mk(e, result, hir::ExprKind::Error),
                },
            };
        }

        // The arguments are evaluated as a call's are — left to right, all before anything is
        // written — and bound, so what their evaluation made lives until the text is written
        // (D-0080). Then each is written by its own `Format::format`, called directly, so a
        // generic implementation needs no vtable.
        let mut bound: Vec<(hir::ExprId, Ty)> = Vec::with_capacity(values.len() + 2);
        let mut writes = Vec::with_capacity(values.len());
        for (((v, (at, t)), a), hole) in values.iter().zip(&typed).zip(value_args).zip(&holes) {
            // A pointer is written as what it points at, or under `{:p}` as its address.
            if let Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } = t {
                if spec_kind(hole.spec.as_deref().unwrap_or("")) == "p" {
                    let usize_ty = Ty::Int(IntTy::Usize);
                    let cast = hir::ExprKind::Cast { operand: v.id, explicit: false };
                    bound.push((self.hir.expr(*at, usize_ty.clone(), cast).id, usize_ty));
                    writes.push(FormatWrite::Address);
                    continue;
                }
                let read_only = Ty::Ptr { mutable: false, inner: inner.clone() };
                let arg = if *t == read_only {
                    v.id
                } else {
                    let cast = hir::ExprKind::Cast { operand: v.id, explicit: false };
                    self.hir.expr(*at, read_only.clone(), cast).id
                };
                bound.push((arg, read_only));
                writes.push(FormatWrite::Pointee((**inner).clone()));
                continue;
            }
            writes.push(FormatWrite::Value);
            if matches!(t, Ty::Ref { .. }) {
                bound.push((v.id, t.clone()));
                continue;
            }
            // A C bit-field has no address, so it is referred to through a copy (§15.2).
            let place = match self.bitfield_name(a) {
                Some(_) => {
                    self.hir
                        .expr(
                            *at,
                            t.clone(),
                            hir::ExprKind::Cast { operand: v.id, explicit: false },
                        )
                        .id
                }
                None => v.id,
            };
            let r = Ty::reference(false, t.clone());
            let kind = hir::ExprKind::Ref { mutable: false, place, temporary: true };
            bound.push((self.hir.expr(*at, r.clone(), kind).id, r));
        }
        // What the invocation is given besides the values is evaluated with them, in the
        // order it is written: `panic!`'s location, last of all.
        let extra_from = bound.len();
        if let Some(l) = loc {
            bound.push((l, Ty::Builtin(dz_hir::ty::BuiltinTy::SourceLocation)));
        }
        let mut args = Vec::with_capacity(bound.len());
        let mut params = Vec::with_capacity(bound.len());
        for (arg, ty) in bound {
            args.push(arg);
            params.push(self.hir.local("arg·", ty, false, span, LocalKind::Binding));
        }
        let extras = &params[extra_from..];
        let loc_param = if loc.is_some() { extras.last().copied() } else { None };

        let fmt_ty = Ty::plain(formatter);
        let f = self.hir.local("fmt·", fmt_ty.clone(), true, span, LocalKind::Let);
        let mut outer = Vec::new();
        // `format!` builds its `String` once the arguments are in hand, and appends to it.
        let text = match (which, string) {
            ("format", Some(string)) => {
                let string_ty = Ty::plain(string);
                let text = self.hir.local("text·", string_ty.clone(), true, span, LocalKind::Let);
                let empty = self.hir.expr(span, Ty::Str, hir::ExprKind::Str(String::new())).id;
                let callee = hir::Callee::Ctor { owner: string, index: 0 };
                let call = hir::ExprKind::Call { callee, args: vec![empty] };
                let init = self.hir.expr(span, string_ty.clone(), call).id;
                let local = Some(text);
                outer.push(self.hir.stmt(span, hir::StmtKind::Let { local, init: Some(init) }));
                Some(text)
            }
            _ => None,
        };
        let usize_ty = Ty::Int(IntTy::Usize);
        let string_call = |this: &mut Self, recv: hir::ExprId, name: &str, args, ty: Ty| {
            let owner = string.expect("only `format!` makes a `String`");
            let callee =
                hir::Callee::Method { recv, owner, name: name.into(), method_args: Vec::new() };
            this.hir.expr(span, ty, hir::ExprKind::Call { callee, args }).id
        };
        // Text made only of text, every placeholder a `str` or a `String` with no spec, is
        // appended piece by piece into a string sized once from their lengths, with no
        // `Formatter`: an error's message is most often this, and is made on a failing path
        // that may run on every pass of a loop (T-0617).
        let value_ty = |this: &Self, p: LocalId| match this.hir_local_ty(p) {
            Ty::Ref { inner, .. } => (*inner).clone(),
            t => t,
        };
        let plain = |t: &Ty| *t == Ty::Str || string.is_some_and(|s| *t == Ty::plain(s));
        if let Some(text) = text.filter(|_| {
            holes.iter().all(|h| h.spec.as_deref().map_or(true, str::is_empty))
                && writes.iter().all(|w| matches!(w, FormatWrite::Value))
                && params.iter().all(|&p| plain(&value_ty(self, p)))
        }) {
            let string_ty = self.hir_local_ty(text);
            // The value `p` holds, as a `str`: read anew at each use, so no node of the
            // tree is in it twice.
            let read = |this: &mut Self, i: usize, p: LocalId, len: bool| {
                let (at, ty, value_ty) = (typed[i].0, this.hir_local_ty(p), value_ty(this, p));
                let arg = this.hir.expr(at, ty.clone(), hir::ExprKind::Local(p)).id;
                let value = match ty {
                    Ty::Ref { .. } => {
                        this.hir.expr(at, value_ty.clone(), hir::ExprKind::Deref(arg)).id
                    }
                    _ => arg,
                };
                match (value_ty == Ty::Str, len) {
                    (true, false) => value,
                    (true, true) => {
                        this.hir.expr(at, usize_ty.clone(), hir::ExprKind::Len(value)).id
                    }
                    (false, false) => string_call(this, value, "as_str", Vec::new(), Ty::Str),
                    (false, true) => {
                        string_call(this, value, "byte_len", Vec::new(), usize_ty.clone())
                    }
                }
            };
            // Its length: the pieces' and the values'.
            let fixed: usize = pieces.iter().map(String::len).sum();
            let mut room = (fixed > 0).then(|| {
                self.hir.expr(span, usize_ty.clone(), hir::ExprKind::Int(fixed as i128)).id
            });
            for (i, &p) in params.iter().enumerate() {
                let n = read(self, i, p, true);
                room = Some(match room {
                    None => n,
                    Some(lhs) => {
                        let sum = hir::ExprKind::Binary { op: BinaryOp::Add, lhs, rhs: n };
                        self.hir.expr(span, usize_ty.clone(), sum).id
                    }
                });
            }
            let mut parts = Vec::with_capacity(pieces.len() + params.len());
            for (i, piece) in pieces.iter().enumerate() {
                if !piece.is_empty() {
                    let piece = hir::ExprKind::Str(piece.clone());
                    parts.push(self.hir.expr(fmt.span, Ty::Str, piece).id);
                }
                if let Some(&p) = params.get(i) {
                    parts.push(read(self, i, p, false));
                }
            }
            if let Some(room) = room {
                let recv = self.hir.expr(span, string_ty.clone(), hir::ExprKind::Local(text)).id;
                let call = string_call(self, recv, "reserve", vec![room], Ty::Void);
                outer.push(self.hir.stmt(span, hir::StmtKind::Expr(call)));
            }
            for part in parts {
                let recv = self.hir.expr(span, string_ty.clone(), hir::ExprKind::Local(text)).id;
                let call = string_call(self, recv, "push_str", vec![part], Ty::Void);
                outer.push(self.hir.stmt(span, hir::StmtKind::Expr(call)));
            }
            let local = self.hir.expr(span, string_ty.clone(), hir::ExprKind::Local(text)).id;
            let moved = self.hir.expr(span, string_ty, hir::ExprKind::Move(local)).id;
            outer.push(self.hir.stmt(span, hir::StmtKind::Expr(moved)));
            let body = self.hir.block(span, outer);
            return self.mk(e, result, hir::ExprKind::Formatted { args, params, body });
        }
        let assoc = |name: &str| hir::Callee::Assoc {
            owner: formatter,
            type_args: Vec::new(),
            name: name.into(),
            method_args: Vec::new(),
        };
        let init = match text {
            Some(text) => {
                let ty = self.hir_local_ty(text);
                let place = self.hir.expr(span, ty.clone(), hir::ExprKind::Local(text)).id;
                let kind = hir::ExprKind::Ref { mutable: true, place, temporary: false };
                let out = self.hir.expr(span, Ty::reference(true, ty), kind).id;
                hir::ExprKind::Call { callee: assoc("string"), args: vec![out] }
            }
            // A panic must not allocate, since the allocators panic too: its message is
            // written into the `Formatter` itself.
            None if which == "panic" => {
                hir::ExprKind::Call { callee: assoc("message"), args: Vec::new() }
            }
            None => {
                let which = self.hir.expr(span, Ty::Int(IntTy::I32), hir::ExprKind::Int(stream));
                hir::ExprKind::Call { callee: assoc("stream"), args: vec![which.id] }
            }
        };
        let init = self.hir.expr(span, fmt_ty.clone(), init).id;
        let mut stmts =
            vec![self.hir.stmt(span, hir::StmtKind::Let { local: Some(f), init: Some(init) })];

        let tail = pieces.pop().unwrap_or_default();
        for (i, (write, piece)) in writes.into_iter().zip(pieces).enumerate() {
            let spec = holes[i].spec.clone().unwrap_or_default();
            let piece = self.hir.expr(fmt.span, Ty::Str, hir::ExprKind::Str(piece)).id;
            let spec = self.hir.expr(fmt.span, Ty::Str, hir::ExprKind::Str(spec)).id;
            stmts.push(self.formatter_call(f, formatter, "begin_arg", vec![piece, spec], span));
            let arg_span = typed[i].0;
            let param = params[i];
            let param_ty = self.hir_local_ty(param);
            let arg = self.hir.expr(arg_span, param_ty, hir::ExprKind::Local(param)).id;
            let write = match write {
                FormatWrite::Value => {
                    // The receiver is what the reference refers to: a `cstr` is a C++ pointer,
                    // which a reference receiver would be read through.
                    let value_ty = match self.hir_local_ty(param) {
                        Ty::Ref { inner, .. } => (*inner).clone(),
                        t => t,
                    };
                    let value = self.hir.expr(arg_span, value_ty, hir::ExprKind::Deref(arg)).id;
                    let recv = self.hir.expr(arg_span, fmt_ty.clone(), hir::ExprKind::Local(f)).id;
                    let kind = hir::ExprKind::Ref { mutable: true, place: recv, temporary: false };
                    let out = self.hir.expr(arg_span, Ty::reference(true, fmt_ty.clone()), kind);
                    let callee = hir::Callee::Method {
                        recv: value,
                        owner: format_trait,
                        name: "format".into(),
                        method_args: Vec::new(),
                    };
                    let call = hir::ExprKind::Call { callee, args: vec![out.id] };
                    let call = self.hir.expr(arg_span, Ty::Void, call);
                    self.hir.stmt(arg_span, hir::StmtKind::Expr(call.id))
                }
                FormatWrite::Pointee(t) => {
                    self.formatter_generic_call(f, formatter, "write_pointee", t, arg, arg_span)
                }
                FormatWrite::Address => {
                    self.formatter_call(f, formatter, "write_address", vec![arg], arg_span)
                }
            };
            stmts.push(write);
            // Only a width has anything to finish, and whether there is one is known here.
            if spec_kind(&holes[i].spec.clone().unwrap_or_default()).len()
                != holes[i].spec.as_ref().map_or(0, String::len)
            {
                stmts.push(self.formatter_call(f, formatter, "end_arg", Vec::new(), span));
            }
        }
        let tail = self.hir.expr(fmt.span, Ty::Str, hir::ExprKind::Str(tail)).id;
        stmts.push(self.formatter_call(f, formatter, "finish", vec![tail], span));

        let body = match text {
            // The `Formatter` is done with the text before it is handed back.
            Some(text) => {
                let inner = self.hir.block(span, stmts);
                let inner = self.hir.expr(span, Ty::Void, hir::ExprKind::Block(inner)).id;
                outer.push(self.hir.stmt(span, hir::StmtKind::Expr(inner)));
                let ty = self.hir_local_ty(text);
                let local = self.hir.expr(span, ty.clone(), hir::ExprKind::Local(text)).id;
                let moved = self.hir.expr(span, ty, hir::ExprKind::Move(local)).id;
                outer.push(self.hir.stmt(span, hir::StmtKind::Expr(moved)));
                self.hir.block(span, outer)
            }
            None if which == "panic" => {
                let recv = self.hir.expr(span, fmt_ty, hir::ExprKind::Local(f)).id;
                let callee = hir::Callee::Method {
                    recv,
                    owner: formatter,
                    name: "message_text".into(),
                    method_args: Vec::new(),
                };
                let call = hir::ExprKind::Call { callee, args: Vec::new() };
                let message = self.hir.expr(span, Ty::Str, call).id;
                let mut args = vec![message];
                if let Some(p) = loc_param {
                    let ty = self.hir_local_ty(p);
                    args.push(self.hir.expr(span, ty, hir::ExprKind::Local(p)).id);
                }
                let panic = hir::ExprKind::Builtin { name: "panic".into(), args };
                let panic = self.hir.expr(span, Ty::Never, panic);
                stmts.push(self.hir.stmt(span, hir::StmtKind::Expr(panic.id)));
                self.hir.block(span, stmts)
            }
            None => self.hir.block(span, stmts),
        };
        let formatted = hir::ExprKind::Formatted { args, params, body };
        if which != "panic" {
            return self.mk(e, result, formatted);
        }
        // A panic is a statement of its own, as `panic!` with nothing to fill in is.
        let formatted = self.hir.expr(span, Ty::Never, formatted).id;
        let stmt = self.hir.stmt(span, hir::StmtKind::Expr(formatted));
        let block = self.hir.block(span, vec![stmt]);
        self.mk(e, Ty::Never, hir::ExprKind::Block(block))
    }

    /// The type of a local this body has made.
    fn hir_local_ty(&self, l: LocalId) -> Ty {
        self.hir.local_ty(l).clone()
    }

    /// `f.name(args)` on a formatting macro's `Formatter`, as a statement (spec §12.9).
    fn formatter_call(
        &mut self,
        f: LocalId,
        formatter: SymbolId,
        name: &str,
        args: Vec<hir::ExprId>,
        span: Span,
    ) -> StmtId {
        let recv = self.hir.expr(span, Ty::plain(formatter), hir::ExprKind::Local(f)).id;
        let callee =
            hir::Callee::Method { recv, owner: formatter, name: name.into(), method_args: vec![] };
        let call = self.hir.expr(span, Ty::Void, hir::ExprKind::Call { callee, args });
        self.hir.stmt(span, hir::StmtKind::Expr(call.id))
    }

    /// `f.name<t>(arg)` on a formatting macro's `Formatter`, as a statement: one of its
    /// generic methods, instantiated for what a pointer argument points at.
    fn formatter_generic_call(
        &mut self,
        f: LocalId,
        formatter: SymbolId,
        name: &str,
        t: Ty,
        arg: hir::ExprId,
        span: Span,
    ) -> StmtId {
        let recv = self.hir.expr(span, Ty::plain(formatter), hir::ExprKind::Local(f)).id;
        let callee =
            hir::Callee::Method { recv, owner: formatter, name: name.into(), method_args: vec![t] };
        let call = self.hir.expr(span, Ty::Void, hir::ExprKind::Call { callee, args: vec![arg] });
        self.hir.stmt(span, hir::StmtKind::Expr(call.id))
    }

    /// What a formatting macro is given by name, which is nothing: each one is reported
    /// (spec §7.2, §12.9). `format!`'s text is placed by the compiler (spec §14.6).
    fn format_named_args(&mut self, which: &str, named: &[Expr]) {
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
            let help = if which == "format" && name.name == "allocator" {
                "the compiler places the text `format!` builds, so no allocator is passed \
                 (spec §14.6)"
                    .to_owned()
            } else {
                format!("`{which}!` takes nothing by name (spec §12.9)")
            };
            self.cx.error_help(
                codes::BAD_NAMED_ARG,
                name.span,
                format!("`{which}!` has no parameter `{}` to pass by name", name.name),
                "no such parameter",
                help,
            );
            self.expr(value, None);
        }
    }

    /// Each argument of a formatting macro has a way to be written — an implementation of
    /// `Format`, which `std` gives the numbers, `bool`, `char`, `str`, `cstr` and `String`
    /// — and suits its placeholder's spec, and there is one argument per placeholder
    /// (spec §12.9). False when anything was reported, so nothing is lowered.
    fn check_format_args(
        &mut self,
        holes: &[Hole],
        values: &[(Span, Ty)],
        fmt: Span,
        format_trait: SymbolId,
    ) -> bool {
        let mut ok = holes.iter().all(|h| h.spec.is_some());
        for (i, (at, t)) in values.iter().enumerate() {
            // An argument already reported has nothing more to say about itself, nor one
            // whose type has a refused part, `parts.peek()` of a refused `BinaryHeap<&str>`.
            if t.peeled().is_wildcard() || t.mentions_error() {
                ok = false;
                continue;
            }
            let hole = holes.get(i);
            // `{:p}` writes a pointer's address, whatever it points at.
            if let Some(Hole { spec: Some(spec), span, .. }) = hole {
                if spec_kind(spec) == "p" {
                    ok &= self.check_spec(spec, *span, t);
                    continue;
                }
            }
            // A pointer is written as what it points at, as a reference is.
            let inner = match t {
                Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => inner.peeled_refs(),
                _ => t.peeled_refs(),
            };
            let r = TraitRef { trait_sym: format_trait, args: Vec::new(), span: *at };
            if !self.satisfies(inner, &r) {
                self.not_formattable(inner, *at);
                ok = false;
                continue;
            }
            let Some(Hole { spec: Some(spec), span, .. }) = hole else { continue };
            // A type's own `Format` reads the spec itself, through `Formatter::hex` and
            // `precision`, so it decides what `{:x}` means for it — and so does whatever a
            // type parameter turns out to be; the built-in kinds' answers are known here.
            if matches!(inner, Ty::Named { .. } | Ty::Param(_) | Ty::Assoc(_)) {
                continue;
            }
            ok &= self.check_spec(spec, *span, inner);
        }
        ok & self.check_format_count(holes.len(), values.len(), fmt)
    }

    /// An argument of a formatting macro with no `Format`, said as what to do about it.
    fn not_formattable(&mut self, t: &Ty, at: Span) {
        // An argument already wrong inside, `max!(hp, "seven")` whose comparison was refused and
        // whose arms then disagree, has no type worth naming: one mistake, one error (T-0590).
        let file = self.cx.file;
        let inside = self.cx.diags.iter().any(|d| {
            d.primary_span()
                .is_some_and(|(f, s)| f == file && at.start <= s.start && s.end <= at.end)
        });
        if inside {
            return;
        }
        let shown = self.cx.name_of(t);
        let skipped = self
            .cx
            .prelude_trait("Format")
            .and_then(|tr| Some((tr, self.cx.table.not_inherited_from(t, tr)?)));
        let help = match t {
            _ if skipped.is_some() => {
                let (tr, base) = skipped.expect("tested");
                self.not_inherited_help(t, tr, base)
            }
            Ty::Named { sym, .. } if self.cx.res.symbol(*sym).kind == SymbolKind::Enum => {
                "an enum is written through its backing integer: `x as i32` (spec §7.4)".to_owned()
            }
            Ty::Optional(_) => {
                "take the value out first, with `or` or `if let` (spec §9.4)".to_owned()
            }
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => "`{}` writes what a pointer points at, one \
                                                   level down: write `p^` to reach further, or \
                                                   `{:p}` for the address (spec §12.9)"
                .to_owned(),
            Ty::Named { .. } => format!(
                "write `impl Format for {shown}` to give it a way to be written, or format the \
                 fields you mean (spec §12.9)"
            ),
            _ => "the numbers, `bool`, `char`, `str`, `cstr`, `String` and every type with \
                  `impl Format` can be formatted (spec §12.9)"
                .to_owned(),
        };
        self.cx.error_help(
            codes::NOT_FORMATTABLE,
            at,
            format!("`{shown}` does not implement `Format`"),
            "no way to write this",
            help,
        );
    }

    /// Whether `{:spec}` suits a value of a built-in kind, reported at the placeholder when
    /// it does not (spec §12.9).
    fn check_spec(&mut self, spec: &str, here: Span, t: &Ty) -> bool {
        let Err(why) = spec_fits(spec, t) else { return true };
        // `{:p}` is about the pointer itself; every other spec about what it points at.
        let shown = if spec_kind(spec) == "p" {
            self.cx.name_of(t.peeled_refs())
        } else {
            self.cx.name_of(t.peeled())
        };
        self.cx.error_help(
            codes::BAD_FORMAT_STRING,
            here,
            format!("`{{:{spec}}}` does not suit `{shown}`"),
            why,
            "`{:x}` and `{:X}` write an integer in hex, `{:.N}` a float with N decimals, \
             `{:p}` a pointer's address; `{:N}` pads anything to N characters, and `{:0N}` a \
             number with zeros, as in `{:08x}` (spec §12.9)",
        );
        false
    }

    /// One argument per placeholder, or an error at the format string saying how many of
    /// each there are.
    fn check_format_count(&mut self, holes: usize, values: usize, fmt: Span) -> bool {
        if holes == values {
            return true;
        }
        let (h, v) = (holes, values);
        self.cx.error_help(
            codes::BAD_FORMAT_STRING,
            fmt,
            format!(
                "this format string has {h} {} but {v} {} given",
                plural(h, "placeholder"),
                if v == 1 { "argument was" } else { "arguments were" }
            ),
            format!("{h} `{{}}` here"),
            "each `{}` takes one argument, in order; write `{{` or `}}` for a literal brace \
             (spec §12.9)",
        );
        false
    }

    fn not_a_format_literal(&mut self, fmt: &Expr) {
        self.cx.error_help(
            codes::BAD_FORMAT_STRING,
            fmt.span,
            "the format string must be a string literal",
            "not a literal",
            "it is parsed at compile time, which is what makes a mismatch an error rather \
             than garbage — write `println!(\"{}\", value)` (spec §12.9)",
        );
    }

    /// `println!("{x}")`: a format string that names what it would write, which Dazzle does
    /// not do (spec §12.9). One error for the whole string, whatever its placeholders and
    /// arguments then count (T-0629), with a fix that writes `{}` for each name and passes
    /// the names as arguments, in order: certain when each name is a path of fields, and
    /// the arguments given are those of the other placeholders, or all of them already.
    fn names_in_format(
        &mut self,
        which: &str,
        fmt: &Expr,
        raw: &str,
        holes: &[Hole],
        args: &[Span],
        has_loc: bool,
    ) {
        let named: Vec<&Hole> = holes.iter().filter(|h| h.spec.is_none()).collect();
        // `x` and its spec, `>5`, from `{x:>5}`.
        let parts = |h: &Hole| {
            let inner = &raw[h.start + 1..h.end - 1];
            match inner.split_once(':') {
                Some((name, spec)) => (name.to_owned(), Some(spec.to_owned())),
                None => (inner.to_owned(), None),
            }
        };
        let names: Vec<String> = named.iter().map(|h| parts(h).0).collect();
        let quoted = names.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ");
        let first = named[0].span;
        let mut d = dz_diag::Diagnostic::error(
            codes::BAD_FORMAT_STRING,
            "format strings do not interpolate names",
        )
        .at(self.cx.file, first, "not a placeholder");
        for h in &named[1..] {
            d = d.with_secondary(self.cx.file, h.span, "nor this");
        }
        let help = if holes.len() == 1 {
            format!(
                "write `{{}}` and pass {quoted} as an argument: `{which}!(\"{{}}\", {})` — \
                 interpolation is deliberately absent (spec §12.9)",
                names[0]
            )
        } else {
            format!(
                "write `{{}}` for each and pass {quoted} as arguments, where they come among \
                 the placeholders — interpolation is deliberately absent (spec §12.9)"
            )
        };
        d = d.with_help(help);
        let path = |n: &str| {
            !n.is_empty()
                && n.split('.').all(|w| {
                    let mut c = w.chars();
                    c.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                        && c.all(|c| c.is_ascii_alphanumeric() || c == '_')
                })
        };
        let text = self.cx.map.try_get(self.cx.file).map(|f| f.text().to_owned());
        let given = args.len();
        let fits = given == holes.len() - named.len() || given == holes.len();
        if let (Some(text), true, false, true) =
            (text, fits, has_loc, names.iter().all(|n| path(n)))
        {
            let file = self.cx.file;
            let mut edits: Vec<dz_diag::Edit> = named
                .iter()
                .map(|h| {
                    let spec = parts(h).1.map(|sp| format!(":{sp}")).unwrap_or_default();
                    dz_diag::Edit { file, span: h.span, text: format!("{{{spec}}}") }
                })
                .collect();
            if given < holes.len() {
                // Every argument, in the order of the placeholders: the given ones for `{}`,
                // the names for the rest.
                let src = |s: Span| text[s.start as usize..s.end as usize].to_owned();
                let mut given_args = args.iter();
                let list: Vec<String> = holes
                    .iter()
                    .map(|h| match h.spec {
                        Some(_) => given_args.next().map(|s| src(*s)).unwrap_or_default(),
                        None => parts(h).0,
                    })
                    .collect();
                let span = match (args.first(), args.last()) {
                    (Some(a), Some(b)) => Span { start: a.start, end: b.end },
                    _ => Span { start: fmt.span.end, end: fmt.span.end },
                };
                let joined = list.join(", ");
                let text = if args.is_empty() { format!(", {joined}") } else { joined };
                edits.push(dz_diag::Edit { file, span, text });
            }
            d = d.with_fix(
                format!(
                    "pass {quoted} as {}",
                    if names.len() == 1 { "an argument" } else { "arguments" }
                ),
                edits,
            );
        }
        self.cx.diags.push(d);
    }

    /// The `{}` and `{:spec}` placeholders of a format string literal, each with where it
    /// is in the file and its spec — `None` for a name written where a spec goes, which is
    /// reported here. `None` altogether for an unbalanced brace, also reported.
    fn format_holes(&mut self, fmt: &Expr, raw: &str) -> Option<Vec<Hole>> {
        // Offsets inside the literal map straight onto the file: the AST keeps the exact
        // source text. `\u{…}` is the one escape with a brace in it, and is stepped over.
        let base = fmt.span.start
            + match &fmt.kind {
                // `` #`…`# ``: past the hashes too.
                ExprKind::RawStr(t) => dz_lex::raw_string_body_offset(t) as u32,
                _ => 1,
            };
        let span_of = |s: usize, e: usize| Span { start: base + s as u32, end: base + e as u32 };
        let escapes = matches!(fmt.kind, ExprKind::Str(_));

        let bytes = raw.as_bytes();
        let mut holes = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' if escapes => i = escape_end(raw, i),
                b'{' if bytes.get(i + 1) == Some(&b'{') => i += 2,
                b'}' if bytes.get(i + 1) == Some(&b'}') => i += 2,
                b'{' => {
                    let Some(rel) = raw[i + 1..].find('}') else {
                        self.cx.error_help(
                            codes::BAD_FORMAT_STRING,
                            span_of(i, bytes.len()),
                            "unclosed `{` in a format string",
                            "this `{` is never closed",
                            "write `{{` for a literal brace (spec §12.9)",
                        );
                        return None;
                    };
                    let here = span_of(i, i + 2 + rel);
                    let inner = &raw[i + 1..i + 1 + rel];
                    // `None` for a name, `{x}` or `{x:5}`: reported by the caller, once for
                    // the whole string, where the arguments are known (T-0629).
                    let spec = if inner.is_empty() {
                        Some(String::new())
                    } else {
                        inner.strip_prefix(':').map(str::to_owned)
                    };
                    holes.push(Hole { span: here, spec, start: i, end: i + 2 + rel });
                    i += 2 + rel;
                }
                b'}' => {
                    self.cx.error_help(
                        codes::BAD_FORMAT_STRING,
                        span_of(i, i + 1),
                        "unmatched `}` in a format string",
                        "nothing opened this",
                        "write `}}` for a literal brace (spec §12.9)",
                    );
                    return None;
                }
                _ => i += 1,
            }
        }
        Some(holes)
    }

    /// `typeof<T>()`: `T`'s `Type` (spec §13.1). A generic struct or union written without
    /// arguments is the generic itself, which only here may be written so.
    fn typeof_call(&mut self, e: &Expr, seg: &PathSegment, args: &[Expr], span: Span) -> Checked {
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
    fn type_row_call(&mut self, e: &Expr, args: &[Expr]) -> Checked {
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
    fn type_argument_query(&mut self, name: &str, arg: &Expr) -> Option<(Ty, hir::ExprKind)> {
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
        let query = match name {
            "sizeof" => hir::TypeQuery::Size,
            "alignof" => hir::TypeQuery::Align,
            _ => hir::TypeQuery::CountedAcrossThreads,
        };
        Some((query.result(), hir::ExprKind::TypeQuery { ty, query }))
    }

    fn path_symbol(&self, p: &Path) -> Option<SymbolId> {
        self.path_head(p).map(|(sym, _)| sym)
    }

    /// The symbol a path leads to before its members, and how many segments reaching it
    /// took: one for a name in scope, two through a module alias, and one more for each
    /// C++ namespace walked through on the way (spec §15.2).
    fn path_head(&self, p: &Path) -> Option<(SymbolId, usize)> {
        // Modules first — `rl::shapes::Rectangle` through a public dependency (spec §3.2) —
        // then `Layer::Ui`, whose leading segment is a type in scope. Without the second the
        // path resolved to nothing and, because "nothing" types as `Ty::Error`, it was
        // accepted in silence rather than reported (spec §3.3).
        let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
        self.cx.res.path_item(self.cx.module, self.cx.file, &names)
    }

    fn path_expr(&mut self, p: &Path, e: &Expr, expected: Option<&Ty>) -> Checked {
        let Some(first) = p.segments.first() else {
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };

        // `T::is_trivially_copyable`, `i32::size`, `Vec3::is_copyable` — a compile-time
        // query about a type rather than a path to a value (spec §5.5).
        if p.segments.len() == 2 {
            if let Some((ty, kind)) = self.path_type_query(first, &p.segments[1].name) {
                return self.mk(e, ty, kind);
            }
        }

        // A local wins over everything for a bare name.
        if p.segments.len() == 1 {
            if let Some(l) = self.local(&first.name.name).cloned() {
                let kind = match l.slot {
                    Slot::Local(id) => {
                        if let Some(t) = self.literal_typed.get_mut(&id) {
                            t.reads.insert((e.span.start, e.span.end));
                        }
                        hir::ExprKind::Local(id)
                    }
                    // An unqualified field in a method body is `self.field` (spec §7.3).
                    Slot::SelfField { index } => match self.self_local {
                        Some(base) => {
                            let self_ty = self.self_local_ty.clone().unwrap_or(Ty::Error);
                            let base = self.hir.expr(e.span, self_ty, hir::ExprKind::Local(base));
                            hir::ExprKind::Field { base: base.id, index }
                        }
                        None => hir::ExprKind::Error,
                    },
                    Slot::Capture(k) => {
                        let cap = self.capture(k, e.span);
                        hir::ExprKind::Deref(cap)
                    }
                };
                return self.mk(e, l.ty.clone(), kind);
            }
            // A field of `self` that is not in scope bare is one its method may not see: a
            // base's private field, which the resolver let through for the checker to judge
            // (spec §4, §7.3). Without this it became an error no one reported, and the
            // build failed on it (T-0570).
            if let Some(Ty::Named { sym, .. }) = self.self_local_ty.clone() {
                let field = self
                    .cx
                    .table
                    .struct_sig(sym)
                    .and_then(|s| s.fields.iter().find(|f| f.name == first.name.name).cloned());
                if let Some(f) = field {
                    let declarer = self.cx.table.field_declarer(sym, &f.name);
                    let errors = self.cx.diags.len();
                    self.check_member_visible(
                        declarer,
                        &f.name,
                        f.vis,
                        f.span,
                        first.name.span,
                        "field",
                    );
                    if self.cx.diags.len() > errors {
                        return self.mk(e, Ty::Error, hir::ExprKind::Error);
                    }
                }
            }
            if dz_resolve::BUILTIN_FNS.contains(&first.name.name.as_str()) {
                // Only meaningful when called; `call` handles that before reaching here.
                return self.mk(e, Ty::Error, hir::ExprKind::Error);
            }
            // `cstr("x")`, `i32(3)`: a builtin type is not a function, and conversion is
            // `as` (spec §10.6). Without this the name went silently wrong, and the only
            // message left was a later one about whatever consumed the result.
            let name = first.name.name.as_str();
            if crate::builtin_type(name).is_some() {
                let help = if name == "cstr" {
                    "a string literal is a `cstr` wherever one is wanted, or write `\"…\" as cstr` \
                     (spec §5.3)"
                        .to_owned()
                } else {
                    format!("convert with `as`: `x as {name}` (spec §10.6)")
                };
                self.cx.error_help(
                    codes::NOT_CALLABLE,
                    first.name.span,
                    format!("`{name}` is a type, not a function or a value"),
                    "a type",
                    help,
                );
                return self.mk(e, Ty::Error, hir::ExprKind::Error);
            }
        }

        let Some((sym, used)) = self.path_head(p) else {
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };
        let symbol_kind = self.cx.res.symbol(sym).kind;

        // `Type::Variant`, `module::Type::Variant`, `header::ns::Type::Variant`
        let tail = &p.segments[used.min(p.segments.len())..];

        if let Some(seg) = tail.first() {
            let (ty, kind) = self.assoc_item(sym, seg, p, expected);
            return self.mk(e, ty, kind);
        }

        let (ty, kind) = match symbol_kind {
            SymbolKind::Fn => {
                match self.cx.table.get(sym).cloned() {
                    Some(ItemSig::Fn(sig)) => {
                        let seg = &p.segments[used.clamp(1, p.segments.len()) - 1];
                        let type_args = self.fn_value_type_args(&sig, seg, expected, e.span);
                        let map: HashMap<u32, Ty> = sig
                            .generics
                            .iter()
                            .map(|g| g.param.id)
                            .zip(type_args.iter().cloned())
                            .collect();
                        // Substituted as one list, so a pack's types are spliced in.
                        let params = match self.cx.table.subst(&Ty::Tuple(value_params(&sig)), &map)
                        {
                            Ty::Tuple(params) => params,
                            _ => Vec::new(),
                        };
                        (
                            Ty::Fn {
                                params,
                                ret: Rc::new(self.value_ret(
                                    self.cx.table.subst(&sig.ret, &map),
                                    sig.fallible,
                                    expected,
                                )),
                                // Its own clauses, held to the type it is stored in (§6.7).
                                kills: if sig.kills_unknown {
                                    FnKills::Unknown
                                } else {
                                    FnKills::Known {
                                        names: sig.params.iter().map(|p| p.name.clone()).collect(),
                                        results: sig.ret_ties.iter().cloned().collect(),
                                        paths: sig.kills.iter().cloned().collect(),
                                        statics: sig.statics.clone().into(),
                                        sends: sig.sends.iter().cloned().collect(),
                                        homes: sig.ret_home.iter().cloned().collect(),
                                        lends: sig.lends.iter().cloned().collect(),
                                        // For the type arguments it is named with, so a
                                        // call through it resolves `m@[List<T>]` (T-0284).
                                        keys: sig
                                            .tie_keys
                                            .iter()
                                            .map(|(s, k)| (*s, self.cx.table.subst(k, &map)))
                                            .collect(),
                                    }
                                },
                                // Where it may run, held to the type as its clauses are (§22.5).
                                main_thread: MainThread(sig.main_thread),
                                view: false,
                            },
                            hir::ExprKind::FnItem { sym, type_args },
                        )
                    }
                    _ => (Ty::Error, hir::ExprKind::Error),
                }
            }
            SymbolKind::Const => match self.cx.table.get(sym) {
                // An imported integer constant is untyped as a literal is, and its range is
                // checked against a narrow context as a literal's (spec §5.1, T-0021).
                Some(ItemSig::Const(Ty::IntLit))
                    if self.cx.table.foreign_ints.contains_key(&sym) =>
                {
                    let v = self.cx.table.foreign_ints[&sym];
                    match expected.map(|t| self.subst(t)) {
                        Some(Ty::Int(i))
                            if v < i.range(self.cx.ws.target.pointer_bits()).0
                                || v > i.range(self.cx.ws.target.pointer_bits()).1 =>
                        {
                            let (lo, hi) = i.range(self.cx.ws.target.pointer_bits());
                            let n = i.name();
                            let name = self.cx.res.symbol(sym).name.clone();
                            self.cx.error_help(
                                codes::LITERAL_OUT_OF_RANGE,
                                e.span,
                                format!("`{name}` is `{v}`, which does not fit in `{n}`"),
                                format!("outside the range of `{n}`"),
                                format!(
                                    "valid values are {lo} to {hi}; an imported constant converts \
                                     only where its value fits, as a literal does (spec §5.1)"
                                ),
                            );
                            (Ty::Error, hir::ExprKind::Const(sym))
                        }
                        _ => (Ty::IntLit, hir::ExprKind::Const(sym)),
                    }
                }
                Some(ItemSig::Const(t)) => (t.clone(), hir::ExprKind::Const(sym)),
                _ => (Ty::Error, hir::ExprKind::Error),
            },
            SymbolKind::Static => match self.cx.table.get(sym) {
                Some(ItemSig::Static(t)) => {
                    let t = t.clone();
                    self.note_static(e.span, sym, &t);
                    (t, hir::ExprKind::Static(sym))
                }
                _ => (Ty::Error, hir::ExprKind::Error),
            },
            // A bare type name in value position is only meaningful as a constructor
            // call, which `call` handles before reaching here.
            _ => (Ty::plain(sym), hir::ExprKind::Error),
        };
        self.mk(e, ty, kind)
    }

    fn assoc_item(
        &mut self,
        owner: SymbolId,
        seg: &PathSegment,
        path: &Path,
        expected: Option<&Ty>,
    ) -> (Ty, hir::ExprKind) {
        // Resolution left `Type::name` here because some trait declares `name` (D-0123).
        // Called, it was a trait's function; as a value it is nothing the type has.
        let symbol = self.cx.res.symbol(owner);
        if symbol.member(&seg.name.name).is_none()
            && !dz_resolve::TYPE_QUERIES.contains(&seg.name.name.as_str())
            && self.cx.res.some_trait_declares(&seg.name.name, self.cx.ws.layer_end(self.cx.module))
        {
            let shown = symbol.name.clone();
            self.cx.error_help(
                codes::NO_SUCH_MEMBER,
                seg.name.span,
                format!("`{shown}` has no member `{}`", seg.name.name),
                "not found",
                format!(
                    "a trait's function with no receiver is called on the type, \
                     `{shown}::{}()`, and is not a value (spec §7.6)",
                    seg.name.name
                ),
            );
            return (Ty::Error, hir::ExprKind::Error);
        }
        match self.cx.table.get(owner) {
            Some(ItemSig::Enum { variants, .. }) => {
                match variants.iter().position(|v| v.name == seg.name.name) {
                    Some(index) => (Ty::plain(owner), hir::ExprKind::EnumVariant { owner, index }),
                    // Name resolution already reported the unknown variant.
                    None => (Ty::Error, hir::ExprKind::Error),
                }
            }
            Some(ItemSig::Struct(st)) if st.consts.iter().any(|c| c.name == seg.name.name) => {
                let c = st.consts.iter().find(|c| c.name == seg.name.name).cloned();
                let Some(c) = c else { return (Ty::Error, hir::ExprKind::Error) };
                self.check_member_visible(owner, &c.name, c.vis, c.span, seg.name.span, "constant");
                (c.ty, hir::ExprKind::AssocConst { owner, name: c.name })
            }
            Some(ItemSig::Union { variants, .. }) => {
                match variants.iter().position(|v| v.name == seg.name.name) {
                    Some(index) => {
                        let carries = variants[index].carries.is_some();
                        let args = self.variant_args(path, owner, expected, None);
                        // `ButtonState::Idle` with no braces builds a carried struct from
                        // its defaults, so a field without one is as missing as in `Idle{}`.
                        let kind = if carries {
                            self.union_variant_literal(owner, &args, index, &[], seg.name.span)
                        } else {
                            hir::ExprKind::UnionVariant {
                                owner,
                                index,
                                payload: Vec::new(),
                                whole: false,
                            }
                        };
                        (Ty::Named { sym: owner, args }, kind)
                    }
                    None => (Ty::Error, hir::ExprKind::Error),
                }
            }
            Some(ItemSig::Struct(_))
                if self
                    .cx
                    .table
                    .methods_sig(owner)
                    .is_some_and(|s| s.overloads.contains_key(&seg.name.name)) =>
            {
                let at = path.segments.iter().position(|s| std::ptr::eq(s, seg)).unwrap_or(0);
                let owner_seg = at.checked_sub(1).and_then(|i| path.segments.get(i));
                self.method_value(owner, owner_seg, seg, expected)
            }
            _ => (Ty::Error, hir::ExprKind::Error),
        }
    }

    /// The result of a function or method named as a value: `!-> T` for one that may fail, so
    /// a call through it is a fallible call (spec §9). One that cannot fail has `-> T`, but
    /// named where a fallible function type is wanted it is that type, since never failing is
    /// one way to keep its promise; C gives it a function returning its value as a success
    /// (spec §8.1). A value already of a plain function type has no such conversion.
    fn value_ret(&self, ret: Ty, fallible: bool, expected: Option<&Ty>) -> Ty {
        if fallible {
            return Ty::fallible(ret);
        }
        match expected.map(|t| self.subst(t)) {
            Some(Ty::Fn { ret: want, .. })
                if matches!(*want, Ty::Fallible(_)) && !matches!(ret, Ty::Fallible(_)) =>
            {
                Ty::fallible(ret)
            }
            _ => ret,
        }
    }

    /// `Counter::add` as a value: a function whose first parameter is the receiver, `&mut
    /// Counter` for a `&mut self` method, followed by the method's own (spec §8.1, T-0261).
    /// `Pair<i32>::bump` instantiates the owner; a generic method's arguments are written,
    /// `World::remove<Health>`, or come from the function type it is given to.
    fn method_value(
        &mut self,
        owner: SymbolId,
        owner_seg: Option<&PathSegment>,
        seg: &PathSegment,
        expected: Option<&Ty>,
    ) -> (Ty, hir::ExprKind) {
        let name = seg.name.name.clone();
        let generic = !self.cx.table.type_params(owner).is_empty();
        let owner_args = match owner_seg {
            Some(s) if generic => self.cx.type_args(owner, s),
            _ => Vec::new(),
        };
        let Some((sig, _)) = self.method_by_args(owner, &owner_args, &name, &[], seg.span, None)
        else {
            return (Ty::Error, hir::ExprKind::Error);
        };
        self.check_member_visible(owner, &name, sig.vis, sig.span, seg.name.span, "method");
        // The receiver is the first parameter, by the reference the method takes it as.
        let mut value_sig = sig.clone();
        if let Some(mutable) = sig.takes_self {
            let receiver = Ty::Ref {
                mutable,
                inner: Rc::new(Ty::Named { sym: owner, args: owner_args.clone() }),
            };
            value_sig.params.insert(
                0,
                crate::ParamSig {
                    name: "self".to_owned(),
                    ty: receiver,
                    has_default: false,
                    caller_default: None,
                    c_cast: None,
                    tie: None,
                    into: None,
                    ty_span: None,
                    nonnull: false,
                    frees: false,
                    span_len: None,
                },
            );
            value_sig.takes_self = None;
        }
        let method_args = self.fn_value_type_args(&value_sig, seg, expected, seg.span);
        let map: HashMap<u32, Ty> = value_sig
            .generics
            .iter()
            .map(|g| g.param.id)
            .zip(method_args.iter().cloned())
            .collect();
        let params = match self.cx.table.subst(&Ty::Tuple(value_params(&value_sig)), &map) {
            Ty::Tuple(params) => params,
            _ => Vec::new(),
        };
        let ty = Ty::Fn {
            params,
            ret: Rc::new(self.value_ret(
                self.cx.table.subst(&value_sig.ret, &map),
                sig.fallible,
                expected,
            )),
            // Its own clauses, held to the type it is stored in, as a function's are (§6.7).
            kills: if sig.kills_unknown {
                FnKills::Unknown
            } else {
                FnKills::Known {
                    names: value_sig.params.iter().map(|p| p.name.clone()).collect(),
                    results: sig.ret_ties.iter().cloned().collect(),
                    paths: sig.kills.iter().cloned().collect(),
                    statics: sig.statics.clone().into(),
                    sends: sig.sends.iter().cloned().collect(),
                    homes: sig.ret_home.iter().cloned().collect(),
                    lends: sig.lends.iter().cloned().collect(),
                    keys: sig
                        .tie_keys
                        .iter()
                        .map(|(s, k)| (*s, self.cx.table.subst(k, &map)))
                        .collect(),
                }
            },
            main_thread: MainThread(sig.main_thread),
            view: false,
        };
        (ty, hir::ExprKind::MethodItem { owner, owner_args, name, method_args })
    }

    /// Check a struct literal and build its node. Values come back in *declaration*
    /// order, with `None` where the field's declared default applies, so no consumer has
    /// to consult the declaration to know what order to emit initialisers in.
    /// Building a value of a type with a body-less `virtual fn`: there is nothing for the
    /// vtable slot to point at, so no such value can exist (spec §7.3, 18.32).
    fn refuse_abstract(&mut self, sym: SymbolId, span: Span) {
        let Some((owner, method)) = self.cx.table.abstract_method(sym) else { return };
        let name = self.cx.res.symbol(sym).name.clone();
        let owner = self.cx.res.symbol(owner).name.clone();
        let help = if owner == name {
            format!(
                "give `{method}` a body, or build a struct that inherits from `{name}` \
                 and overrides it (spec §7.3)"
            )
        } else {
            format!(
                "`{name}` inherits `{owner}::{method}` and does not override it — add \
                 `override fn {method}(…) {{ … }}` to `{name}` (spec §7.3)"
            )
        };
        self.cx.error_help(
            codes::ABSTRACT_TYPE,
            span,
            format!("`{name}` is abstract and cannot be built"),
            format!("`{owner}::{method}` has no body"),
            help,
        );
    }

    fn struct_literal(
        &mut self,
        ty: &Ty,
        written: Option<&Path>,
        fields: &[FieldInit],
        span: Span,
    ) -> hir::ExprKind {
        // The struct the language provides is built by it: a location is `#location`'s.
        // An `Error` is `std`'s, and a literal of it is an ordinary one (T-0617).
        if let Ty::Builtin(b) = ty {
            let (name, how) = match b {
                ty::BuiltinTy::SourceLocation => {
                    ("SourceLocation", "take one with `#location` (spec §12.7)")
                }
            };
            self.cx.error_help(
                codes::BUILTIN_LITERAL,
                span,
                format!("`{name}` is provided by the language, and is not built with a literal"),
                "not a literal the language accepts",
                how.to_owned(),
            );
        }
        let Some(sym) = ty.named() else {
            for f in fields {
                self.expr(&f.value, None);
            }
            return hir::ExprKind::Error;
        };
        let Some(sig) = self.cx.table.struct_sig(sym).cloned() else {
            for f in fields {
                self.expr(&f.value, None);
            }
            return hir::ExprKind::Error;
        };
        // A literal of an instantiation checks its fields against the instantiated types:
        // `Pair<f32>{ first: 1.5 }` wants an `f32`, not the `T` the declaration wrote
        // (spec §8.4). Empty arguments leave a plain struct's fields as they are.
        let args = match ty {
            Ty::Named { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let instantiated: Vec<crate::FieldSig> = sig
            .fields
            .iter()
            .zip(self.cx.table.field_types(sym, &args, &sig.fields))
            .map(|(f, t)| crate::FieldSig { ty: t, ..f.clone() })
            .collect();
        let owner = self.cx.res.symbol(sym).name.clone();
        self.refuse_abstract(sym, span);
        // A type with a constructor is built through it, never field by field: the
        // constructor is what establishes whatever invariant the type has, and a literal
        // would step around it. A base's constructor counts, since building the derived
        // type builds the base (spec §7.2, §7.3, 18.32). An imported C or C++ struct is
        // exempt: its "constructor" is the C++ one, and a C struct's literal is how §15.2
        // says to write one.
        if !sig.is_union && self.cx.ws.module(self.cx.res.symbol(sym).module).foreign.is_none() {
            let with_ctor = self
                .cx
                .table
                .with_bases(sym)
                .into_iter()
                .find(|s| self.cx.table.struct_sig(*s).is_some_and(|x| !x.ctors.is_empty()));
            if let Some(c) = with_ctor {
                let cname = self.cx.res.symbol(c).name.clone();
                let help = if c == sym {
                    format!("call it: `{owner}(…)` (spec §7.2)")
                } else {
                    format!(
                        "`{owner}` inherits from `{cname}`, which has one, so a `{owner}` \
                         is built through a constructor of its own — give `{owner}` one, \
                         written `{owner}(…) : {cname}(…) {{ … }}` (spec §7.3)"
                    )
                };
                self.cx.error_help(
                    codes::MISSING_BASE_INIT,
                    span,
                    format!("`{owner}` has a constructor, so it is not built with a literal"),
                    format!("`{cname}` declares a constructor"),
                    help,
                );
            }
        }
        // A C++ class only a constructor makes is no aggregate, or holds a member C++ builds
        // by running code: a literal would write its fields and leave out a vtable, so a
        // virtual call on it would crash, or step around what a constructor does (spec
        // §15.2, T-0367, T-0375).
        if sig.ctor_only {
            // Named as the literal wrote it, `pr::Poly` through a namespace the recipe
            // opens, which is what the constructor's call is written with too.
            let name = match written {
                Some(p) => {
                    p.segments.iter().map(|s| s.name.name.as_str()).collect::<Vec<_>>().join("::")
                }
                None => crate::type_name_in_file(self.cx.res, self.cx.file, ty),
            };
            let why = "a C++ class with virtual functions, a `virtual` base, a constructor of \
                       its own, a reference, private or protected member, or a member or base \
                       that is such a class or has no default constructor, is made only by \
                       running a constructor";
            let help = if sig.ctors.is_empty() {
                format!(
                    "{why}, and this one has none Dazzle can call: write a C++ function that \
                     makes one, in a file the recipe's `sources` build, and import it \
                     (spec §15.2, §15.6)"
                )
            } else {
                // `Poly()` where that is all there is, and `ImVec2(…)` where the fields the
                // literal meant to set are the arguments of one.
                let args = if sig.ctors.iter().all(|c| c.params.is_empty()) { "" } else { "…" };
                format!("{why}; call one: `{name}({args})` (spec §15.2)")
            };
            self.cx.error_help(
                codes::CPP_CLASS_LITERAL,
                span,
                format!("`{name}` is built by a C++ constructor, not with a literal"),
                "a literal skips its constructor",
                help,
            );
        }
        // An imported C union's members are one piece of memory, so writing two of them
        // writes the same bytes twice and only the last survives (spec §15.2, §18.41).
        if sig.is_union && fields.len() > 1 {
            self.cx.error_help(
                codes::UNION_LITERAL,
                span,
                format!("`{owner}` is a C union, so this sets {} of its members", fields.len()),
                "they are the same memory",
                "set the one you mean; the others are whatever those bytes then hold \
                 (spec §15.2)",
            );
        }
        let values = self.field_values(&instantiated, Some(sym), &owner, fields, span);
        for f in fields {
            let Some(name) = &f.name else { continue };
            let field = instantiated.iter().find(|x| x.name == name.name && x.bit_width > 0);
            if let Some(field) = field.cloned() {
                self.check_bitfield_constant(&field, &f.value);
            }
        }
        hir::ExprKind::StructLit { ty: sym, fields: values }
    }

    /// Check a brace-initialiser against a declared field list, returning one slot per
    /// field in **declaration** order with `None` where the declared default applies.
    ///
    /// Shared by struct literals and union-variant literals, which differ only in where
    /// the field list comes from (spec §7.3, §7.5).
    fn field_values(
        &mut self,
        decl: &[crate::FieldSig],
        vis_owner: Option<SymbolId>,
        owner: &str,
        fields: &[FieldInit],
        span: Span,
    ) -> Vec<Option<hir::ExprId>> {
        let decl = decl.to_vec();
        let mut values: Vec<Option<hir::ExprId>> = vec![None; decl.len()];

        let positional = fields.iter().all(|f| f.name.is_none()) && !fields.is_empty();
        if positional {
            // `Vec3{1, 2, 3}` is allowed only when every field is listed (spec §7.3).
            if fields.len() != decl.len() {
                let (want, got) = (decl.len(), fields.len());
                self.cx.error_help(
                    codes::MISSING_FIELD,
                    span,
                    format!("`{owner}` has {want} fields, found {got}"),
                    "wrong number of values",
                    "positional initialisation requires every field; use `name: value` \
                     otherwise (spec §7.3)",
                );
            }
            for (i, (f, d)) in fields.iter().zip(&decl).enumerate() {
                let want = self.subst(&d.ty);
                let c = self.expr(&f.value, Some(&want));
                self.expect(&want, &c.ty, f.value.span);
                self.own_store(&want, &f.value, c.id);
                values[i] = Some(c.id);
            }
            return values;
        }

        let mut seen: Vec<&str> = Vec::new();
        for f in fields {
            let Some(name) = &f.name else {
                self.expr(&f.value, None);
                continue;
            };
            let found = decl.iter().position(|x| x.name == name.name);
            let Some(field) = found.map(|i| &decl[i]) else {
                let names: Vec<String> = decl.iter().map(|x| x.name.clone()).collect();
                let suggestion = dz_resolve::closest(&name.name, names.iter().map(String::as_str));
                let mut d = dz_diag::Diagnostic::error(
                    codes::NO_SUCH_FIELD,
                    format!("`{owner}` has no field `{}`", name.name),
                )
                .at(self.cx.file, name.span, "unknown field");
                if let Some(s) = suggestion {
                    d = d.did_you_mean(&s);
                }
                self.cx.diags.push(d);
                self.expr(&f.value, None);
                continue;
            };
            if seen.contains(&name.name.as_str()) {
                self.cx.error(
                    codes::DUPLICATE_FIELD,
                    name.span,
                    format!("field `{}` is initialised twice", name.name),
                    "duplicate initialiser",
                );
            }
            seen.push(&name.name);
            let (decl_name, decl_vis, decl_span, decl_ty) =
                (field.name.clone(), field.vis, field.span, field.ty.clone());
            if let Some(sym) = vis_owner {
                let sym = self.cx.table.field_declarer(sym, &decl_name);
                self.check_member_visible(sym, &decl_name, decl_vis, decl_span, name.span, "field");
            }
            let want = self.subst(&decl_ty);
            let c = self.expr(&f.value, Some(&want));
            self.expect(&want, &c.ty, f.value.span);
            self.own_store(&want, &f.value, c.id);
            if let Some(i) = found {
                values[i] = Some(c.id);
            }
        }

        // Anything omitted must have a default: its declared one, or its type's where the
        // literal is written, as `let x: T` asks of a type (spec §6.2, §7.3, D-0132). A
        // reference has none, nor a type whose only constructors take arguments.
        let omitted: Vec<crate::FieldSig> = decl
            .iter()
            .filter(|d| !d.has_default && !seen.contains(&d.name.as_str()))
            .cloned()
            .collect();
        let missing: Vec<String> = omitted
            .iter()
            .filter(|d| {
                let ty = self.subst(&d.ty);
                ty.is_wildcard()
                    || self.cx.table.holds_reference(&ty)
                    || matches!(ty, Ty::Ref { .. })
                    || self
                        .cx
                        .table
                        .missing_default(self.cx.res, &ty, self.cx.module, self.self_ty)
                        .is_some()
            })
            .map(|d| format!("`{}`", d.name))
            .collect();
        if !missing.is_empty() {
            let list = missing.join(", ");
            self.cx.error_help(
                codes::MISSING_FIELD,
                span,
                format!(
                    "missing {} in `{owner}`",
                    if missing.len() == 1 { "field" } else { "fields" }
                ),
                format!("{list} not initialised"),
                "a field may be left out when it has a default: its own `= …`, or its \
                 type's, which a reference and a type whose constructors all take \
                 arguments do not have (spec §6.2)",
            );
        }
        values
    }

    /// `Shape::Circle{ radius: 2 }` — a union variant's payload, which is a field list of
    /// the variant's own rather than of any struct (spec §7.5).
    fn union_variant_literal(
        &mut self,
        owner: SymbolId,
        args: &[Ty],
        index: usize,
        fields: &[FieldInit],
        span: Span,
    ) -> hir::ExprKind {
        let variant = match self.cx.table.get(owner) {
            Some(ItemSig::Union { variants, .. }) => variants.get(index).cloned(),
            _ => None,
        };
        let Some(variant) = variant else { return hir::ExprKind::Error };
        // A variant carrying a struct is built as that struct is: its fields, its defaults,
        // its visibility, and none of it when it has a constructor (spec §7.5, 18.45).
        if let Some(carried) = variant.carries {
            return match self.struct_literal(&Ty::plain(carried), None, fields, span) {
                hir::ExprKind::StructLit { fields: payload, .. } => {
                    hir::ExprKind::UnionVariant { owner, index, payload, whole: false }
                }
                _ => hir::ExprKind::Error,
            };
        }
        let name = format!("{}::{}", self.cx.res.symbol(owner).name, variant.name);
        // A `Maybe<i32>::Some{ value: 4 }` checks `value` against `i32`, not `T` (spec §8.4).
        let instantiated: Vec<crate::FieldSig> = variant
            .fields
            .iter()
            .zip(self.cx.table.field_types(owner, args, &variant.fields))
            .map(|(f, t)| crate::FieldSig { ty: t, ..f.clone() })
            .collect();
        // Visibility is the union's, not a per-field thing: a variant's fields are as
        // public as the variant is, so nothing is checked per field here.
        let payload = self.field_values(&instantiated, None, &name, fields, span);
        hir::ExprKind::UnionVariant { owner, index, payload, whole: false }
    }

    /// The type arguments a variant path gives its union: `Maybe<i32>::Some` says them,
    /// `let m: Maybe<i32> = Maybe::Nothing` takes them from what is expected, and inside
    /// `Maybe<T>`'s own body a bare `Maybe` is `Maybe<T>`. Failing those, the payload says
    /// them, as a generic call's arguments do: `Choice::One{ value: 4 }` is a `Choice<i32>`
    /// (spec §8.1). A variant with nothing to infer from is DZ0534.
    fn variant_args(
        &mut self,
        p: &Path,
        owner: SymbolId,
        expected: Option<&Ty>,
        payload: Option<(usize, &[FieldInit])>,
    ) -> Vec<Ty> {
        let params: Vec<u32> =
            self.cx.table.type_params(owner).iter().map(|d| d.param.id).collect();
        if params.is_empty() || p.segments.len() < 2 {
            return Vec::new();
        }
        let seg = &p.segments[p.segments.len() - 2];
        if seg.generics.is_empty() {
            if let Some(Ty::Named { sym, args }) = expected.map(|t| self.subst(t)) {
                if sym == owner && !args.is_empty() && !args.iter().any(Ty::has_params) {
                    return args;
                }
            }
            if let Some(args) = self.infer_variant_args(owner, &params, payload) {
                return args;
            }
        }
        self.cx.type_args(owner, seg)
    }

    /// Solve a generic union's parameters from a variant literal's field values.
    fn infer_variant_args(
        &mut self,
        owner: SymbolId,
        params: &[u32],
        payload: Option<(usize, &[FieldInit])>,
    ) -> Option<Vec<Ty>> {
        let (index, fields) = payload?;
        let variant = match self.cx.table.get(owner) {
            Some(ItemSig::Union { variants, .. }) => variants.get(index)?.clone(),
            _ => return None,
        };
        let mut map = HashMap::new();
        for (i, f) in fields.iter().enumerate() {
            let decl = match &f.name {
                Some(n) => variant.fields.iter().find(|d| d.name == n.name),
                None => variant.fields.get(i),
            };
            let Some(decl) = decl else { continue };
            let actual = self.expr_quiet(&f.value);
            unify(&decl.ty, &actual.defaulted(), &mut map);
        }
        params.iter().map(|id| map.get(id).cloned()).collect()
    }

    /// If `p` names a union variant, the union and the variant's position.
    fn union_variant_path(&self, p: &Path) -> Option<(SymbolId, usize)> {
        if p.segments.len() < 2 {
            return None;
        }
        let sym = self.path_symbol(p)?;
        let ItemSig::Union { variants, .. } = self.cx.table.get(sym)? else {
            return None;
        };
        let last = &p.segments.last()?.name.name;
        let index = variants.iter().position(|v| v.name == *last)?;
        Some((sym, index))
    }

    /// `[1, 2, 3]` (spec §5.3).
    ///
    /// The element type comes from the annotation when there is one — including from a
    /// slice annotation, since a literal may be *passed* where a slice is wanted — so
    /// `[4]f32 = [1, 2, 3, 4]` gives four `f32`s rather than four `i32`s that would then
    /// need a conversion Dazzle does not have (§5.1). With no annotation the elements must
    /// agree with each other and an untyped one defaults as §2.5 says.
    fn array_literal(&mut self, elems: &[Expr], e: &Expr, expected: Option<&Ty>) -> Checked {
        let want = expected.map(|t| self.subst(t));
        let want_elem = match &want {
            Some(Ty::Array { elem, .. } | Ty::Slice { elem, .. }) => Some((**elem).clone()),
            _ => None,
        };
        let want_len = match &want {
            Some(Ty::Array { len, .. }) => Some(*len),
            _ => None,
        };

        let mut ids = Vec::new();
        let mut found: Option<Ty> = None;
        for x in elems {
            let c = self.expr(x, want_elem.as_ref());
            match &want_elem {
                Some(w) => self.expect(w, &c.ty, x.span),
                // No annotation: the first element sets the type and the rest must join
                // with it. One diagnostic per disagreeing element, at that element.
                None => {
                    found = match found {
                        None => Some(c.ty.clone()),
                        Some(prev) => match join(&prev, &c.ty) {
                            Some(j) => Some(j),
                            None => {
                                // Shown defaulted: an unannotated `[1, "two"]` is settling
                                // on `i32`, and `{integer}` would name a thing the user
                                // cannot write (spec §2.5).
                                let (a, b) = (
                                    self.cx.name_of(&prev.defaulted()),
                                    self.cx.name_of(&c.ty.defaulted()),
                                );
                                self.cx.error_help(
                                    codes::TYPE_MISMATCH,
                                    x.span,
                                    format!("this array's elements disagree: `{a}` and `{b}`"),
                                    format!("expected `{a}`, found `{b}`"),
                                    "every element of an array has the same type; annotate \
                                     the binding to say which (spec §5.3)",
                                );
                                Some(Ty::Error)
                            }
                        },
                    }
                }
            }
            ids.push(c.id);
        }

        let elem = want_elem.or(found).map(|t| t.defaulted()).unwrap_or_else(|| {
            // `[]` with nothing to read an element type from.
            self.cx.error_help(
                codes::NO_CONTEXT_FOR_LITERAL,
                e.span,
                "cannot infer the element type of an empty array",
                "no expected type here",
                "annotate the binding, e.g. `let a: [0]i32 = []` (spec §5.3)",
            );
            Ty::Error
        });

        // The length is exactly what is written (spec §5.3). On a mismatch the *expected*
        // length is reported back, so the outer check does not restate the same mistake.
        let len = match want_len {
            Some(n) if n != elems.len() as u64 => {
                let shown = self.cx.name_of(want.as_ref().expect("want_len implies want"));
                let got = elems.len();
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    e.span,
                    format!("expected `{shown}`, found {got} {}", plural(got, "element")),
                    format!("this array has {got} {}", plural(got, "element")),
                    "an array literal lists exactly as many elements as its type has; \
                     `let mut a: [N]T` gives a zeroed one instead (spec §5.3, §6.2)",
                );
                n
            }
            _ => elems.len() as u64,
        };

        // With no annotation, a literal element takes the type the others settled on:
        // `[x.cos(), -1.0]` with `x: f32` is two `f32`s, not an `f32` and an `f64` (T-0739).
        for &id in &ids {
            self.settle_literal_arm(id, &elem, "elements");
        }

        let ty = Ty::Array { len, elem: Rc::new(elem) };
        self.mk(e, ty, hir::ExprKind::ArrayLit(ids))
    }

    /// An array that is not a place cannot be *stored* as a slice (spec §5.3).
    ///
    /// The slice would point at a temporary that is gone by the end of the statement. Keyed
    /// on placehood rather than on the syntax, so it also catches an array coming out of an
    /// `if` or a call, and still allows slicing a local or a field — those outlive the
    /// binding. Storing sites call this; an argument does not, because a temporary passed to
    /// a call outlives the call.
    fn reject_temporary_slice(&mut self, target: &Ty, value: &Expr, value_ty: &Ty) {
        let (Ty::Slice { .. }, Ty::Array { .. }) = (&self.subst(target), &self.subst(value_ty))
        else {
            return;
        };
        // `&a` and `&mut a` are the array `a` as a slice, as `a` is (T-0582): whether it is a
        // place is asked of `a`, so `&[1, 2]` stays refused.
        let array = match &value.kind {
            ExprKind::Ref { expr, .. } => expr.as_ref(),
            _ => value,
        };
        // A name is never a temporary the checker can see: a constant declared in a type or
        // named through its module, `Tab::ROWS`, is one object where it is built from
        // constants, and the ownership checks end any other with its block (T-0769).
        if matches!(array.kind, ExprKind::Path(_)) || self.place_mutability(array).is_some() {
            return;
        }
        let shown = self.cx.name_of(target);
        self.cx.error_help(
            codes::NOT_MUTABLE,
            value.span,
            format!("cannot store a temporary array as `{shown}`"),
            "this array does not outlive the statement",
            "a slice is a view, so it would point at storage that is already gone — bind \
             the array first, then take a slice of the binding (spec §5.3)",
        );
    }

    fn dot_infer(
        &mut self,
        want: &Ty,
        name: &Ident,
        init: Option<&[FieldInit]>,
        span: Span,
    ) -> hir::ExprKind {
        let Some(sym) = want.named() else {
            // `.Variant` takes its variant from an enum or a union; an expected type that is
            // neither leaves nothing to infer from. Saying nothing here let the mistake
            // through in silence — `.NotAThing` where a `u32` was wanted checked clean.
            if !want.is_wildcard() {
                let shown = self.cx.name_of(want);
                self.cx.error_help(
                    codes::NO_SUCH_FIELD,
                    name.span,
                    format!("`{shown}` has no variants"),
                    format!("`.{}` needs an enum or a union", name.name),
                    format!(
                        "what is wanted here is a `{shown}`; write the value itself, or name \
                         the type it belongs to: `SomeEnum::{}` (spec §7.4)",
                        name.name
                    ),
                );
            }
            return hir::ExprKind::Error;
        };
        let is_enum = matches!(self.cx.table.get(sym), Some(ItemSig::Enum { .. }));
        let found = match self.cx.table.get(sym) {
            Some(ItemSig::Enum { variants, .. }) | Some(ItemSig::Union { variants, .. }) => {
                variants.iter().position(|v| v.name == name.name)
            }
            _ => None,
        };
        if found.is_none() {
            let owner = self.cx.res.symbol(sym).name.clone();
            // A struct's `.NAME` is one of its constants (D-0175).
            let (names, what): (Vec<String>, _) = match self.cx.table.get(sym) {
                Some(ItemSig::Enum { variants, .. }) | Some(ItemSig::Union { variants, .. }) => {
                    (variants.iter().map(|v| v.name.clone()).collect(), "variant")
                }
                Some(ItemSig::Struct(st)) => {
                    (st.consts.iter().map(|c| c.name.clone()).collect(), "constant")
                }
                _ => (Vec::new(), "variant"),
            };
            let suggestion = dz_resolve::closest(&name.name, names.iter().map(String::as_str));
            let mut d = dz_diag::Diagnostic::error(
                codes::NO_SUCH_FIELD,
                format!("`{owner}` has no {what} `{}`", name.name),
            )
            .at(self.cx.file, name.span, format!("unknown {what}"));
            if let Some(s) = suggestion {
                d = d.did_you_mean(&s);
            }
            self.cx.diags.push(d);
        }
        // A variant with a payload is written `.Circle{ radius: 1 }`; the payload is the
        // variant's own field list, which the union's signature carries (spec §7.5).
        match found {
            Some(index) if is_enum => {
                for f in init.unwrap_or(&[]) {
                    self.expr(&f.value, None);
                }
                hir::ExprKind::EnumVariant { owner: sym, index }
            }
            Some(index) => {
                let args = match want {
                    Ty::Named { args, .. } => args.clone(),
                    _ => Vec::new(),
                };
                self.union_variant_literal(sym, &args, index, init.unwrap_or(&[]), span)
            }
            None => {
                for f in init.unwrap_or(&[]) {
                    self.expr(&f.value, None);
                }
                hir::ExprKind::Error
            }
        }
    }

    /// `.NAME` as a constant of the struct wanted, `Color::MAROON` where a `Color` is wanted
    /// (D-0175). `None` where the type has no constant by that name, which leaves `.NAME` to
    /// be a variant, or the error that it is neither.
    fn dot_const(&mut self, want: &Ty, name: &Ident, span: Span) -> Option<Checked> {
        let sym = want.named()?;
        let Some(ItemSig::Struct(st)) = self.cx.table.get(sym) else { return None };
        let c = st.consts.iter().find(|c| c.name == name.name).cloned()?;
        self.check_member_visible(sym, &c.name, c.vis, c.span, name.span, "constant");
        let kind = hir::ExprKind::AssocConst { owner: sym, name: c.name };
        Some(self.hir.expr(span, c.ty, kind))
    }

    /// `.{…}`: a struct literal whose type is the one wanted (D-0175), as `.Variant` is a
    /// variant of the enum wanted. Where nothing is wanted it is `DZ0521`, as `let s =
    /// .Selected` is.
    fn dot_literal(&mut self, fields: &[FieldInit], e: &Expr, expected: Option<&Ty>) -> Checked {
        let want = match expected.map(|t| self.subst(t)) {
            Some(Ty::Optional(inner)) => Some((*inner).clone()),
            other => other,
        };
        let struct_wanted = want
            .as_ref()
            .and_then(|t| t.named())
            .is_some_and(|sym| self.cx.table.struct_sig(sym).is_some());
        if let Some(flags) = want.as_ref().filter(|t| self.cx.table.is_flags_enum(t)) {
            return self.flags_literal(flags, fields, e);
        }
        match want {
            Some(want) if struct_wanted => {
                let kind = self.struct_literal(&want, None, fields, e.span);
                self.mk(e, want, kind)
            }
            Some(want) if want.is_wildcard() => {
                for f in fields {
                    self.expr(&f.value, None);
                }
                self.mk(e, Ty::Error, hir::ExprKind::Error)
            }
            Some(want) => {
                let shown = self.cx.name_of(&want);
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    e.span,
                    format!("`.{{…}}` builds a struct, but `{shown}` is wanted here"),
                    "not a struct",
                    format!(
                        "`.{{…}}` is a literal of the struct wanted where it is written; for a \
                         `{shown}`, write the value itself (spec §7.3)"
                    ),
                );
                for f in fields {
                    self.expr(&f.value, None);
                }
                self.mk(e, Ty::Error, hir::ExprKind::Error)
            }
            None => {
                self.cx.error_help(
                    codes::NO_CONTEXT_FOR_LITERAL,
                    e.span,
                    "cannot infer the type of `.{…}`",
                    "no expected type here",
                    "name the type, `Vec2{ x: 1, y: 2 }`, or annotate the binding, `let v: \
                     Vec2 = .{ x: 1, y: 2 }` (spec §7.3)",
                );
                for f in fields {
                    self.expr(&f.value, None);
                }
                self.mk(e, Ty::Error, hir::ExprKind::Error)
            }
        }
    }

    /// `.{ .A, .B }` where a `#[flags]` enum is wanted: every member's bits together, `.{}`
    /// none of them (D-0175). Written as the members cast to the backing type, combined with
    /// `|` and cast back, which is all C needs: the enum is its backing integer there.
    fn flags_literal(&mut self, flags: &Ty, fields: &[FieldInit], e: &Expr) -> Checked {
        let backing = match flags.named().and_then(|s| self.cx.table.get(s)) {
            Some(ItemSig::Enum { backing, .. }) => Ty::Int(*backing),
            _ => Ty::Int(IntTy::I32),
        };
        let mut bits: Option<hir::ExprId> = None;
        for f in fields {
            if let Some(name) = &f.name {
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    name.span,
                    format!("`{}:` names a field, and a set of flags has none", name.name),
                    "not a field",
                    "a set of flags lists its members, `.{ .A, .B }` (spec §7.4)",
                );
            }
            let member = self.expr(&f.value, Some(flags));
            self.expect(flags, &member.ty, f.value.span);
            let cast = hir::ExprKind::Cast { operand: member.id, explicit: false };
            let member = self.hir.expr(f.value.span, backing.clone(), cast).id;
            bits = Some(match bits {
                None => member,
                Some(lhs) => {
                    let or = hir::ExprKind::Binary { op: BinaryOp::BitOr, lhs, rhs: member };
                    self.hir.expr(f.span, backing.clone(), or).id
                }
            });
        }
        let bits = bits.unwrap_or_else(|| self.hir.expr(e.span, backing, hir::ExprKind::Int(0)).id);
        self.mk(e, flags.clone(), hir::ExprKind::Cast { operand: bits, explicit: false })
    }

    fn switch(&mut self, s: &SwitchExpr, e: &Expr, expected: Option<&Ty>) -> Checked {
        let wanted = self.value_wanted(expected);
        if wanted {
            self.pending_nones.push(Vec::new());
        }
        let subject = self.expr(&s.subject, None);
        let peeled = subject.ty.peeled().clone();
        // A combination of flags matches no arm (D-0175).
        if self.cx.table.is_flags_enum(&peeled) {
            let n = self.cx.name_of(&peeled);
            self.cx.error_help(
                codes::SWITCH_OVER_FLAGS,
                s.subject.span,
                format!("`{n}` is a set of flags, which `switch` cannot match"),
                "may be several flags at once",
                "a `#[flags]` enum's value is any combination of its flags, which no arm \
                 names: test each with `has`, `if f.has(.A) { … }`, or compare the whole value \
                 with `==` (spec §7.4)",
            );
        }
        let sym = peeled.named();

        // An enum or union is matched by variant. Anything else that `==` is exact on — an
        // integer, a `char`, a `bool`, a `str` — is matched against constants (spec §10.3).
        let mut scalar: Option<Ty> = None;
        let variants: Vec<crate::VariantSig> = match sym.and_then(|id| self.cx.table.get(id)) {
            Some(ItemSig::Enum { variants, .. }) | Some(ItemSig::Union { variants, .. }) => {
                variants.clone()
            }
            _ => {
                match peeled.defaulted() {
                    t @ (Ty::Int(_) | Ty::Char | Ty::Bool | Ty::Str) => scalar = Some(t),
                    _ if peeled.is_wildcard() => {}
                    _ => {
                        let n = self.cx.name_of(&peeled);
                        let help = if matches!(peeled, Ty::Float(_) | Ty::FloatLit) {
                            "a float is never matched exactly; compare it with `<` and `>` \
                             in an `if` instead (spec §10.3)"
                        } else {
                            "`switch` matches the variants of an enum or a tagged union, or \
                             an integer, `char`, `bool` or `str` against constants (spec §10.3)"
                        };
                        self.cx.error_help(
                            codes::TYPE_MISMATCH,
                            s.subject.span,
                            format!("cannot switch on `{n}`"),
                            "not something `switch` can match",
                            help,
                        );
                    }
                }
                Vec::new()
            }
        };
        let is_union =
            matches!(sym.and_then(|id| self.cx.table.get(id)), Some(ItemSig::Union { .. }));

        let mut covered: Vec<String> = Vec::new();
        // Constant labels already seen, by value, for DZ0548.
        let mut seen: Vec<String> = Vec::new();
        let mut result: Option<Ty> = None;
        let mut hir_arms: Vec<hir::Arm> = Vec::new();

        for arm in &s.arms {
            self.push();
            let mut indices = Vec::new();
            let mut values = Vec::new();
            let mut binding = None;
            for pat in &arm.patterns {
                if let Some(ty) = &scalar {
                    if let Some(v) = self.case_value(pat, ty, &mut seen) {
                        values.push(v);
                    }
                    continue;
                }
                let pat = match pat {
                    CasePat::Variant(v) => v,
                    CasePat::Value(value) => {
                        // `case Idle` split over lines lands here as a one-name path.
                        if let ExprKind::Path(p) = &value.kind {
                            if p.segments.len() == 1 && !variants.is_empty() {
                                let name = &p.segments[0].name;
                                if let Some(i) = variants.iter().position(|v| v.name == name.name) {
                                    self.note_duplicate_variant(
                                        &covered,
                                        &variants[i].name,
                                        name.span,
                                    );
                                    covered.push(variants[i].name.clone());
                                    indices.push(i);
                                    continue;
                                }
                            }
                        }
                        if !variants.is_empty() {
                            let owner = sym
                                .map(|id| self.cx.res.symbol(id).name.clone())
                                .unwrap_or_default();
                            self.cx.error_help(
                                codes::BAD_CASE_LABEL,
                                value.span,
                                format!("a `case` on `{owner}` names a variant"),
                                "not a variant name",
                                "an enum or union is matched by variant: `case Idle`, \
                                 `case Walking(w)` (spec §10.3)",
                            );
                        }
                        continue;
                    }
                };
                let known = variants.iter().find(|v| v.name == pat.name.name).cloned();
                if let Some(v) = &known {
                    self.note_duplicate_variant(&covered, &v.name, pat.name.span);
                }
                match &known {
                    Some(v) => {
                        covered.push(v.name.clone());
                        if let Some(i) = variants.iter().position(|x| x.name == v.name) {
                            indices.push(i);
                        }
                        if let Some(b) = &pat.binding {
                            // The payload's type is the variant's field list, not the
                            // union — without that, `c.radius` had nothing to resolve
                            // against. `c` copies it, `&c` and `&mut c` refer to it, as a
                            // `for` binding does (spec §10.3, §10.4).
                            let index = variants.iter().position(|x| x.name == v.name);
                            let args = match &peeled {
                                Ty::Named { args, .. } => args.clone(),
                                _ => Vec::new(),
                            };
                            // A variant carrying a struct binds that struct, methods and all
                            // (spec §7.5, 18.45).
                            let payload = match (is_union, sym, index) {
                                (true, Some(_), Some(i)) if variants[i].carries.is_some() => {
                                    variants[i].carries.map_or(Ty::Error, Ty::plain)
                                }
                                (true, Some(owner), Some(i)) => Ty::Variant(owner, i, args),
                                _ => Ty::Error,
                            };
                            let ty = self.case_binding_type(pat, payload, &s.subject, &subject.ty);
                            binding =
                                Some(self.bind(&b.name, ty, false, LocalKind::Binding, b.span));
                        }
                    }
                    None => {
                        if !variants.is_empty() {
                            let owner = sym
                                .map(|id| self.cx.res.symbol(id).name.clone())
                                .unwrap_or_default();
                            let names: Vec<String> =
                                variants.iter().map(|v| v.name.clone()).collect();
                            let suggestion = dz_resolve::closest(
                                &pat.name.name,
                                names.iter().map(String::as_str),
                            );
                            let mut d = dz_diag::Diagnostic::error(
                                codes::NO_SUCH_FIELD,
                                format!("`{owner}` has no variant `{}`", pat.name.name),
                            )
                            .at(
                                self.cx.file,
                                pat.name.span,
                                "unknown variant",
                            );
                            if let Some(x) = suggestion {
                                d = d.did_you_mean(&x);
                            }
                            self.cx.diags.push(d);
                        }
                        if let Some(b) = &pat.binding {
                            binding = Some(self.bind(
                                &b.name,
                                Ty::Error,
                                true,
                                LocalKind::Binding,
                                b.span,
                            ));
                        }
                    }
                }
            }
            let body = self.block_valued(&arm.body, expected, wanted);
            result = Some(match result {
                Some(prev) => self.join_arms(&prev, &body.ty, arm.body.span, "switch", wanted),
                None => body.ty.clone(),
            });
            hir_arms.push(hir::Arm {
                span: arm.span,
                variants: indices,
                values,
                binding,
                body: body.id,
            });
            self.pop();
        }

        let mut default = None;
        if let Some(d) = &s.default {
            let c = self.block_valued(d, expected, wanted);
            default = Some(c.id);
            result = Some(match result {
                Some(prev) => self.join_arms(&prev, &c.ty, d.span, "switch", wanted),
                None => c.ty,
            });
        } else if !variants.is_empty() {
            let uncovered: Vec<&_> =
                variants.iter().filter(|v| !covered.contains(&v.name)).collect();
            if !uncovered.is_empty() {
                let owner = sym.map(|id| self.cx.res.symbol(id).name.clone()).unwrap_or_default();
                let list = uncovered
                    .iter()
                    .map(|v| format!("`{}`", v.name))
                    .collect::<Vec<_>>()
                    .join(", ");
                // The arms this wants are already known exactly, so the diagnostic carries
                // them as an edit and not only as a sentence (spec §17.4). A variant that
                // carries a payload needs a binding, and `_` is the one that says the arm
                // does not use it yet — a named binding would come with an unused-variable
                // warning the moment the fix was applied.
                let arms: Vec<String> = uncovered
                    .iter()
                    // A variant has a payload either by naming a struct (`carries`) or by
                    // declaring fields of its own; an enum's variants and a union's empty
                    // ones have neither, and take no binding (spec §7.5, 18.45).
                    .map(|v| {
                        if v.carries.is_some() || !v.fields.is_empty() {
                            format!("case {}(_) {{}}", v.name)
                        } else {
                            format!("case {} {{}}", v.name)
                        }
                    })
                    .collect();
                let fix = self.cx.insert_inside_braces(s.span, &arms);
                let mut d = Diagnostic::error(
                    codes::NON_EXHAUSTIVE_SWITCH,
                    format!("`switch` on `{owner}` is not exhaustive"),
                )
                .at(self.cx.file, s.span, format!("{list} not covered"))
                .with_help("add the missing arms, or a `default` arm (spec §10.3)");
                if let Some(edit) = fix {
                    let what = if arms.len() == 1 { "arm" } else { "arms" };
                    d = d.with_fix(format!("add the missing {what}"), vec![edit]);
                }
                self.cx.diags.push(d);
            }
        }

        let ty = result.unwrap_or(Ty::Void);
        for body in hir_arms.iter().map(|a| a.body).chain(default) {
            self.settle_literal_block(body, &ty, "arms");
        }
        let kind = hir::ExprKind::Switch { subject: subject.id, arms: hir_arms, default };
        let c = self.mk(e, ty, kind);
        self.settle_pending_nones(wanted, c, e.span)
    }

    /// Give the `none` arms of the `if` or `switch` just built the type its arms joined to
    /// (spec §9.1, 18.53). When they are all `none`, the enclosing arm may still decide, so
    /// they wait there; with nothing enclosing, the function's `T?` return type decides, as
    /// it always has for `none`, and otherwise there is nothing to go by.
    fn settle_pending_nones(&mut self, wanted: bool, c: Checked, span: Span) -> Checked {
        if !wanted {
            return c;
        }
        let Some(scope) = self.pending_nones.pop() else { return c };
        if scope.is_empty() {
            return c;
        }
        if !ty::is_pending_none(&c.ty) && (matches!(c.ty, Ty::Optional(_)) || c.ty.is_error()) {
            for (id, _) in scope {
                self.hir.set_expr_type(id, c.ty.clone());
            }
            return c;
        }
        if ty::is_pending_none(&c.ty) {
            if let Some(outer) = self.pending_nones.last_mut() {
                outer.extend(scope);
                outer.push((c.id, span));
                return c;
            }
        }
        let fallback = match &self.ret {
            Ty::Optional(inner) => Ty::Optional(inner.clone()),
            _ => Ty::Error,
        };
        for (id, at) in scope {
            // A block waiting only because its value is a `none` is not a second mistake.
            if fallback.is_error() && matches!(self.hir.kind(id), hir::ExprKind::NoneOpt) {
                self.cx.error_help(
                    codes::NO_CONTEXT_FOR_LITERAL,
                    at,
                    "`none` needs an optional type here",
                    "nothing here expects a `T?`",
                    "`none` is the empty case of `T?`; give the binding a type, `let x: i32? = …`, \
                     or make another arm a value (spec §9.1)",
                );
            }
            self.hir.set_expr_type(id, fallback.clone());
        }
        if ty::is_pending_none(&c.ty) {
            self.hir.set_expr_type(c.id, fallback.clone());
            return Checked { ty: fallback, id: c.id };
        }
        c
    }

    /// The `Nullable` implementation of `t`, when it is a handle — a struct that `null`,
    /// `== null`, `or` and `if let` treat as a pointer (spec §14.5, 18.62).
    fn nullable(&self, t: &Ty, span: Span) -> Option<TraitRef> {
        if !matches!(t, Ty::Named { .. }) {
            return None;
        }
        let trait_sym = self.cx.prelude_trait("Nullable")?;
        let r = TraitRef { trait_sym, args: Vec::new(), span };
        self.satisfies(t, &r).then_some(r)
    }

    /// `recv.name()` through the handle's `Nullable` implementation, typed by it.
    fn nullable_call(
        &mut self,
        r: &TraitRef,
        recv: hir::ExprId,
        recv_ty: &Ty,
        name: &str,
        span: Span,
    ) -> Checked {
        let ret = match self.cx.table.trait_method(r, recv_ty, name) {
            Some(sig) => self.subst(&sig.ret),
            None => Ty::Error,
        };
        let callee = hir::Callee::Method {
            recv,
            owner: r.trait_sym,
            name: name.to_owned(),
            method_args: Vec::new(),
        };
        self.hir.expr(span, ret, hir::ExprKind::Call { callee, args: Vec::new() })
    }

    /// A handle reached by `or` or `if let`: its guard, held in a hidden local until the
    /// enclosing block ends, and the target read out of that guard as a pointer — as
    /// writable as `writable` says (spec §14.5, 18.62). What the `or` or `if let` then does
    /// with the pointer is exactly what it does with a `^T`.
    ///
    /// `subject` is the handle, or a reference to one. `None` when it is not a handle.
    fn guarded_handle(&mut self, subject: &Checked, ast: &Expr) -> Option<(Checked, Ty, bool)> {
        let (handle_ty, via_ref) = match &subject.ty {
            Ty::Ref { mutable, inner } => ((**inner).clone(), Some(*mutable)),
            t => (t.clone(), None),
        };
        let r = self.nullable(&handle_ty, ast.span)?;
        let span = ast.span;
        let guard = self.nullable_call(&r, subject.id, &handle_ty, "guard", span);
        let guard_ty = guard.ty.clone();
        let target = match self.nullable(&guard_ty, span) {
            Some(gr) => {
                let local = self.hir.local("_guard", guard_ty.clone(), false, span, LocalKind::Let);
                let read = self.hir.expr(span, guard_ty.clone(), hir::ExprKind::Local(local));
                let ptr = self.nullable_call(&gr, read.id, &guard_ty, "ptr", span);
                Some((local, ptr))
            }
            None => None,
        };
        let Some((local, ptr)) = target else {
            let (h, g) = (self.cx.name_of(&handle_ty), self.cx.name_of(&guard_ty));
            self.cx.error_help(
                codes::NOT_FALLIBLE,
                span,
                format!("`{h}`'s guard `{g}` is not `Nullable`"),
                "its target cannot be read through the guard",
                "a `Nullable` implementation's `Guard` must itself be `Nullable` (spec §14.5)",
            );
            return Some((Checked { ty: Ty::Error, id: subject.id }, Ty::Error, true));
        };
        let target_ty = match &ptr.ty {
            Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => (**inner).clone(),
            _ => Ty::Error,
        };
        // Writable when the handle is: through a `&mut`, or a place that may be written.
        // What the handle points at is not the handle, but a read-only handle handing out
        // a writable target would make `&self` methods able to change what they share.
        let writable = match via_ref {
            Some(m) => m,
            None => self.place_mutability(ast).unwrap_or(true),
        };
        let ty = Ty::ptr(writable, target_ty.clone());
        let c = self.hir.expr(
            span,
            ty,
            hir::ExprKind::Guarded { guard: local, init: guard.id, value: ptr.id },
        );
        Some((c, target_ty, writable))
    }

    /// The type of an `if let` binding, which holds what is inside the subject as a `for`
    /// binding holds an element (spec §9.4, 18.61): `v` a copy that cannot be changed (`mut v`
    /// one that can), `&v` a read-only reference, `&mut v` a writable one.
    ///
    /// `writable` is what the subject's own type says — a `^mut T` or a `&mut T?` — and
    /// `None` when it is a value, whose place decides. `borrowed` is set when the payload
    /// lives somewhere the `if let` does not own, so `v` can only copy it: an optional held
    /// in a local is taken out of a temporary and may be moved.
    fn if_let_binding(
        &mut self,
        b: &dz_ast::IfBinding,
        subject: &Expr,
        payload: &Ty,
        writable: Option<bool>,
        borrowed: bool,
    ) -> Ty {
        let n = &b.name.name;
        // `if let &v = xs.get(i)`: a reference or nothing holds the reference already, and
        // `&v` or `&mut v` binds it, as it did when a lookup gave `^T` (T-0323).
        if let (Ty::Ref { mutable, inner }, BindMode::Ref | BindMode::RefMut) = (payload, b.mode) {
            if b.mode == BindMode::Ref {
                return Ty::Ref { mutable: false, inner: inner.clone() };
            }
            if !*mutable {
                self.cx.error_help(
                    codes::NOT_MUTABLE,
                    b.name.span,
                    format!("cannot refer to this value with `&mut {n}`"),
                    "it is a read-only reference",
                    "a lookup that may change what it finds is the `_mut` one, `get_mut(…)`, \
                     whose result is a `(&mut T)?`; or read it with `&` (spec §9.4)",
                );
            }
            return Ty::Ref { mutable: true, inner: inner.clone() };
        }
        match b.mode {
            BindMode::Value => {
                if borrowed && !payload.is_wildcard() && !self.cx.table.plain(payload) {
                    let t = self.cx.name_of(payload);
                    self.cx.error_help(
                        codes::IMPLICIT_COPY,
                        b.name.span,
                        format!("`{n}` would be a copy of a `{t}`, which is not plain data"),
                        "a copy of the value",
                        format!("refer to it with `if let &{n}` or `&mut {n}` (spec §6.3, §9.4)"),
                    );
                    self.suggest_reference(&b.name);
                    return Ty::Error;
                }
                payload.clone()
            }
            BindMode::Ref => Ty::reference(false, payload.clone()),
            BindMode::RefMut => {
                let ok = match writable {
                    Some(w) => w,
                    None if payload.is_wildcard() => true,
                    // A temporary optional is the `if let`'s own, so it may be written.
                    None => self.place_mutability(subject).unwrap_or(true),
                };
                if !ok && !payload.is_wildcard() {
                    self.cx.error_help(
                        codes::NOT_MUTABLE,
                        b.name.span,
                        format!("cannot refer to this value with `&mut {n}`"),
                        "it is read-only here",
                        "take it out of a `let mut`, a `&mut` or a `^mut`, or read it with \
                         `&` (spec §9.4)",
                    );
                }
                // Writable as asked either way, so the writes in the block are not each
                // reported again: the mistake is the binding, once (invariant 6).
                Ty::reference(true, payload.clone())
            }
        }
    }

    /// The type of a `case` payload binding, which follows the `for` rules exactly (spec
    /// §10.3, 18.43): `case Circle(c)` is a copy that cannot be changed, `&c` a read-only
    /// reference, and `&mut c` a writable one — which needs the union itself to be writable.
    fn case_binding_type(
        &mut self,
        pat: &VariantPat,
        payload: Ty,
        subject: &Expr,
        subject_ty: &Ty,
    ) -> Ty {
        match pat.mode {
            // `case Has(_)` binds nothing, so it copies nothing (T-0562).
            BindMode::Value if pat.binding.as_ref().is_some_and(|b| b.name == "_") => payload,
            BindMode::Value => {
                if let Ty::Variant(owner, index, args) = &payload {
                    let fields = match self.cx.table.get(*owner) {
                        Some(ItemSig::Union { variants, .. }) => {
                            variants.get(*index).map(|v| v.fields.clone()).unwrap_or_default()
                        }
                        _ => Vec::new(),
                    };
                    let types = self.cx.table.field_types(*owner, args, &fields);
                    if let Some(t) =
                        types.iter().find(|t| !t.is_wildcard() && !self.cx.table.plain(t))
                    {
                        let t = self.cx.name_of(t);
                        let n = pat.binding.as_ref().map_or("c".to_owned(), |b| b.name.clone());
                        self.cx.error_help(
                            codes::IMPLICIT_COPY,
                            pat.span,
                            format!("`{n}` would be a copy of a payload holding a `{t}`, which is not plain data"),
                            "a copy of the payload",
                            format!(
                                "refer to the payload with `{}(&{n})` (spec §6.3, §10.3)",
                                pat.name.name
                            ),
                        );
                        if let Some(b) = &pat.binding {
                            self.suggest_reference(b);
                        }
                    }
                } else if payload.named().is_some() && !self.cx.table.plain(&payload) {
                    // A carried struct that is not plain data (spec §7.5, 18.45, D-0106).
                    let t = self.cx.name_of(&payload);
                    let n = pat.binding.as_ref().map_or("c".to_owned(), |b| b.name.clone());
                    self.cx.error_help(
                        codes::IMPLICIT_COPY,
                        pat.span,
                        format!("`{n}` would be a copy of a `{t}`, which is not plain data"),
                        "a copy of the payload",
                        format!(
                            "refer to the payload with `{}(&{n})` (spec §6.3, §10.3)",
                            pat.name.name
                        ),
                    );
                    if let Some(b) = &pat.binding {
                        self.suggest_reference(b);
                    }
                }
                payload
            }
            BindMode::Ref => Ty::reference(false, payload),
            BindMode::RefMut => {
                let ty = subject_ty;
                let writable = match ty {
                    Ty::Ref { mutable, .. }
                    | Ty::Ptr { mutable, .. }
                    | Ty::OwnPtr { mutable, .. } => *mutable,
                    _ if ty.is_wildcard() => true,
                    _ => self.place_mutability(subject) == Some(true),
                };
                if !writable {
                    self.cx.error_help(
                        codes::NOT_MUTABLE,
                        pat.span,
                        "cannot change the payload of a read-only value",
                        "`&mut` on something that cannot be written",
                        "switch on a `let mut` binding, a `&mut` or a `^mut`, or read the payload \
                         with a plain binding (spec §10.3)",
                    );
                }
                // Writable as asked either way, so the writes in the arm are not each
                // reported again: the mistake is the binding, once (invariant 6).
                Ty::reference(true, payload)
            }
        }
    }

    /// `case A` twice in one `switch`. The second arm could never run.
    fn note_duplicate_variant(&mut self, covered: &[String], name: &str, span: Span) {
        if covered.iter().any(|c| c == name) {
            self.cx.error_help(
                codes::DUPLICATE_CASE,
                span,
                format!("`{name}` is already matched by an earlier `case`"),
                "matched twice",
                "an arm runs only for what no earlier arm matched, so this one never would; \
                 remove it (spec §10.3)",
            );
        }
    }

    /// One label of a `switch` on an integer, `char`, `bool` or `str` (spec §10.3): a
    /// constant of the subject's type. Returns the checked label, or `None` where it was
    /// not one (already reported).
    fn case_value(
        &mut self,
        pat: &CasePat,
        ty: &Ty,
        seen: &mut Vec<String>,
    ) -> Option<hir::ExprId> {
        let synthetic;
        let value: &Expr = match pat {
            CasePat::Value(v) => v,
            CasePat::Variant(v) => {
                if let Some(b) = &v.binding {
                    let n = self.cx.name_of(ty);
                    self.cx.error_help(
                        codes::BAD_CASE_LABEL,
                        v.span,
                        format!("a `case` on `{n}` has no payload to bind"),
                        format!("`{}` binds nothing here", b.name),
                        "only a union variant carries a payload; write the constant alone \
                         (spec §10.3)",
                    );
                    return None;
                }
                // A bare name is a constant here, not a variant.
                synthetic = Expr {
                    span: v.span,
                    kind: ExprKind::Path(Path {
                        span: v.span,
                        segments: vec![PathSegment {
                            span: v.name.span,
                            name: v.name.clone(),
                            generics: Vec::new(),
                        }],
                    }),
                };
                &synthetic
            }
        };
        let checked = self.expr(value, Some(ty));
        // A label of the wrong type is one mistake: reported as a mismatch, and not also
        // as "not a constant" (invariant 6).
        if checked.ty.is_error() || !assignable(&self.subst(ty), &self.subst(&checked.ty)) {
            self.expect(ty, &checked.ty, value.span);
            return None;
        }
        if !self.is_constant(checked.id) {
            self.cx.error_help(
                codes::BAD_CASE_LABEL,
                value.span,
                "a `case` label must be a constant",
                "computed at run time",
                "a label is a literal, a `const`, or arithmetic on those — something known \
                 while compiling. To compare against a value only known at run time, use `if` \
                 (spec §10.3)",
            );
            return None;
        }
        // Integer labels compare by value, so `case 4, 2 + 2` is caught; the rest by what
        // was written, which is exact for literals and misses only two differently named
        // constants that happen to be equal.
        let key = match self.cx.const_int(value) {
            Some(n) => Some(format!("int {n}")),
            None => match self.hir.kind(checked.id) {
                hir::ExprKind::Char(c) => Some(format!("char {c}")),
                hir::ExprKind::Bool(b) => Some(format!("bool {b}")),
                hir::ExprKind::Str(s) => Some(format!("str {s}")),
                hir::ExprKind::Const(sym) => Some(format!("const {sym:?}")),
                _ => None,
            },
        };
        if let Some(key) = key {
            if seen.contains(&key) {
                self.cx.error_help(
                    codes::DUPLICATE_CASE,
                    value.span,
                    "this value is already matched by an earlier `case`",
                    "matched twice",
                    "an arm runs only for what no earlier arm matched, so this label never \
                     would; remove it (spec §10.3)",
                );
            } else {
                seen.push(key);
            }
        }
        Some(checked.id)
    }

    /// Is this checked expression known while compiling: a literal, a `const`, or operators
    /// and casts over those?
    fn is_constant(&self, id: hir::ExprId) -> bool {
        match self.hir.kind(id) {
            hir::ExprKind::Int(_)
            | hir::ExprKind::Float(_)
            | hir::ExprKind::Bool(_)
            | hir::ExprKind::Char(_)
            | hir::ExprKind::Str(_)
            | hir::ExprKind::Const(_) => true,
            hir::ExprKind::Unary { operand, .. } | hir::ExprKind::Cast { operand, .. } => {
                self.is_constant(*operand)
            }
            hir::ExprKind::Binary { lhs, rhs, .. } => {
                self.is_constant(*lhs) && self.is_constant(*rhs)
            }
            _ => false,
        }
    }

    /// What a `static` may start as: a constant, `null`, `none`, or a struct, array, tuple or
    /// variant literal of those (spec §7.7). A struct literal's omitted fields take their
    /// declared defaults, which are themselves checked where they are declared.
    fn is_static_initialiser(&self, id: hir::ExprId) -> bool {
        if self.is_constant(id) {
            return true;
        }
        match self.hir.kind(id) {
            hir::ExprKind::Null | hir::ExprKind::NoneOpt | hir::ExprKind::EnumVariant { .. } => {
                true
            }
            // A function's address is fixed before the program starts, as in C, so a `fn`
            // may start as one: what a `Once` is built with (spec §7.7, §22.13).
            hir::ExprKind::FnItem { .. } => true,
            hir::ExprKind::StructLit { fields, .. } => {
                fields.iter().flatten().all(|f| self.is_static_initialiser(*f))
            }
            hir::ExprKind::UnionVariant { payload, .. } => {
                payload.iter().flatten().all(|f| self.is_static_initialiser(*f))
            }
            hir::ExprKind::ArrayLit(parts) | hir::ExprKind::Tuple(parts) => {
                parts.iter().all(|p| self.is_static_initialiser(*p))
            }
            // A constructor called with values of those: `List<String>()`, `HashMap<K, V>()`,
            // `Mutex(0)`. It runs when the program starts, in §7.7's order, as a field default
            // that calls one already did: `static S: Names = Names{}` with `items = List()`
            // was accepted where `static S: List<String> = List()` was not (T-0761).
            hir::ExprKind::Call { callee: hir::Callee::Ctor { .. }, args } => {
                args.iter().all(|a| self.is_static_initialiser(*a))
            }
            _ => false,
        }
    }

    /// `xs[a..b]` (spec §5.3). On an array or a slice both ends are checked when it runs;
    /// on a pointer nothing is, so it is `unsafe` and needs its end written. The slice is as
    /// writable as what it views: a `[]mut T`, a `^mut T`, or an array that may be written.
    fn slice_range(
        &mut self,
        e: &Expr,
        base: &Expr,
        start: Option<&Expr>,
        end: Option<&Expr>,
    ) -> Checked {
        let b = self.expr(base, None);
        let usize_ty = Ty::Int(IntTy::Usize);
        let mut ends = Vec::new();
        for x in [start, end].into_iter().flatten() {
            let c = self.expr(x, Some(&usize_ty));
            self.expect(&usize_ty, &c.ty, x.span);
            ends.push(c.id);
        }
        let start_id = start.map(|_| ends[0]);
        let end_id = end.map(|_| ends[ends.len() - 1]);
        if self.is_text(&b.ty) {
            self.text_has_no_brackets(base.span, true);
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        }
        if matches!(b.ty.peeled_refs(), Ty::Named { .. }) {
            if let Some(call) = self.slice_call(e, base, &b, start_id, end_id) {
                return call;
            }
        }
        let (elem, mutable) = match b.ty.peeled_refs().clone() {
            Ty::Ptr { inner, mutable } | Ty::OwnPtr { inner, mutable }
                if !matches!(*inner, Ty::Array { .. } | Ty::Slice { .. }) =>
            {
                self.require_unsafe(e.span, "slicing a `^T`");
                if end.is_none() {
                    self.cx.error_help(
                        codes::TYPE_MISMATCH,
                        e.span,
                        "a slice of a pointer needs its end",
                        "no end",
                        "a pointer carries no length, so write where the slice stops: \
                         `p[0..n]` (spec §5.3)",
                    );
                }
                ((*inner).clone(), mutable)
            }
            Ty::Slice { elem, mutable } => ((*elem).clone(), mutable),
            Ty::Array { elem, .. } => {
                let writable = match &b.ty {
                    Ty::Ref { mutable, .. }
                    | Ty::Ptr { mutable, .. }
                    | Ty::OwnPtr { mutable, .. } => *mutable,
                    _ => self.place_mutability(base) == Some(true),
                };
                ((*elem).clone(), writable)
            }
            other => {
                if !other.is_wildcard() {
                    let n = self.cx.name_of(b.ty.peeled_refs());
                    self.cx.error_help(
                        codes::NOT_INDEXABLE,
                        base.span,
                        format!("`{n}` cannot be sliced"),
                        "not a sequence",
                        format!(
                            "`[a..b]` works on arrays, slices, `List`, and a type that \
                             implements `Slice` (and `SliceMut` to write through it): \
                             implement it for `{n}` (spec §5.3)"
                        ),
                    );
                }
                return self.mk(e, Ty::Error, hir::ExprKind::Error);
            }
        };
        let ty = Ty::Slice { mutable, elem: Rc::new(elem) };
        self.mk(e, ty, hir::ExprKind::SliceRange { base: b.id, start: start_id, end: end_id })
    }

    /// Whether `t` is text, a `&str` or a `String`, however referenced.
    fn is_text(&self, t: &Ty) -> bool {
        match t.peeled_refs() {
            Ty::Str | Ty::ConstStr => true,
            Ty::Named { sym, .. } => {
                Some(*sym) == self.cx.prelude_decl("String", SymbolKind::Struct)
            }
            _ => false,
        }
    }

    /// `s[i]` or `s[a..b]` on text, which has no operator: a position in UTF-8 is a byte or
    /// a character, and a bracket does not say which (spec §5.3, D-0100). The help names the
    /// methods that do.
    fn text_has_no_brackets(&mut self, span: Span, range: bool) {
        let (what, bytes, chars) = if range {
            ("cut", "s.cut_bytes(a, b)", "s.cut_chars(a, b)")
        } else {
            ("indexed", "s.byte(i)", "s.char(i)")
        };
        self.cx.error_help(
            codes::NOT_INDEXABLE,
            span,
            format!("text is not {what} with brackets"),
            "bytes or characters?",
            format!(
                "say the unit: `{bytes}` counts bytes, as `find` and `byte_len` do, and \
                 `{chars}` characters; each panics where its `get_` or `slice_` twin gives \
                 `none` (spec §5.3)"
            ),
        );
    }

    /// `xs[a..b]` on a type of `std`'s or the program's own: its `SliceMut`'s
    /// `cut_mut` where `xs` may be written, and its `Slice`'s `cut` otherwise, as `xs[i]` is
    /// `IndexMut` or `Index` (spec §5.3, §11.2). A missing start is `0`, and a missing end
    /// `none`, which the implementation reads as its length, so `xs` is evaluated once.
    /// `None` when the type implements neither.
    fn slice_call(
        &mut self,
        e: &Expr,
        base: &Expr,
        b: &Checked,
        start: Option<hir::ExprId>,
        end: Option<hir::ExprId>,
    ) -> Option<Checked> {
        let writable = match &b.ty {
            Ty::Ref { mutable, .. } => *mutable,
            _ => self.place_mutability(base) == Some(true),
        };
        let mut found = None;
        if writable {
            found = self
                .select_operator_impl("SliceMut", "cut_mut", &b.ty, None, e.span)
                .map(|f| (f, "cut_mut"));
        }
        if found.is_none() {
            found =
                self.select_operator_impl("Slice", "cut", &b.ty, None, e.span).map(|f| (f, "cut"));
        }
        let ((r, sig), method) = found?;
        let usize_ty = Ty::Int(IntTy::Usize);
        let start = match start {
            Some(id) => id,
            None => self.hir.expr(e.span, usize_ty.clone(), hir::ExprKind::Int(0)).id,
        };
        let end = match end {
            Some(id) => id,
            None => {
                self.hir.expr(e.span, Ty::Optional(Rc::new(usize_ty)), hir::ExprKind::NoneOpt).id
            }
        };
        let callee = hir::Callee::Method {
            recv: b.id,
            owner: r.trait_sym,
            name: method.to_owned(),
            method_args: Vec::new(),
        };
        Some(self.mk(e, sig.ret.clone(), hir::ExprKind::Call { callee, args: vec![start, end] }))
    }

    /// What a constant declared in a type may be: anything a `static` may start as, or the
    /// address of a static, bare or in a block (spec §7.3).
    fn is_assoc_const_value(&self, id: hir::ExprId) -> bool {
        if self.is_static_initialiser(id) {
            return true;
        }
        match self.hir.kind(id) {
            hir::ExprKind::Ref { place, .. } => {
                let mut at = *place;
                loop {
                    match self.hir.kind(at) {
                        hir::ExprKind::Static(_) => return true,
                        hir::ExprKind::Field { base, .. } => at = *base,
                        _ => return false,
                    }
                }
            }
            hir::ExprKind::Block(b) => match self.hir.block_value(*b) {
                Some(v) => self.is_assoc_const_value(v),
                None => false,
            },
            _ => false,
        }
    }

    /// The `static` a place is rooted in, when writing the place writes the static itself:
    /// `HEAP`, `HEAP.used`, `TABLE[i]` — but not `HEAP.ptr^`, which writes through a
    /// pointer the static merely holds (spec §7.7).
    fn static_root(&mut self, e: &Expr) -> Option<SymbolId> {
        match &e.kind {
            ExprKind::Path(p) => {
                if p.segments.len() == 1 && self.local(&p.segments[0].name.name).is_some() {
                    return None;
                }
                let sym = self.path_symbol(p)?;
                (self.cx.res.symbol(sym).kind == SymbolKind::Static).then_some(sym)
            }
            ExprKind::Field { base, .. } | ExprKind::Index { base, .. } => {
                match self.expr_quiet(base) {
                    Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. } | Ty::Slice { .. } => None,
                    _ => self.static_root(base),
                }
            }
            _ => None,
        }
    }

    // --- the `or` clause (spec §9.4) --------------------------------------

    /// `e or clause`.
    ///
    /// Three different things can fail, and this is the one eliminator for all of them: a
    /// fallible call carries an `Error`, a `T?` carries nothing, and a `^T` carries
    /// nothing. The single rule the clause must satisfy is that it produces the success
    /// type or diverges.
    fn or_expr(
        &mut self,
        operand: &Expr,
        clause: &OrClause,
        e: &Expr,
        _expected: Option<&Ty>,
    ) -> Checked {
        // The clause's own position is what matters; the operand is a subexpression.
        let stmt_position = std::mem::replace(&mut self.stmt_position, false);
        let subject = self.expr(operand, None);
        // An `Rc`, `Weak` or `Box` is reached as a `^T` is, through a guard (spec §14.5).
        let subject = match self.guarded_handle(&subject, operand) {
            Some((guarded, _, _)) => guarded,
            None => subject,
        };
        self.or_on(subject, operand.span, clause, e, stmt_position)
    }

    /// `or` on an operand already checked: what a `parallel` block's `let` line applies to
    /// the result its call left (spec §22.3), and the rest of [`Self::or_expr`].
    pub(super) fn or_on(
        &mut self,
        subject: Checked,
        operand_span: Span,
        clause: &OrClause,
        e: &Expr,
        stmt_position: bool,
    ) -> Checked {
        // `b or 5` with `b: &u32?` — what `^u32? or return` gives — reads the optional the
        // reference refers to, as a reference reads as its value wherever one is wanted
        // (18.35). Only plain data, as any read through a reference (D-0106): anything else
        // would be moved out of a borrow, and the C would copy its bytes and drop it twice,
        // as `found[i] or return` on a `List<Formula?>` did (T-0641).
        let subject_ty = match &subject.ty {
            Ty::Ref { inner, .. } if matches!(**inner, Ty::Optional(_)) => {
                if !self.cx.table.plain(inner) && !inner.is_wildcard() {
                    let n = self.cx.name_of(inner);
                    self.cx.error_help(
                        codes::MOVE_OUT_OF_BORROW,
                        operand_span,
                        format!("`or` would move the value out of this `&{n}`"),
                        "a reference to an optional that cannot be copied",
                        "refer to the value instead: `if let &v = …` (spec §9.4)",
                    );
                }
                (**inner).clone()
            }
            t => t.clone(),
        };
        let (success, payload) = match &subject_ty {
            // A fallible call is the only shape that carries an `Error` to bind.
            Ty::Fallible(inner) => ((**inner).clone(), Some(self.cx.error_ty())),
            Ty::Optional(inner) => ((**inner).clone(), None),
            // `^T or …` is the checked pointer-to-reference conversion of §5.2: the
            // failure case is null, and the success case is the reference it becomes — as
            // writable as the pointer was, so `^mut T` gives a `&mut T` and `^T` a `&T`
            // (§18.37). Safe code: the null check is the one thing that can be checked, and
            // whether the pointee is still alive is the programmer's (§1.1).
            Ty::Ptr { mutable, inner } | Ty::OwnPtr { mutable, inner } => {
                (Ty::Ref { mutable: *mutable, inner: inner.clone() }, None)
            }
            // So is C's `^cstr` to a borrowed `&cstr` (spec §15.2, T-0112).
            Ty::RawCStr => (Ty::CStr, None),
            t if t.is_wildcard() => (Ty::Error, None),
            t => {
                let n = self.cx.name_of(t);
                self.cx.error_help(
                    codes::NOT_FALLIBLE,
                    operand_span,
                    format!("`or` needs something that can fail, found `{n}`"),
                    "this cannot fail",
                    "`or` applies to a fallible call, a `T?`, or a `^T` (spec §9.4)",
                );
                (Ty::Error, None)
            }
        };

        // Bare `or return` means propagate, and is legal only where the enclosing
        // signature can carry the failure (spec §9.5). Reserving it for propagation is
        // what keeps "I passed this up" and "I threw this away" from sharing a spelling.
        if let OrClause::Value(v) = clause {
            if matches!(v.kind, ExprKind::Return(None)) {
                let carries = match &subject.ty {
                    Ty::Fallible(_) => self.fallible,
                    _ => matches!(self.ret, Ty::Optional(_) | Ty::Void | Ty::Error),
                };
                if self.refuse_return_in_base_init(v.span) {
                    // Said once, as the base initialiser's mistake (invariant 6).
                } else if !carries {
                    let ret = self.cx.name_of(&self.ret.clone());
                    // An absence in a function that can fail: its author wrote `or return`
                    // because the signature carries failures, and needs to hear that `none`
                    // is not one (spec §9.5; Rust's `?` on an `Option`, T-0303).
                    let absent_in_fallible =
                        self.fallible && !matches!(subject.ty, Ty::Fallible(_));
                    let help = if matches!(subject.ty, Ty::Fallible(_)) {
                        "mark this function `!->`, or handle the failure here with a fallback or a block (spec §9.5)"
                            .to_owned()
                    } else if absent_in_fallible {
                        "this function is `!->`, which returns an `Error`, and an absence carries none: say what went wrong, `… or return error(\"…\")`, or supply a fallback (spec §9.5)"
                            .to_owned()
                    } else {
                        format!(
                            "this function returns `{ret}`, so a bare `return` has no value to give — supply a fallback instead (spec §9.5)"
                        )
                    };
                    let (message, label) = if absent_in_fallible {
                        (
                            "an absence is not a failure to pass on",
                            "`or return` would return an `Error`, and there is none here",
                        )
                    } else {
                        (
                            "the failure has nowhere to go",
                            "`or return` propagates, and this signature cannot carry it",
                        )
                    };
                    self.cx.error_help(codes::TRY_OUTSIDE_FALLIBLE, v.span, message, label, help);
                }
                // Build the node without re-reporting: the propagation rule above has
                // already said everything there is to say about this `return`.
                let c = self.hir.expr(v.span, Ty::Never, hir::ExprKind::Return(None)).id;
                return self.mk(
                    e,
                    success,
                    hir::ExprKind::Or { operand: subject.id, clause: hir::OrClause::Value(c) },
                );
            }
        }

        let hir_clause = match clause {
            OrClause::Value(v) => {
                // `or return`, `or break`, `or continue` and `or panic!(…)` arrive here as
                // the diverging expressions they are, and `Never` satisfies anything — so
                // divergence needs no special case, only the type rule.
                let c = self.expr(v, Some(&success));
                if !matches!(c.ty, Ty::Never) {
                    self.expect_or_clause(&success, &c.ty, v.span);
                }
                hir::OrClause::Value(c.id)
            }
            OrClause::Block { binding, body } => {
                self.push();
                let local = match binding {
                    Some(b) => {
                        if payload.is_none() && !subject.ty.is_wildcard() {
                            let n = self.cx.name_of(&subject.ty);
                            self.cx.error_help(
                                codes::OR_CLAUSE_TYPE,
                                b.span,
                                format!("`{n}` has no failure value to bind as `{}`", b.name),
                                "nothing to bind here",
                                "only a fallible call carries an `Error`; write `or { … }` \
                                 with no binding (spec §9.4)",
                            );
                        }
                        let bound = payload.clone().unwrap_or(Ty::Error);
                        Some(self.bind(&b.name, bound, false, LocalKind::Binding, b.span))
                    }
                    None => None,
                };
                self.or_blocks.push(OrBlock::default());
                let c = self.block(body, Some(&success));
                let marks = self.or_blocks.pop().expect("this clause's own entry");
                if !matches!(c.ty, Ty::Never | Ty::Void) {
                    self.expect_or_clause(&success, &c.ty, body.span);
                }
                if let (Ty::Fallible(_), None, Some(at), false) =
                    (&subject.ty, binding, marks.returns, marks.ignored)
                {
                    self.warn_error_dropped(at);
                }
                self.pop();
                hir::OrClause::Block { binding: local, body: c.id }
            }
            // `or ignore` produces nothing, so it is legal only where nothing is wanted.
            OrClause::Ignore(span) => {
                if !stmt_position {
                    self.cx.error_help(
                        codes::IGNORE_PRODUCES_NO_VALUE,
                        *span,
                        "`ignore` produces no value",
                        "nothing to bind here",
                        "`or ignore` is statement position only; to keep a value supply a \
                         fallback instead (spec §9.4)",
                    );
                }
                hir::OrClause::Ignore
            }
            OrClause::Unreachable(_) => hir::OrClause::Unreachable,
        };

        // `or ignore` discards, so the expression yields nothing at all — and where a value
        // was wanted that has just been reported, so it is an error type rather than a
        // `void` for the binding to be reported against a second time.
        let ty = match clause {
            OrClause::Ignore(_) if !stmt_position => Ty::Error,
            OrClause::Ignore(_) => Ty::Void,
            _ => success,
        };
        self.mk(e, ty, hir::ExprKind::Or { operand: subject.id, clause: hir_clause })
    }

    /// The clause's own type rule, reported against the clause rather than the operand.
    fn expect_or_clause(&mut self, expected: &Ty, actual: &Ty, span: Span) {
        let expected = self.subst(expected);
        let actual = self.subst(actual);
        if assignable(&expected, &actual) {
            return;
        }
        // A fallible fallback — `a() or b()` where `b` can fail too. Nesting is a real
        // thing to want; it just has to be written out, because an `or` always produces
        // the success type and so can never be chained onto.
        if let Ty::Fallible(_) = &actual {
            self.cx.error_help(
                codes::UNUSED_RESULT,
                span,
                "this fallback can fail too, and its failure is not consumed",
                "this may fail",
                "give it a clause of its own: `a() or { b() or <fallback> }` (spec §9.4)",
            );
            return;
        }
        let (x, a) = (self.cx.name_of(&expected), self.cx.name_of(&actual));
        // A value where the success side is a reference to one, `entity.health or 7`: a
        // handle's or a pointer's `or` hands back the value where it lives, and `7` lives
        // nowhere. The user kept the refusal (T-0003); `if let` copies the value out.
        let help = match &expected {
            Ty::Ref { inner, .. } if assignable(inner, &actual) => format!(
                "this `or` reaches the value where it lives, a `{x}`, and a fallback value lives \
                 nowhere; to copy the value out or take the fallback, write `if let v = \
                 <handle> {{ v }} else {{ <fallback> }}` (spec §9.4)"
            ),
            _ => "an `or` clause must produce the success type or diverge (spec §9.4)".to_owned(),
        };
        self.cx.error_help(
            codes::OR_CLAUSE_TYPE,
            span,
            format!("this `or` clause produces `{a}`, but `{x}` is needed"),
            format!("this is `{a}`"),
            help,
        );
    }
}

/// Whether `e` is made of number literals and operators alone, `(3 - 3)` or `-2.5`: what
/// has no type but a literal's, and can be checked again with one at no cost (D-0134).
fn literals_only(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_) | ExprKind::Float(_) => true,
        ExprKind::Unary { operand, .. } => literals_only(operand),
        ExprKind::Binary { lhs, rhs, .. } => literals_only(lhs) && literals_only(rhs),
        _ => false,
    }
}

/// `^str` or `^[]T`: text or a slice that may be absent, whose empty case is `null`. It is
/// held as an optional (spec §5.3, §5.6).
fn view_pointer(t: &Ty) -> bool {
    matches!(t, Ty::Optional(i) if matches!(**i, Ty::Str | Ty::Slice { .. }))
}

/// The type a call expression has.
///
/// A `!->` call yields a `Ty::Fallible`, which is not a type anyone can write (spec §9):
/// it exists only between the call and the `or` clause that must consume it in the same
/// statement, and the consumption rule is what stops it going anywhere else.
/// Whether an expression, as a statement, can do nothing at all: it is made only of literals,
/// names, field reads, indexing, operators, casts, references, ranges and closures, with no
/// call anywhere in it (spec §10.8, T-0731). An operator a type defines is read for its value,
/// as `==` and `+` are everywhere else. What may do something is left alone: a call, a macro,
/// an `or`, a block, `if` and `switch`, control flow, `move`, which drops what it moves, and a
/// read through a raw pointer, which may be a device's register.
fn has_no_effect(e: &Expr) -> bool {
    let fields = |fs: &[FieldInit]| fs.iter().all(|f| has_no_effect(&f.value));
    match &e.kind {
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Str(_)
        | ExprKind::RawStr(_)
        | ExprKind::Char(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::None
        | ExprKind::Path(_)
        | ExprKind::Closure(_) => true,
        ExprKind::DotInfer { init, .. } => init.as_deref().map_or(true, fields),
        ExprKind::DotLit(fs) | ExprKind::StructLit { fields: fs, .. } => fields(fs),
        ExprKind::ArrayLit(es) | ExprKind::Tuple(es) => es.iter().all(has_no_effect),
        ExprKind::Index { base, index } => has_no_effect(base) && has_no_effect(index),
        ExprKind::Binary { lhs, rhs, .. } => has_no_effect(lhs) && has_no_effect(rhs),
        ExprKind::Field { base, .. } => has_no_effect(base),
        ExprKind::Unary { operand, .. } => has_no_effect(operand),
        ExprKind::Cast { expr, .. } | ExprKind::Ref { expr, .. } => has_no_effect(expr),
        ExprKind::Range { start, end, .. } => {
            start.as_deref().map_or(true, has_no_effect)
                && end.as_deref().map_or(true, has_no_effect)
        }
        _ => false,
    }
}

fn fallible_result(sig: &FnSig, ret: Ty) -> Ty {
    if sig.fallible {
        Ty::Fallible(Rc::new(ret))
    } else {
        ret
    }
}

/// `..xs` as an argument: parsed as a range with no start, and a spread wherever a variadic
/// parameter takes it (spec §7.2).
fn spread(e: &Expr) -> Option<&Expr> {
    match &e.kind {
        ExprKind::Range { start: None, end: Some(inner), inclusive: false } => Some(inner),
        _ => None,
    }
}

/// Does this expression have no type of its own, so that it needs one from context?
///
/// `.Variant`, `none` and an empty array literal are the three. Each already reports
/// `DZ0521` when there is nothing to read a type from, so this only decides which side of a
/// comparison to check first.
fn needs_context(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::DotInfer { .. } | ExprKind::None => true,
        ExprKind::ArrayLit(elems) => elems.is_empty(),
        _ => false,
    }
}

/// Is `e` a number written out, `0.5`, `-1` or `2.0 * 3.0`, which has no type of its own
/// until its context gives it one (spec §2.5)? Decided from the syntax, so asking costs
/// nothing: probing the left operand of every operator instead would check a long sum
/// `a + b + c + …` once more at each level.
fn literal_shaped(e: &Expr) -> bool {
    use BinaryOp::*;
    match &e.kind {
        ExprKind::Int(_) | ExprKind::Float(_) => true,
        ExprKind::Unary { op: UnaryOp::Neg | UnaryOp::BitNot, operand } => literal_shaped(operand),
        ExprKind::Binary {
            op: Add | Sub | Mul | Div | Rem | BitAnd | BitOr | BitXor | Shl | Shr,
            lhs,
            rhs,
        } => literal_shaped(lhs) && literal_shaped(rhs),
        _ => false,
    }
}

/// What a pointer or reference points at.
fn pointee(t: &Ty) -> Option<&Ty> {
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
fn unify(pattern: &Ty, actual: &Ty, out: &mut HashMap<u32, Ty>) {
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
fn value_params(sig: &FnSig) -> Vec<Ty> {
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

/// Can `actual` be passed where some instantiation of the generic `pattern` is wanted? Its
/// parameters are solved from `actual` as a call solves them, any left unsolved become
/// wildcards, which fit anything, and the result must fit as `assignable` says. A type that
/// is still generic after that (a projection, `T::Item`) is taken to fit, since only
/// solving it could tell.
fn shape_fits(pattern: &Ty, actual: &Ty) -> bool {
    let mut solved = HashMap::new();
    unify(pattern, actual, &mut solved);
    // Unified with itself, a type names each of its parameters once.
    let mut params = HashMap::new();
    unify(pattern, pattern, &mut params);
    for id in params.into_keys() {
        solved.entry(id).or_insert(Ty::Error);
    }
    let shape = ty::substitute(pattern, &solved);
    shape.has_params() || assignable(&shape, actual)
}

/// A trait method's signature as seen through one implementer (spec §7.6).
///
/// A trait writes `Self` for "the implementing type", so reading `Eq::eq` off a `T: Eq`
/// means `fn eq(&self, rhs: &T) -> bool`. Nothing else in the signature changes.
fn instantiate_self(sig: &FnSig, self_ty: &Ty) -> FnSig {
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

/// Whether `sig`'s parameter `k` is one its C header gives no name, which the import calls
/// `arg0`, `arg1`, …: an argument is never passed to it by that name (spec §7.2). A header
/// that names its third parameter `arg2` is taken to have named none.
fn unnamed_in_c(sig: &FnSig, k: usize) -> bool {
    sig.kills_unknown && sig.params[k].name == format!("arg{k}")
}

/// Each argument of a call with the index of the parameter it is passed to: by position,
/// then by name (spec §7.2), a named one as its value. One no parameter takes is left out,
/// for checking the call to report.
fn paired_args<'e>(sig: &FnSig, args: &'e [Expr]) -> Vec<(&'e Expr, usize)> {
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

pub(crate) fn plural(n: usize, word: &str) -> String {
    if n == 1 {
        word.to_owned()
    } else {
        format!("{word}s")
    }
}

/// Return types of the builtin calls (spec §5.5, §9.1, §12.9, §13.1).
/// What the runtime shim can write today (spec §12.9). A user type's own `Format`
/// implementation needs `Formatter` to have somewhere to write, which is the stdlib's
/// `String` (§19 M12), so structs, enums and containers are refused rather than miswritten.
/// The text of a format string written as a literal, between its quotes.
fn format_literal(fmt: &Expr) -> Option<&str> {
    match &fmt.kind {
        ExprKind::Str(t) => t.strip_prefix('"').and_then(|t| t.strip_suffix('"')),
        ExprKind::RawStr(t) => Some(dz_lex::raw_string_body(t)),
        _ => None,
    }
}

/// One `{}` or `{:spec}` of a format string: where it is in the file, its spec (`None` when
/// what is between the braces is not one, which was reported), and its byte range in the
/// literal's text.
struct Hole {
    span: Span,
    spec: Option<String>,
    start: usize,
    end: usize,
}

/// How a formatting macro writes one argument (spec §12.9).
enum FormatWrite {
    /// By its own `Format::format`, called directly.
    Value,
    /// A pointer, by what it points at — a `T`, written by `T`'s `Format` — or as `null`.
    Pointee(Ty),
    /// A pointer under `{:p}`, by its address.
    Address,
}

/// What a spec asks to be written, its width left out: `""`, `"x"`, `".2"`, `"p"`.
fn spec_kind(spec: &str) -> &str {
    let after_zero = spec.strip_prefix('0').filter(|_| spec.len() > 1).unwrap_or(spec);
    after_zero.trim_start_matches(|c: char| c.is_ascii_digit())
}

/// Where the escape sequence at `raw[i]` (a `\`) ends: past `\u{…}`'s closing brace, or
/// past the one character after the backslash.
fn escape_end(raw: &str, i: usize) -> usize {
    let rest = &raw[i + 1..];
    if rest.starts_with("u{") {
        return rest.find('}').map_or(raw.len(), |c| i + 1 + c + 1);
    }
    i + 1 + rest.chars().next().map_or(0, char::len_utf8)
}

/// The text a run of a format string between placeholders writes: `{{` and `}}` as one
/// brace, and an ordinary literal's escapes decoded.
fn format_piece(raw: &str, raw_string: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let rest = &raw[i..];
        if rest.starts_with("{{") || rest.starts_with("}}") {
            out.push_str(&rest[..1]);
            i += 2;
        } else if rest.starts_with('\\') && !raw_string {
            let end = escape_end(raw, i);
            out.push_str(&crate::decode_escapes(&raw[i..end]));
            i = end;
        } else {
            let c = rest.chars().next().unwrap_or('\0');
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// Does a `{:spec}` suit its argument? `Err` carries the label for the diagnostic.
///
/// A spec is an optional width — `N`, or `0N` to fill a number with zeros — then what the
/// value is written as: nothing, `x`/`X`, or `.N`. A width suits anything.
fn spec_fits(spec: &str, t: &Ty) -> Result<(), &'static str> {
    let pointer = matches!(t.peeled_refs(), Ty::Ptr { .. } | Ty::OwnPtr { .. });
    if spec_kind(spec) == "p" {
        // An address is a pointer's alone, and has no sign for zeros to follow.
        if !pointer {
            return Err("an address needs a pointer");
        }
        if spec.len() > 1 && spec.starts_with('0') {
            return Err("an address is padded with spaces, not zeros");
        }
    }
    let t = t.peeled();
    let zero = spec.len() > 1 && spec.starts_with('0');
    let after_zero = &spec[usize::from(zero)..];
    let digits = after_zero.bytes().take_while(u8::is_ascii_digit).count();
    let (width, spec) = after_zero.split_at(digits);
    if zero && width.is_empty() {
        return Err("a zero fill needs a width after it");
    }
    if !width.is_empty() {
        match width.parse::<u32>() {
            Ok(0) => return Err("a width of zero pads nothing"),
            Ok(_) => {}
            Err(_) => return Err("too wide to be a width"),
        }
    }
    if zero && !matches!(t, Ty::Int(_) | Ty::Float(_)) {
        return Err("a zero fill needs a number");
    }
    match spec {
        "" | "p" => Ok(()),
        "x" | "X" if matches!(t, Ty::Int(_)) => Ok(()),
        "x" | "X" => Err("hex needs an integer"),
        s if s.len() > 1 && s.starts_with('.') && s[1..].bytes().all(|b| b.is_ascii_digit()) => {
            if matches!(t, Ty::Float(_)) {
                Ok(())
            } else {
                Err("a precision needs a float")
            }
        }
        _ => Err("not a format spec"),
    }
}

/// `SourceLocation`, read through a reference as `.` would.
pub(crate) fn is_source_location(t: &Ty) -> bool {
    matches!(t.peeled_refs(), Ty::Builtin(dz_hir::ty::BuiltinTy::SourceLocation))
}

/// The `_at` name of a `std` method that takes a position, for the name it had before
/// (spec §14.4, T-0649): `List::remove(i)` is `remove_at(i)`, so it cannot be read as a
/// map's `remove(key)`, which gives `none` when the key is missing.
fn renamed_positional(owner: &str, name: &str) -> Option<&'static str> {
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

/// How many arguments a builtin takes, where codegen depends on the count. `None` for the
/// variadic formatting calls, which §12.9's format-string checking will cover.
fn builtin_arity(name: &str) -> Option<(usize, usize)> {
    Some(match name {
        "destroy"
        | "move_out"
        | "sizeof"
        | "alignof"
        | "countof"
        | "blackbox"
        | "dyn_sizeof"
        | "dyn_alignof"
        | "counted_across_threads" => (1, 1),
        // `construct(dst)` default-constructs; `construct(dst, v)` copies or moves in.
        "construct" => (1, 2),
        "memcpy" | "memmove" => (3, 3),
        "static_slice" => (2, 2),
        _ => return None,
    })
}

fn builtin_call_type(name: &str) -> Ty {
    match name {
        "sizeof" | "alignof" | "countof" | "dyn_sizeof" | "dyn_alignof" => Ty::Int(IntTy::Usize),
        // `error(...)` is the failure case of whatever `!->` signature encloses it, so its
        // payload is `Never` and unifies with any success type (spec §9.1).
        "error" => Ty::Fallible(Rc::new(Ty::Never)),
        "counted_across_threads" => Ty::Bool,
        _ => Ty::Void,
    }
}

/// `let ((a, b), c) = e` as `let (tuple·0, c) = e` and then `let (a, b) = tuple·0`: one
/// level of a tuple at a time, which is what a `let` of a tuple binds (`LetTuple`, whose
/// names are one list). `None` when no `let` in the block nests (spec §10.1, T-0455).
fn split_nested_lets(b: &Block) -> Option<Block> {
    let nests = |p: &dz_ast::Pat| match &p.kind {
        PatKind::Tuple(elems) => elems.iter().any(|e| matches!(e.kind, PatKind::Tuple(_))),
        _ => false,
    };
    if !b.stmts.iter().any(|s| matches!(&s.kind, StmtKind::Let(l) if nests(&l.pat))) {
        return None;
    }
    let mut out = Vec::with_capacity(b.stmts.len());
    let mut hidden = 0usize;
    let mut todo: std::collections::VecDeque<Stmt> = b.stmts.iter().cloned().collect();
    while let Some(s) = todo.pop_front() {
        let StmtKind::Let(l) = &s.kind else {
            out.push(s);
            continue;
        };
        if !nests(&l.pat) {
            out.push(s);
            continue;
        }
        let PatKind::Tuple(elems) = &l.pat.kind else { unreachable!() };
        let mut outer = Vec::with_capacity(elems.len());
        let mut inner = Vec::new();
        for e in elems {
            if !matches!(e.kind, PatKind::Tuple(_)) {
                outer.push(e.clone());
                continue;
            }
            // A name no source can write, for the part the next `let` takes apart.
            let name = Ident { span: e.span, name: format!("tuple·{hidden}") };
            hidden += 1;
            let whole = Expr {
                span: e.span,
                kind: ExprKind::Path(Path {
                    span: e.span,
                    segments: vec![dz_ast::PathSegment {
                        span: e.span,
                        name: name.clone(),
                        generics: Vec::new(),
                    }],
                }),
            };
            outer.push(dz_ast::Pat { span: e.span, kind: PatKind::Ident(name) });
            // Its own nesting is taken apart when this one comes round in its turn.
            inner.push(Stmt {
                span: e.span,
                docs: Default::default(),
                kind: StmtKind::Let(dz_ast::LetStmt {
                    span: e.span,
                    mutable: l.mutable,
                    pat: e.clone(),
                    ty: None,
                    init: Some(whole),
                }),
            });
        }
        let mut first = l.clone();
        first.pat = dz_ast::Pat { span: l.pat.span, kind: PatKind::Tuple(outer) };
        out.push(Stmt { span: s.span, docs: s.docs.clone(), kind: StmtKind::Let(first) });
        for (i, st) in inner.into_iter().enumerate() {
            todo.insert(i, st);
        }
    }
    Some(Block { span: b.span, stmts: out })
}

/// DZ0927 (T-0760): `let start = i`, with `i` a `&mut` to plain data, is another reference to
/// `i`'s place (D-0035), so a write through `i` changes what `start` reads. That is the
/// program the spec gives, but a value saved and then changed through the reference it came
/// from was meant as the value as it was: a parser's `start` stayed equal to its position, and
/// every token it cut was empty. Warned of only when `start` is read after such a write; a
/// copy that is only read, or written through itself, is the reference it says it is.
fn warn_saved_references(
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
