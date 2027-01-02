//! A name used as a value: a local, an item, a method (spec §3.3).

use super::*;

impl Body<'_, '_> {
    pub(super) fn path_symbol(&self, p: &Path) -> Option<SymbolId> {
        self.path_head(p).map(|(sym, _)| sym)
    }

    /// The symbol a path leads to before its members, and how many segments reaching it
    /// took: one for a name in scope, two through a module alias, and one more for each
    /// C++ namespace walked through on the way (spec §15.2).
    pub(super) fn path_head(&self, p: &Path) -> Option<(SymbolId, usize)> {
        // Modules first — `rl::shapes::Rectangle` through a public dependency (spec §3.2) —
        // then `Layer::Ui`, whose leading segment is a type in scope. Without the second the
        // path resolved to nothing and, because "nothing" types as `Ty::Error`, it was
        // accepted in silence rather than reported (spec §3.3).
        let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
        // `Self::new()` in a type is the type's own, as `Node::new()` is (spec §7.3, T-0993). In a
        // trait `Self` is whatever implements it, and has the trait's functions alone.
        if names.first() == Some(&"Self") {
            let sym = self.subst(&Ty::SelfTy).named()?;
            let kind = self.cx.res.symbol(sym).kind;
            let own = matches!(kind, SymbolKind::Struct | SymbolKind::Union | SymbolKind::Enum);
            return own.then_some((sym, 1));
        }
        self.cx.res.path_item(self.cx.module, self.cx.file, &names)
    }

    /// The type arguments `seg` gives the type `owner`: written, or its parameters in scope, or
    /// those of `Self`, which in an `impl` for `Buffer<i32>` are not the declaration's.
    pub(super) fn owner_args(&mut self, owner: SymbolId, seg: &PathSegment) -> Vec<Ty> {
        if seg.name.name == "Self" {
            if let Ty::Named { sym, args } = self.subst(&Ty::SelfTy) {
                if sym == owner {
                    return args;
                }
            }
        }
        self.cx.type_args(owner, seg)
    }

    pub(super) fn path_expr(&mut self, p: &Path, e: &Expr, expected: Option<&Ty>) -> Checked {
        let Some(first) = p.segments.first() else {
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };
        if let Some(p) = self.field_type_path(p) {
            return self.path_expr(&p, e, expected);
        }

        // `T::is_trivially_copyable`, `i32::size`, `Vec3::is_copyable` — a compile-time
        // query about a type rather than a path to a value (spec §5.5).
        // A type in another module answers as well: `c::Event::size` (T-1100).
        if let [head @ .., last] = p.segments.as_slice() {
            if let Some(end) = head.last().map(|s| s.span.end as usize) {
                let head =
                    Path { span: Span::new(p.span.start as usize, end), segments: head.to_vec() };
                if let Some((ty, kind)) = self.path_type_query(&head, &last.name) {
                    return self.mk(e, ty, kind);
                }
            }
        }

        // A local wins over everything for a bare name.
        if p.segments.len() == 1 {
            if let Some(l) = self.local(&first.name.name).cloned() {
                let kind = match l.slot {
                    Slot::Local(id) => {
                        if let Some(t) = self.literal_typed.get_mut(&(self.at, id)) {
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
                    Slot::Field(i) => return self.field_alone(e, i),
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
            // Only meaningful when called, which `call` handles before reaching here. A
            // function of the program's own with the name is the program's (T-0839).
            if dz_resolve::BUILTIN_FNS.contains(&first.name.name.as_str())
                && self.path_head(p).is_none()
            {
                let name = &first.name.name;
                self.cx.error_help(
                    codes::NOT_CALLABLE,
                    first.name.span,
                    format!("`{name}` is built in, and is not a value"),
                    "only called",
                    format!(
                        "the compiler writes `{name}` where it is called, so there is no function \
                         to point at: call it, or write a function that does"
                    ),
                );
                return self.mk(e, Ty::Error, hir::ExprKind::Error);
            }
            // `cstr("x")`, `i32(3)`: a builtin type is not a function, and conversion is
            // `as` (spec §10.6). Without this the name went silently wrong, and the only
            // message left was a later one about whatever consumed the result.
            let name = first.name.name.as_str();
            // `Error("…")` is `std`'s struct and is in scope as a built-in type is, so nothing
            // else says it is no function (T-1082).
            let error = name == "Error" && self.path_head(p).is_none();
            if error || crate::builtin_type(name).is_some() {
                let help = if error {
                    "a function fails with `return error(\"…\")`, with a small `e` (spec §9.1)"
                        .to_owned()
                } else if name == "SourceLocation" {
                    "take one with `#location` (spec §12.7)".to_owned()
                } else if name == "cstr" {
                    "a string literal is a `cstr` wherever one is wanted, or write `\"…\" as cstr` \
                     (spec §5.3)"
                        .to_owned()
                } else {
                    // Only what `as` does make (spec §10.6): the help sent `bool(x)` to a cast
                    // that is refused (T-1503).
                    match name {
                        "Self" => "make one with its fields, `Self { … }`, or with a \
                                   constructor, by the type's own name (spec §7.3)"
                            .to_owned(),
                        "bool" => "compare, which gives a `bool`: `x != 0`".to_owned(),
                        "char" => "a `u8` converts with `as`, `b as char`; for a wider integer, \
                                   `char::from_u32(n)` is a `char?` (spec §10.6)"
                            .to_owned(),
                        "str" => "text is borrowed from what owns it: `s.as_str()` of a `String`, \
                                  `str::from_utf8(bytes)` of bytes (spec §5.3)"
                            .to_owned(),
                        "void" => "a function that returns nothing has no value".to_owned(),
                        _ => format!("convert with `as`: `x as {name}` (spec §10.6)"),
                    }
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
            // Only a module: a name nothing declares may be a binding whose own mistake was told.
            let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
            if self.cx.res.module_prefix(self.cx.file, &names).is_some() {
                self.not_a_value(p, e.span, "a module");
            } else if names.len() == 1 && self.cx.param_in_scope(names[0]).is_some() {
                self.not_a_value(p, e.span, "a type parameter");
            }
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };
        let symbol_kind = self.cx.res.symbol(sym).kind;

        // `Type::Variant`, `module::Type::Variant`, `header::ns::Type::Variant`
        let tail = &p.segments[used.min(p.segments.len())..];

        if let Some(seg) = tail.first() {
            let (ty, kind) = self.assoc_item(sym, seg, p, expected);
            if matches!(kind, hir::ExprKind::Error) {
                // A trait's method, say, which only a call has a use for.
                self.not_a_value(p, seg.name.span, "a member that is only called");
            }
            return self.mk(e, ty, kind);
        }

        let (ty, kind) = match symbol_kind {
            SymbolKind::Fn => {
                match self.cx.table.get(sym).cloned() {
                    Some(ItemSig::Fn(sig)) => {
                        let seg = &p.segments[used.clamp(1, p.segments.len()) - 1];
                        let vouched = self.unsafe_depth > 0;
                        self.cx.no_event_value(&sig.generics, e.span, vouched);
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
                                ret: Arc::new(self.value_ret(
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
                                is_unsafe: value_unsafe(&sig),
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
                        // And it is a float where one is wanted, as `5` is (spec §2.5).
                        Some(Ty::Float(f)) => (Ty::Float(f), hir::ExprKind::Const(sym)),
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
                        // It is of the type wanted, as the literal is: left untyped, it was
                        // an `i32` once checking was done, and `0xFFFFFFFF` was -1 (T-0949).
                        Some(t @ Ty::Int(_)) => (t, hir::ExprKind::Const(sym)),
                        _ => (Ty::IntLit, hir::ExprKind::Const(sym)),
                    }
                }
                Some(ItemSig::Const(Ty::FloatLit)) => {
                    let t = match expected.map(|t| self.subst(t)) {
                        Some(t @ Ty::Float(_)) => t,
                        _ => Ty::FloatLit,
                    };
                    (t, hir::ExprKind::Const(sym))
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
            _ => {
                let what = match symbol_kind {
                    SymbolKind::Namespace => format!("a {}", self.cx.res.describe(sym)),
                    _ => symbol_kind.describe_a(),
                };
                self.not_a_value(p, e.span, &what);
                (Ty::Error, hir::ExprKind::Error)
            }
        };
        self.mk(e, ty, kind)
    }

    /// The constant or function `name` that `owner` has from a base alone, by which base.
    fn inherited_member(&self, owner: SymbolId, name: &str) -> Option<(SymbolId, &'static str)> {
        let bases = self.cx.table.with_bases(owner);
        let constant = bases.into_iter().find(|s| {
            let sig = self.cx.table.struct_sig(*s);
            sig.is_some_and(|s| s.consts.iter().any(|c| c.name == *name))
        });
        let found = match constant {
            Some(by) => (by, "constant"),
            None => (self.cx.table.method_owner(owner, name)?, "function"),
        };
        (found.0 != owner).then_some(found)
    }

    /// `Bag.new()`: a type's own function, called with the `.` of a value (spec §3.3, T-1245).
    pub(super) fn type_with_a_dot(&mut self, base: &Expr, name: &Ident) -> bool {
        let ExprKind::Path(p) = &base.kind else { return false };
        if p.segments.len() == 1 && self.local(&p.segments[0].name.name).is_some() {
            return false;
        }
        let Some((sym, _)) = self.path_head(p) else { return false };
        let kind = self.cx.res.symbol(sym).kind;
        if !matches!(kind, SymbolKind::Struct | SymbolKind::Union | SymbolKind::Enum)
            || !self.is_associated_fn(sym, &name.name)
        {
            return false;
        }
        if self.cx.untold(base.span) {
            let shown =
                p.segments.iter().map(|s| s.name.name.as_str()).collect::<Vec<_>>().join("::");
            let (file, name) = (self.cx.file, name.clone());
            let dot = Span { start: base.span.end, end: name.span.start };
            self.cx.diags.push(
                Diagnostic::error(
                    codes::NOT_CALLABLE,
                    format!("`{shown}` is {}, not a value", kind.describe_a()),
                )
                .at(file, base.span, "a value is wanted here")
                .with_help(format!(
                    "`{n}` takes no `self`, so it is called through the type: `{shown}::{n}(…)` \
                     (spec §3.3)",
                    n = name.name
                ))
                .with_fix(
                    format!("write `{shown}::{}`", name.name),
                    vec![dz_diag::Edit { file, span: dot, text: "::".to_owned() }],
                ),
            );
        }
        true
    }

    /// `let p = Player`: a path to `what`, a type or a module, where a value is wanted (spec
    /// §3.3, T-0839).
    fn not_a_value(&mut self, p: &Path, span: Span, what: &str) {
        if !self.cx.untold(span) {
            return;
        }
        let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
        let shown = names.join("::");
        let sig = self.path_head(p).and_then(|(sym, _)| self.cx.table.get(sym));
        let help = match sig {
            Some(ItemSig::Struct(s)) if s.ctors.is_empty() => format!(
                "a value of it is made with a literal, `{shown}{{ … }}`: it has no constructor \
                 (spec §7.3)"
            ),
            Some(ItemSig::Struct(_)) => format!(
                "a value of it is made with a literal, `{shown}{{ … }}`, or by calling its \
                 constructor, `{shown}(…)` (spec §7.3)"
            ),
            Some(ItemSig::Enum { variants, .. } | ItemSig::Union { variants, .. }) => {
                let first = variants.first().map_or("…", |v| v.name.as_str());
                format!(
                    "a value of it is one of its variants, `{shown}::{first}` (spec §7.4, §7.5)"
                )
            }
            _ => format!(
                "`{shown}` holds no value of its own; what is in it is written `{shown}::name`"
            ),
        };
        // `stat(…)`, which C has beside `struct stat` (spec §15.2, T-1191).
        let head = self.path_head(p).map(|(sym, _)| sym);
        let other = head.and_then(|t| Some((t, *self.cx.res.behind_type.get(&t)?)));
        let help = match other {
            Some((ty, other)) => {
                let (name, other) = (&self.cx.res.symbol(ty).name, self.cx.res.symbol(other));
                // As a recipe names it, `"q::info"`.
                let path = self.cx.res.cpp_path(ty).unwrap_or(name).trim_start_matches("::");
                let key = match path.contains("::") {
                    true => format!("\"{path}\""),
                    false => path.to_owned(),
                };
                let tag = match self.cx.table.get(ty) {
                    Some(ItemSig::Struct(s)) if s.is_union => "union",
                    Some(ItemSig::Enum { .. }) => "enum",
                    _ => "struct",
                };
                format!(
                    "the header has {} `{name}` too, and the name is the type's: give the other \
                     one of its own in the recipe, `rename = {{ {key} = \"{name}_\" }}`; the \
                     type is `\"{tag} {path}\"` there (spec §15.1)",
                    other.kind.describe_a()
                )
            }
            None => help,
        };
        self.cx.error_help(
            codes::NOT_CALLABLE,
            span,
            format!("`{shown}` is {what}, not a value"),
            "a value is wanted here",
            help,
        );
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
        if symbol.member(&seg.name.name).is_none() {
            if let Some((by, what)) = self.inherited_member(owner, &seg.name.name) {
                self.a_base_declares(owner, by, &seg.name, what);
                return (Ty::Error, hir::ExprKind::Error);
            }
        }
        if symbol.path_member(&seg.name.name).is_none()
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
        let method = &seg.name.name;
        let item = self.cx.table.get(owner);
        // A constant's or a variant's name, declared twice, is still that one's.
        let taken = match item {
            Some(ItemSig::Struct(s)) => s.consts.iter().any(|c| c.name == *method),
            Some(ItemSig::Union { variants, .. }) => variants.iter().any(|v| v.name == *method),
            Some(ItemSig::Enum { variants, .. }) => variants.iter().any(|v| v.name == *method),
            _ => false,
        };
        let is_method = !taken
            && self.cx.table.methods_sig(owner).is_some_and(|s| s.overloads.contains_key(method));
        match item {
            // A method as a value, `Dir::is_north` (spec §7.3).
            Some(ItemSig::Struct(_) | ItemSig::Union { .. } | ItemSig::Enum { .. })
                if is_method =>
            {
                let at = path.segments.iter().position(|s| std::ptr::eq(s, seg)).unwrap_or(0);
                let owner_seg = at.checked_sub(1).and_then(|i| path.segments.get(i));
                self.method_value(owner, owner_seg, seg, expected)
            }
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
                // One constant whatever the type is given, but the type named still has to be one.
                let at = path.segments.iter().position(|s| std::ptr::eq(s, seg)).unwrap_or(0);
                let named = at.checked_sub(1).and_then(|i| path.segments.get(i));
                if let Some(named) = named.filter(|s| !s.generics.is_empty()) {
                    self.owner_args(owner, named);
                }
                (c.ty, hir::ExprKind::AssocConst { owner, name: c.name })
            }
            Some(ItemSig::Union { variants, .. }) => {
                match variants.iter().position(|v| v.name == seg.name.name) {
                    Some(index) => {
                        let args = self.variant_args(path, owner, expected, None);
                        // `ButtonState::Idle` with no braces is `Idle{}`: a payload is built
                        // from its defaults, and a field without one is missing. It was left
                        // unwritten, and a `Box` in it dropped as whatever was there (T-0792).
                        let kind =
                            self.union_variant_literal(owner, &args, index, &[], seg.name.span);
                        (Ty::Named { sym: owner, args }, kind)
                    }
                    None => (Ty::Error, hir::ExprKind::Error),
                }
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
            Some(s) if generic => self.owner_args(owner, s),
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
                inner: Arc::new(Ty::Named { sym: owner, args: owner_args.clone() }),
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
        self.cx.no_event_value(&value_sig.generics, seg.span, self.unsafe_depth > 0);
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
            ret: Arc::new(self.value_ret(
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
            is_unsafe: value_unsafe(&sig),
            view: false,
        };
        (ty, hir::ExprKind::MethodItem { owner, owner_args, name, method_args })
    }

    /// Check a struct literal and build its node. Values come back in *declaration*
    /// order, with `None` where the field's declared default applies, so no consumer has
    /// to consult the declaration to know what order to emit initialisers in.
    /// Building a value of a type with a body-less `virtual fn`: there is nothing for the
    /// vtable slot to point at, so no such value can exist (spec §7.3, 18.32).
    pub(super) fn refuse_abstract(&mut self, sym: SymbolId, span: Span) {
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

    /// Is this checked expression known while compiling: a literal, a `const`, or operators
    /// and casts over those?
    pub(super) fn is_constant(&self, id: hir::ExprId) -> bool {
        match self.hir.kind(id) {
            hir::ExprKind::Int(_)
            | hir::ExprKind::Float(_)
            | hir::ExprKind::Bool(_)
            | hir::ExprKind::Char(_)
            | hir::ExprKind::Str(_)
            | hir::ExprKind::Const(_)
            | hir::ExprKind::AssocConst { .. }
            | hir::ExprKind::EnumVariant { .. } => true,
            hir::ExprKind::Unary { operand, .. } | hir::ExprKind::Cast { operand, .. } => {
                self.is_constant(*operand)
            }
            hir::ExprKind::Binary { lhs, rhs, .. } => {
                self.is_constant(*lhs) && self.is_constant(*rhs)
            }
            // `SEED.wrapping_mul(31)`, the sum that is meant to wrap (spec §5.1).
            hir::ExprKind::Call { callee: hir::Callee::Method { recv, owner, name, .. }, args } => {
                let recv = match self.hir.kind(*recv) {
                    hir::ExprKind::Ref { place, .. } => *place,
                    _ => *recv,
                };
                crate::constants::WRAPPING.contains(&name.as_str())
                    && self.cx.table.prelude_trait_named("Integer") == Some(*owner)
                    && self.is_constant(recv)
                    && args.iter().all(|a| self.is_constant(*a))
            }
            _ => false,
        }
    }

    /// What a `static` may start as: a constant, `null`, `none`, or a struct, array, tuple or
    /// variant literal of those (spec §7.7). A struct literal's omitted fields take their
    /// declared defaults, which are themselves checked where they are declared.
    pub(super) fn is_static_initialiser(&self, id: hir::ExprId) -> bool {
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
            // `[1, 2, 3]` for a list, or `List([1, 2, 3])`: built then too (spec §14.2).
            hir::ExprKind::Block(b) => self
                .hir
                .literal_elements(*b, collections::MADE)
                .is_some_and(|xs| xs.iter().all(|x| self.is_static_initialiser(*x))),
            _ => false,
        }
    }

    /// What a constant declared in a type may be: anything a `static` may start as, or the
    /// address of a static, bare or in a block (spec §7.3).
    pub(super) fn is_assoc_const_value(&self, id: hir::ExprId) -> bool {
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
    pub(super) fn static_root(&mut self, e: &Expr) -> Option<SymbolId> {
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
}

/// Whether calling a function through a value of it needs `unsafe`, which its type then says
/// (spec §5.4, D-0235): one whose own call does, and an imported one with something of its own
/// checked at each call, which a call through a value cannot see. That is text C may keep, a
/// pointer it frees and one it says is never null (spec §15.1, §15.2).
fn value_unsafe(sig: &FnSig) -> ty::Unsafe {
    let checked = sig.params.iter().any(|p| p.frees || p.nonnull);
    ty::Unsafe(sig.is_unsafe || sig.text_unsafe.is_some() || checked)
}
