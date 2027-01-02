//! What a trait's implementation and an override owe the declaration they answer (spec §7.2, §7.6).

use super::*;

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

/// An implementation, `impl Trait for Type` (spec §7.6): where it may be written, whether it
/// overlaps another, whether it implements what its trait asks, and its method bodies.
///
/// Checked where the implementation is written, so a missing method or a mismatched
/// signature is reported at the `impl`, never at some later use.
pub(super) fn check_impl<'a>(cx: &mut Ctx<'a>, it: &Item, i: &'a ImplDecl) {
    let Some(&idx) = cx.impl_at.get(&crate::impls::impl_key(cx.file, it, i)) else { return };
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
    let map = crate::subst_map(&imp.trait_ref, cx.table.type_params(trait_sym));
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
        cx.body_waits(privileged, owner, f, &sig, Some(imp.self_ty.clone()));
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
            // A reference to a text is the text, in C and to a method of one: there is no address
            // for the object to keep once the default returns (T-1377).
            None if spec.methods[method].has_body
                && crate::storage::may_be_text(&cx.table, &imp.self_ty)
                && crate::ties::hands_on_object_of_self(&cx.table, cx.res, &want) =>
            {
                cx.error_help(
                    codes::MISSING_TRAIT_MEMBER,
                    imp.span,
                    format!("`impl {trait_name} for {me}` cannot take the default `{method}`"),
                    format!("`{trait_name}::{method}` hands on an object of its `&self`"),
                    format!(
                        "a trait object keeps the address of what it is made of, and a method of \
                         a `{me}` is lent the `{me}` itself, which has none once it returns: write \
                         `{method}` here, or wrap the `{me}` in a `view struct` and implement \
                         `{trait_name}` for that (spec §7.6)"
                    ),
                );
            }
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
                    if method.starts_with(dz_ast::EVENT) {
                        cx.event_mismatch(r.trait_sym, &want, got.span, &why);
                        continue;
                    }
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
                    clauses_within_trait(cx, &imp.self_ty, (method, trait_name), &want, got);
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
        cx.check_assoc_choice(r, declared, chosen);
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
    let block = cx.table.methods_sig(owner).and_then(|s| s.method_files.get(name).copied());
    block.unwrap_or(cx.res.symbol(owner).file)
}

pub(super) fn check_overrides(cx: &mut Ctx, sym: SymbolId) {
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
                    clauses_within_base(cx, (sym, &me), name, b, &theirs, mine);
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
        m != t || !same_promises(&cx.table, m, t)
    }) {
        Some(format!(
            "argument {} is `{}` where `{bname}::{name}` has `{}`",
            i + 1,
            cx.name_of(&mine.params[i].ty),
            cx.name_of(&theirs.params[i].ty)
        ))
    } else if mine.ret != theirs.ret || !same_promises(&cx.table, &mine.ret, &theirs.ret) {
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

pub(super) fn report_duplicate_methods(cx: &mut Ctx, sym: SymbolId) {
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
             `Mul<Vec2>`, write one `impl` for each (spec §7.3, D-0027)",
        );
        cx.file = here;
    }
}

/// An implementation's clauses promise no more than its trait's (spec §6.7): a call through
/// the trait reads the trait's, so a kill or a result tie the trait does not name would go
/// unseen. Each path the implementation names is one the trait names, or under one, by
/// parameter position, `self` first; with no `in`, either side's result is in its one view
/// input, as everywhere.
fn clauses_within_trait(
    cx: &mut Ctx,
    me: &Ty,
    (method, trait_name): (&str, &str),
    want: &FnSig,
    got: &FnSig,
) {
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
    if !got.entry_point {
        return clauses_within(cx, me, &ceiling, want, got);
    }
    // A handler says of the program's statics what no library can: whoever calls what may run it reads
    // that of the handler (`steps/ties/calls.rs`, spec §3.1).
    let mut of_args = got.clone();
    of_args.kills.retain(|p| {
        p.module.is_empty()
            && (p.root.name == "self" || got.params.iter().any(|x| x.name == p.root.name))
    });
    clauses_within(cx, me, &ceiling, want, &of_args);
}

/// An override's clauses promise no more than the method it overrides (spec §6.7, §7.3,
/// T-0238): a call through a `&Base` is compiled against the base's signature, clauses and
/// all, so a kill, a send or a result's place the base does not name would go unseen by the
/// caller, which reads freed memory after it. By the trait rule's measure, parameter by
/// position. An override that promises less is fine.
fn clauses_within_base(
    cx: &mut Ctx,
    (own, me): (SymbolId, &str),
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
    let args = cx.table.type_params(own).iter().map(|p| Ty::Param(p.param.clone())).collect();
    clauses_within(cx, &Ty::Named { sym: own, args }, &ceiling, want, got);
}

/// Each clause of `got` within `want`'s, as [`clauses_within_trait`] says, reported in the
/// words of `ceiling`. `of` is the type whose method `got` is.
fn clauses_within(cx: &mut Ctx, of: &Ty, ceiling: &Ceiling, want: &FnSig, got: &FnSig) {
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
    let names = |s: &FnSig| -> Arc<[String]> {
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
        .map(|mutable| Ty::Ref { mutable, inner: Arc::new(Ty::SelfTy) })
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
    if mine.results_within(&theirs, &params) {
        // What a method lends of its own struct's by a trait is seen where the struct is given for the
        // trait (`ties::lends_by_a_trait`). Another parameter's may be named, and so may a base's.
        let found =
            crate::ties::lends_its_own(&cx.table, &mine, &theirs, &crate::ties::with_self(of, got));
        if let Some((path, owner)) = found.filter(|(path, _)| {
            let by_a_trait = code == codes::IMPL_CLAUSE_WIDER && path.root.name == "self";
            !by_a_trait && !crate::ties::is_of_a_view(&cx.table, &want.ret)
        }) {
            let (own, path) = (cx.res.symbol(owner).name.clone(), dz_ast::dump::tie_path_str(path));
            let allowed = listed(&want.ret_ties);
            report(
                cx,
                got.span,
                format!("{me}'s result may point into `{path}`, which is `{own}`'s own"),
                "its result ends with the view struct",
                format!(
                    "{them} says its result is in {allowed}, and a view struct stands for what it views: a call \
                     through {through} keeps the result when the `{own}` is gone. Have the \
                     `{own}` view what it lends, or lend it by a method of its own (spec §6.7)"
                ),
            );
        }
    }
    // `sends` and an owned result's `in … @home` (D-0097) are promises too: a call through
    // the trait, or through a bound, places what it hands the method and keeps what comes
    // back by the trait's clauses alone, so an implementation's may say no more (T-0202).
    // One pair or one home of the implementation's at a time, so the report names it.
    let only = |sends: &[dz_ast::Send], homes: &[dz_ast::TiePath]| FnKills::Known {
        names: names(got),
        results: Arc::from([]),
        paths: Arc::from([]),
        statics: got.statics.clone().into(),
        sends: sends.into(),
        homes: homes.into(),
        lends: Arc::from([]),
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
        // One that names no type was reported where it is written.
        if !g.ty.mentions_error() && (w.ty != g.ty || !same_promises(&cx.table, &w.ty, &g.ty)) {
            let (wn, gn) = (type_name(cx.res, &w.ty), type_name(cx.res, &g.ty));
            return Some(format!("parameter {} is `{gn}`, but the trait declares `{wn}`", i + 1));
        }
    }
    let known = !got.ret.mentions_error();
    if known && (want.ret != got.ret || !same_promises(&cx.table, &want.ret, &got.ret)) {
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

/// Whether two types that are the same one promise the same of every function type in them.
fn same_promises(table: &crate::TypeTable, a: &Ty, b: &Ty) -> bool {
    ty::same_clauses(a, b) && !crate::ties::lends_apart(table, a, b)
}
