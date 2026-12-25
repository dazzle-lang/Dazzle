//! Declarations: which checks each item gets, a type's members among them (spec §7).

use super::*;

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
            let before = cx.diags.len();
            let mut body = Body::new(cx, None, Ty::Void, BodyOwner::Const(sym), c.value.span);
            let checked = body.expr(&c.value, Some(&declared));
            // `const LIMIT = limit()`: a value whose type only checking it finds, which is after
            // every use of the constant needed it. It was an error no one was told of (T-0840).
            if declared.is_error() && c.ty.is_none() && body.cx.diags.len() == before {
                let ty = body.subst(&checked.ty).defaulted();
                if !ty.is_wildcard() {
                    const_needs_type(body.cx, c, &ty);
                }
            }
            if !declared.is_error() {
                body.expect(&declared, &checked.ty, c.value.span);
                // Converted in the constant's own function, as a field's default is.
                if crate::lift::converts(&declared, &checked.ty) {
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
                if crate::lift::converts(&declared, &checked.ty) {
                    body.hir.set_ret(declared);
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
            // A type the trait chooses itself meets the bounds it writes beside it (spec §8.5).
            let own = cx.table.type_params(sym).iter().map(ParamDef::as_arg).collect();
            let own = TraitRef { trait_sym: sym, args: own, span: t.name.span };
            for chosen in cx.table.assoc_decls.get(&sym).cloned().unwrap_or_default() {
                cx.check_assoc_choice(&own, &chosen, &chosen);
            }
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
                    if crate::lift::converts(&expected, &checked.ty) {
                        body.hir.set_ret(expected.clone());
                    }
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
pub(super) fn function_body(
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
                    if crate::lift::converts(&declared, &checked.ty) {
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
                    if crate::lift::converts(&expected, &checked.ty) {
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
                    let built = |t: &Ty| has_default_built(cx, t, Some(sym));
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
                // Its clause as it was collected, held to what any other's is (spec §6.7): it was
                // left out here, so one that named nothing was found by the ownership check, which
                // could not say why (T-1226).
                let said = cx.table.struct_sig(sym).and_then(|s| s.ctors.get(*ctors)).cloned();
                let (tie_keys, statics, kills, kills_span) = said
                    .map(|s| (s.tie_keys, s.statics, s.kills, s.kills_span))
                    .unwrap_or_default();
                let sig = FnSig {
                    tie_keys,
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
                    statics,
                    vis: m.vis,
                    span: f.name.span,
                    generics: Vec::new(),
                    has_body: f.body.is_some(),
                    ret_ties: Vec::new(),
                    kills,
                    kills_span,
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

/// `const NAME = value` whose value does not say its type by itself (spec §7.1).
fn const_needs_type(cx: &mut Ctx, c: &dz_ast::ConstDecl, ty: &Ty) {
    let (name, shown) = (&c.name.name, cx.name_of(ty));
    let at = Span { start: c.name.span.end, end: c.name.span.end };
    let edit = dz_diag::Edit { file: cx.file, span: at, text: format!(": {shown}") };
    cx.diags.push(
        dz_diag::Diagnostic::error(
            codes::NO_CONTEXT_FOR_LITERAL,
            format!("`{name}` needs its type written"),
        )
        .at(cx.file, c.name.span, "no type")
        .with_help(format!(
            "a constant takes its type from its value only where that is made of literals, `as` \
             and other constants: write `const {name}: {shown} = …` (spec §7.1)"
        ))
        .with_suggestion("write its type", vec![edit]),
    );
}

/// Whether `e` is a whole number, with a `-` or without, past what any integer type holds.
fn past_any_integer(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(text) => {
            crate::int_literal_has_digits(text) && crate::parse_int_literal(text).is_none()
        }
        ExprKind::Unary { op: dz_ast::UnaryOp::Neg, operand } => past_any_integer(operand),
        _ => false,
    }
}

fn check_enum(cx: &mut Ctx, it: &Item, e: &EnumDecl) {
    let Some(sym) = cx.symbol_of(it) else { return };
    let backing = match cx.table.get(sym) {
        Some(ItemSig::Enum { backing, .. }) => *backing,
        _ => IntTy::I32,
    };
    let (lo, hi) = backing.range(cx.ws.target.pointer_bits());
    // What the next variant is with no `= n`: one more than the one before (spec §7.4), or
    // `None` after one whose value was an error.
    let mut next = Some(0i128);
    for v in &e.variants {
        let Some(value) = &v.value else {
            if let Some(n) = next.filter(|n| *n > hi) {
                let (name, shown) = (backing.name(), &v.name.name);
                cx.error_help(
                    codes::LITERAL_OUT_OF_RANGE,
                    v.name.span,
                    format!("`{shown}` is {n}, which does not fit in `{name}`"),
                    format!("one more than the one before, outside the range of `{name}`"),
                    format!(
                        "valid values are {lo} to {hi}: give `{shown}` a value of its own, or \
                         the enum a wider type (spec §7.4)"
                    ),
                );
                next = None;
            }
            next = next.map(|n| n + 1);
            continue;
        };
        let written = const_int_literal(value);
        next = written.filter(|n| (lo..=hi).contains(n)).map(|n| n + 1);
        if written.is_none() && past_any_integer(value) {
            let name = backing.name();
            cx.error_help(
                codes::LITERAL_OUT_OF_RANGE,
                value.span,
                format!("this value does not fit in `{name}`"),
                format!("outside the range of `{name}`"),
                format!("valid values are {lo} to {hi}"),
            );
            continue;
        }
        let Some(n) = written else {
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
