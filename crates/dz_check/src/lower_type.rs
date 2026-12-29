//! A type as it is written, made the `Ty` it means (spec §5).

use super::*;
use crate::bounds::Given;

impl<'a> Ctx<'a> {
    /// Lower a written type, refusing an imported handle anywhere a value of it would have
    /// to exist: its header never defines it, so nothing here knows its size (spec §15.2,
    /// §18.40). Behind a pointer — which is how a C library hands one out — it is fine.
    pub(crate) fn lower_type(&mut self, t: &Type) -> Ty {
        self.lower_checked_type(t, false)
    }

    /// [`Self::lower_type`], where `behind_handle` says `t` is the argument of a `Box`, an
    /// `Rc` or a `Weak` ([`Self::is_prelude_handle`]), which may
    /// itself be abstract ([`Self::abstract_by_value`]).
    pub(crate) fn lower_checked_type(&mut self, t: &Type, behind_handle: bool) -> Ty {
        let ty = self.lower_type_inner(t);
        // An abstract type has a method with no body, so a value of it would have nothing
        // to call. Behind a reference or a pointer it is exactly what `virtual` is for
        // (spec §7.3, 18.32). Checked here, as a handle's by-value use is, so C++ never
        // has to report it — a C++ error in generated code is a compiler bug (invariant 7).
        // A `Box`, an `Rc` or a `Weak` holds its value behind a pointer and drops it as the
        // type it was made as, so one of an abstract base is what one of a derived type
        // converts to (spec §7.3, §14.5, D-0064, D-0104; T-0232).
        let by_value = match &ty {
            Ty::Named { .. } if behind_handle => None,
            _ => self.abstract_by_value(&ty),
        };
        if let Some(sym) = by_value {
            if let Some((owner, method)) = self.table.abstract_method(sym) {
                let name = self.res.symbol(sym).name.clone();
                let owner = self.res.symbol(owner).name.clone();
                self.error_help(
                    codes::ABSTRACT_TYPE,
                    t.span,
                    format!("`{name}` is abstract, so there is no value of it"),
                    "abstract type by value",
                    format!(
                        "`{owner}::{method}` is a `virtual fn` with no body — write \
                         `&{name}` or `^{name}` and pass a type that overrides it \
                         (spec §7.3)"
                    ),
                );
            }
        }
        if self.refuse_trait_value(&ty, t.span, behind_handle) {
            return Ty::Error;
        }
        if let Some(sym) = self.opaque_by_value(&ty) {
            let name = self.res.symbol(sym).name.clone();
            let why = self.why_handle(sym);
            self.error_help(
                codes::OPAQUE_BY_VALUE,
                t.span,
                match &why {
                    Some(why) => format!("`{name}` is only a handle here: {why}"),
                    None => format!("`{name}` has no definition in its header"),
                },
                "its size is unknown here",
                match why {
                    Some(_) => format!(
                        "write `^{name}` or `^mut {name}`, and reach its members through \
                         functions of your own in a C or C++ file the recipe's `sources` build \
                         (spec §15.2, §15.6)"
                    ),
                    None => format!(
                        "the header only declares `{name}`, so it is a handle: write `^{name}` \
                         or `^mut {name}` and let the library make one (spec §15.2)"
                    ),
                },
            );
        }
        ty
    }

    /// A trait where a value's type is wanted. A trait is held only by a reference or a pointer,
    /// which carries the table of its functions (spec §7.6); a `Box`, an `Rc` or a `Weak` of one
    /// would own what it points at, and is not built yet (§14.5, D-0062). The C had no type for
    /// either (T-1202).
    fn refuse_trait_value(&mut self, ty: &Ty, span: Span, behind_handle: bool) -> bool {
        let Some(sym) = self.trait_by_value(ty) else { return false };
        let name = self.res.symbol(sym).name.clone();
        if behind_handle && matches!(ty, Ty::Named { .. }) {
            self.error_help(
                codes::CODEGEN_UNSUPPORTED,
                span,
                format!("a `Box`, `Rc` or `Weak` of the trait `{name}` is not built yet"),
                "a trait",
                format!(
                    "own the values as one type: a `union` of the types that are `{name}`, or a \
                     struct with `virtual` methods that they inherit from, `Box<Base>`; and lend \
                     them as `&{name}`, or a `List<&{name}>` of them (spec §7.6, §14.5)"
                ),
            );
        } else {
            self.error_help(
                codes::ABSTRACT_TYPE,
                span,
                format!("`{name}` is a trait, so there is no value of it"),
                "a trait by value",
                format!(
                    "write `&{name}` for any value that is `{name}`, or take its type as a \
                     parameter, `T: {name}` (spec §7.6)"
                ),
            );
        }
        true
    }

    /// The first trait inside `t` that no reference or pointer is to. Not inside a type
    /// argument, as [`Self::abstract_by_value`] says.
    fn trait_by_value(&self, t: &Ty) -> Option<SymbolId> {
        let is_trait = |s: SymbolId| self.res.symbol(s).kind == dz_resolve::SymbolKind::Trait;
        match t {
            Ty::Named { sym, .. } => is_trait(*sym).then_some(*sym),
            Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } | Ty::Ref { inner, .. } => {
                match &**inner {
                    Ty::Named { .. } => None,
                    inner => self.trait_by_value(inner),
                }
            }
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => {
                self.trait_by_value(elem)
            }
            Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => self.trait_by_value(i),
            Ty::Tuple(parts) => parts.iter().find_map(|p| self.trait_by_value(p)),
            Ty::Fn { params, ret, .. } => {
                params.iter().chain(std::iter::once(&**ret)).find_map(|p| self.trait_by_value(p))
            }
            _ => None,
        }
    }

    /// The first abstract struct inside `t` that is not behind a pointer or a reference.
    /// Same shape as [`Ctx::opaque_by_value`], and for the same reason: both are types
    /// that exist only to be pointed at (spec §7.3, §15.2). Not inside a type argument:
    /// each is lowered, and checked, where it is written ([`Ctx::type_args`]), and looking
    /// again from every type around it reported one mistake once for each,
    /// `Box<List<Shape>>` three times.
    fn abstract_by_value(&self, t: &Ty) -> Option<SymbolId> {
        match t {
            Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. } => None,
            Ty::Named { sym, .. } if self.table.abstract_method(*sym).is_some() => Some(*sym),
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } => self.abstract_by_value(elem),
            Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => self.abstract_by_value(i),
            Ty::Tuple(parts) => parts.iter().find_map(|p| self.abstract_by_value(p)),
            Ty::Fn { params, ret, .. } => {
                params.iter().chain(std::iter::once(&**ret)).find_map(|p| self.abstract_by_value(p))
            }
            _ => None,
        }
    }

    /// Whether `sym` is one of `std`'s handles to a value they hold behind a pointer, and
    /// which a handle to a derived type converts to: `Box`, `Rc` and `Weak` (spec §14.5,
    /// D-0064, D-0104). Its argument may be abstract (T-0232).
    pub(crate) fn is_prelude_handle(&self, sym: SymbolId) -> bool {
        let symbol = self.res.symbol(sym);
        symbol.module == self.res.prelude && matches!(symbol.name.as_str(), "Box" | "Rc" | "Weak")
    }

    /// Why the import left out the value of the handle `sym`, which its header does define.
    pub(crate) fn why_handle(&self, sym: SymbolId) -> Option<String> {
        let s = self.res.symbol(sym);
        let at = dz_resolve::LeftOutIn::Module(s.module);
        self.res.left_out(at, &s.name).map(|(why, _)| why.to_owned())
    }

    /// The first imported handle inside `t` that is not behind a pointer, if there is one.
    fn opaque_by_value(&self, t: &Ty) -> Option<SymbolId> {
        match t {
            // Behind a pointer is where a handle belongs, and a reference is what `or`
            // makes of that pointer — no more a value of it than the pointer was.
            Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. } => None,
            Ty::Named { sym, .. } if self.table.is_opaque(t) => Some(*sym),
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } => self.opaque_by_value(elem),
            Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => self.opaque_by_value(i),
            Ty::Tuple(parts) => parts.iter().find_map(|p| self.opaque_by_value(p)),
            Ty::Named { args, .. } => args.iter().find_map(|a| self.opaque_by_value(a)),
            Ty::Fn { params, ret, .. } => {
                params.iter().chain(std::iter::once(&**ret)).find_map(|p| self.opaque_by_value(p))
            }
            _ => None,
        }
    }

    /// A spelling of text that is no longer one, `DZ0575`, with the edit that respells it:
    /// `edit` replaces `at` (spec §5.3, D-0093).
    fn str_spelling(&mut self, at: Span, wrote: &str, wanted: &str, why: &str) {
        let d = Diagnostic::error(codes::STR_NOT_BORROWED, format!("`{wrote}` is not a type"))
            .at(self.file, at, format!("write `{wanted}`"))
            .with_help(format!("{why} (spec §5.3)"));
        let d = match self.written_fix(at, wrote, wanted) {
            Some(edit) => d.with_fix(format!("write `{wanted}`"), vec![edit]),
            None => d,
        };
        self.diags.push(d);
    }

    /// A C string spelled as a value, `DZ0578`, respelled as `wanted` (spec §5.3, T-0112).
    fn cstr_spelling(&mut self, at: Span, wrote: &str, wanted: &str) {
        let d = Diagnostic::error(codes::CSTR_NOT_BORROWED, format!("`{wrote}` is not a type"))
            .at(self.file, at, format!("write `{wanted}`"))
            .with_help(
                "a C string is borrowed from what owns it, so it is written as a reference: \
                 `&cstr`; a literal's is `const &cstr`, and C's own pointer `^cstr` (spec §5.3, \
                 §15.2)",
            );
        let d = match self.written_fix(at, wrote, wanted) {
            Some(edit) => d.with_fix(format!("write `{wanted}`"), vec![edit]),
            None => d,
        };
        self.diags.push(d);
    }

    /// A slice spelled as a value, `DZ0577`, with the edit that respells it as `wanted`:
    /// the whole type is rewritten, so the edit is offered only where the source is
    /// written in this file, not a macro's expansion (spec §5.3, T-0110).
    fn slice_spelling(&mut self, at: Span, mutable: bool, wanted: &str) {
        let wrote = self
            .map
            .try_get(self.file)
            .and_then(|f| f.text().get(at.start as usize..at.end as usize).map(str::to_owned));
        let shown = wrote.clone().unwrap_or_else(|| wanted.trim_start_matches('&').to_owned());
        let d = Diagnostic::error(codes::SLICE_NOT_BORROWED, format!("`{shown}` is not a type"))
            .at(self.file, at, format!("write `{wanted}`"))
            .with_help(if mutable {
                "a slice is borrowed from what owns its elements, so it is written as a \
                 reference, and the reference says it may write them (spec §5.3)"
            } else {
                "a slice is borrowed from what owns its elements, so it is written as a \
                 reference (spec §5.3)"
            });
        // Only where the type is written out, `[]` and all, in this file.
        let d = match wrote {
            Some(w)
                if w.trim_start().starts_with("[]")
                    || w.starts_with("&[]")
                    || w.starts_with("const") =>
            {
                d.with_fix(
                    format!("write `{wanted}`"),
                    vec![Edit { file: self.file, span: at, text: wanted.to_owned() }],
                )
            }
            _ => d,
        };
        self.diags.push(d);
    }

    /// The edit replacing `at` with `wanted`, when `at` is written as `wrote` in the file:
    /// a macro's tokens are at its invocation (§12), where the edit would land on the
    /// invocation instead.
    pub(crate) fn written_fix(&self, at: Span, wrote: &str, wanted: &str) -> Option<Edit> {
        let text = self.map.try_get(self.file)?.text();
        let here = text.get(at.start as usize..at.end as usize)?;
        let same = here.split_whitespace().eq(wrote.split_whitespace());
        same.then(|| Edit { file: self.file, span: at, text: wanted.to_owned() })
    }

    pub(crate) fn lower_type_inner(&mut self, t: &Type) -> Ty {
        match &t.kind {
            // Text is borrowed: `&str`, never a bare `str` (spec §5.3, D-0093).
            TypeKind::Path(p) if is_bare_str(p) => {
                self.str_spelling(
                    t.span,
                    "str",
                    "&str",
                    "text is borrowed from what owns it, so it is written as a reference",
                );
                Ty::Str
            }
            // Text that may be absent is `(&str)?`, a reference or nothing, as every safe view
            // that may be absent is; `^` is C's pointer, and C's text is `^cstr` (T-0323).
            TypeKind::Ptr { mutable, inner } if is_bare_str_type(inner) => {
                let wrote = if *mutable { "^mut str" } else { "^str" };
                self.str_spelling(
                    t.span,
                    wrote,
                    "(&str)?",
                    "text that may be absent is a reference or nothing, empty when it is \
                     `none`; `^` is C's pointer",
                );
                Ty::Optional(Arc::new(Ty::Str))
            }
            TypeKind::Ref { mutable, inner } if is_bare_str_type(inner) => {
                if *mutable {
                    self.str_spelling(
                        t.span,
                        "&mut str",
                        "&str",
                        "text is only read through a reference; to change it, change the \
                         `String` that owns it",
                    );
                }
                Ty::Str
            }
            // `(&str)?` is text that may be absent; `str?` is that, misspelt (T-0323).
            TypeKind::Optional(i)
                if is_bare_str_type(i.ungrouped()) || is_str_ref(i.ungrouped()) =>
            {
                if is_bare_str_type(i.ungrouped()) {
                    self.str_spelling(
                        t.span,
                        "str?",
                        "(&str)?",
                        "text is borrowed, so text that may be absent is a reference or nothing",
                    );
                }
                Ty::Optional(Arc::new(Ty::Str))
            }
            // `(&T)?`, a reference or nothing: the safe optional a lookup hands back, tied as a
            // reference is, where `^T` is C's pointer, read only in `unsafe` (T-0305 row 1,
            // T-0323). `(&[]T)?` is the slice's, as it always was, and `(&cstr)?` a C string or
            // nothing, C's `NULL` (T-0712).
            TypeKind::Optional(i) if matches!(i.ungrouped().kind, TypeKind::Ref { .. }) => {
                let inner = self.lower_type_inner(i.ungrouped());
                match inner {
                    Ty::Ref { .. } | Ty::Slice { .. } | Ty::CStr => Ty::Optional(Arc::new(inner)),
                    _ => Ty::Error,
                }
            }
            // A slice is borrowed, as text is: `&[]T`, `&mut []T`, never a bare `[]T`
            // (spec §5.3, D-0093, T-0110).
            TypeKind::Slice { mutable, elem } => {
                let elem = self.lower_type_inner(elem);
                let shown =
                    self.name_of(&Ty::Slice { mutable: *mutable, elem: Arc::new(elem.clone()) });
                self.slice_spelling(t.span, *mutable, &shown);
                Ty::Slice { mutable: *mutable, elem: Arc::new(elem) }
            }
            TypeKind::Ref { mutable, inner } if matches!(inner.kind, TypeKind::Slice { .. }) => {
                let TypeKind::Slice { mutable: inner_mut, elem } = &inner.kind else {
                    return Ty::Error;
                };
                let elem = Arc::new(self.lower_type_inner(elem));
                if *inner_mut {
                    // `&[]mut T`: the writability is the reference's, `&mut []T`.
                    let shown = self.name_of(&Ty::Slice { mutable: true, elem: elem.clone() });
                    self.slice_spelling(t.span, true, &shown);
                }
                Ty::Slice { mutable: *mutable || *inner_mut, elem }
            }
            // A slice that may be absent is the slice pointer, which may be null (§5.6).
            // A slice that may be absent is `(&[]T)?`, as every safe view that may be absent is
            // a reference or nothing; `^` is C's pointer (T-0323).
            TypeKind::Ptr { mutable, inner } if matches!(inner.kind, TypeKind::Slice { .. }) => {
                let TypeKind::Slice { elem, .. } = &inner.kind else { return Ty::Error };
                let elem = Arc::new(self.lower_type_inner(elem));
                let ty = Ty::Optional(Arc::new(Ty::Slice { mutable: *mutable, elem }));
                let wanted = self.name_of(&ty);
                let d = Diagnostic::error(
                    codes::SLICE_NOT_BORROWED,
                    format!("a slice that may be absent is `{wanted}`"),
                )
                .at(self.file, t.span, format!("write `{wanted}`"))
                .with_help(
                    "a slice that may be absent is a reference or nothing, empty when it is \
                     `none`; `^` is C's pointer (spec §5.6)",
                );
                let written = self
                    .map
                    .try_get(self.file)
                    .and_then(|f| f.text().get(t.span.start as usize..t.span.end as usize))
                    .is_some_and(|s| s.starts_with('^'));
                let d = if written {
                    let edit = Edit { file: self.file, span: t.span, text: wanted.clone() };
                    d.with_fix(format!("write `{wanted}`"), vec![edit])
                } else {
                    d
                };
                self.diags.push(d);
                ty
            }
            // `const &[]T`, a table in static storage.
            TypeKind::Const(inner)
                if matches!(&inner.kind, TypeKind::Ref { mutable: false, inner }
                    if matches!(inner.kind, TypeKind::Slice { mutable: false, .. })) =>
            {
                let TypeKind::Ref { inner, .. } = &inner.kind else { return Ty::Error };
                let TypeKind::Slice { elem, .. } = &inner.kind else { return Ty::Error };
                Ty::ConstSlice(Arc::new(self.lower_type_inner(elem)))
            }
            TypeKind::Const(inner)
                if matches!(inner.kind, TypeKind::Slice { mutable: false, .. }) =>
            {
                let TypeKind::Slice { elem, .. } = &inner.kind else { return Ty::Error };
                let elem = Arc::new(self.lower_type_inner(elem));
                let shown = self.name_of(&Ty::ConstSlice(elem.clone()));
                self.slice_spelling(t.span, false, &shown);
                Ty::ConstSlice(elem)
            }
            // A C string is borrowed, as text is: `&cstr`; a literal's is `const &cstr`, and
            // C's own pointer `^cstr` (spec §5.3, §15.2, T-0112).
            TypeKind::Path(p) if is_bare_named(p, "cstr") => {
                self.cstr_spelling(t.span, "cstr", "&cstr");
                Ty::CStr
            }
            TypeKind::Ref { mutable, inner } if is_bare_cstr_type(inner) => {
                if *mutable {
                    self.cstr_spelling(t.span, "&mut cstr", "&cstr");
                }
                Ty::CStr
            }
            TypeKind::Ptr { mutable, inner } if is_bare_cstr_type(inner) => {
                if *mutable {
                    self.cstr_spelling(t.span, "^mut cstr", "^cstr");
                }
                Ty::RawCStr
            }
            TypeKind::Const(inner)
                if matches!(&inner.kind, TypeKind::Ref { mutable: false, inner }
                    if is_bare_cstr_type(inner)) =>
            {
                Ty::ConstCStr
            }
            TypeKind::Const(inner) if is_bare_cstr_type(inner) => {
                self.cstr_spelling(t.span, "const cstr", "const &cstr");
                Ty::ConstCStr
            }
            TypeKind::Path(p) => self.lower_path_type(p, t.span),
            TypeKind::Ptr { mutable, inner } => {
                Ty::Ptr { mutable: *mutable, inner: Arc::new(self.lower_type_inner(inner)) }
            }
            TypeKind::OwnPtr { mutable, inner } => {
                Ty::OwnPtr { mutable: *mutable, inner: Arc::new(self.lower_type_inner(inner)) }
            }
            TypeKind::Ref { mutable, inner } => {
                Ty::Ref { mutable: *mutable, inner: Arc::new(self.lower_type_inner(inner)) }
            }
            // `(fn(i32) -> bool)?`: the parentheses group what the `?` applies to, as they do
            // for `(&T)?` above, rather than making a tuple of one (spec §20, T-0094).
            TypeKind::Optional(i) => {
                let inner = self.lower_type_inner(i.ungrouped());
                // Whether `inner` is `Nullable` waits for every `impl` to be collected
                // ([`Ctx::refuse_written_types`]), which refuses a pointer's there too.
                if matches!(
                    inner,
                    Ty::Named { .. }
                        | Ty::Param(_)
                        | Ty::Ptr { .. }
                        | Ty::OwnPtr { .. }
                        | Ty::RawCStr
                ) {
                    self.written_optionals.push((self.file, t.span, inner.clone()));
                }
                self.holds_a_value(&inner, i.span);
                Ty::Optional(Arc::new(inner))
            }
            TypeKind::Array { size, elem } => {
                let at = elem.span;
                let elem = Arc::new(self.lower_type_inner(elem));
                self.holds_a_value(&elem, at);
                match self.array_length(size) {
                    Some(len) => Ty::Array { len, elem },
                    // Not a slice: an unusable length makes the whole type unusable, and
                    // `Ty::Error` is what stops the mistake cascading.
                    None => Ty::Error,
                }
            }
            TypeKind::Tuple(elems) => {
                let tys = self.lower_type_list(elems);
                for (ty, e) in tys.iter().zip(elems) {
                    self.holds_a_value(ty, e.span);
                }
                Ty::Tuple(tys)
            }
            TypeKind::Group(inner) => self.lower_type_inner(inner),
            TypeKind::Expand(inner, _) => {
                let shown = dz_ast::dump::type_str(inner);
                self.error_help(
                    codes::BAD_PACK_USE,
                    t.span,
                    format!("`..{shown}` is not a type of its own"),
                    "a pack's types outside a list",
                    format!(
                        "`..{shown}` stands for several types, so it is written where several \
                         may go: a tuple, `(..{shown})`, or a function type's parameters, \
                         `fn(..{shown})` (spec §8.7)"
                    ),
                );
                Ty::Error
            }
            TypeKind::Fn {
                params,
                param_names,
                ret,
                fallible,
                ret_ties,
                kills,
                sends,
                lends,
                main_thread,
                is_unsafe,
                view,
            } => {
                let names: Vec<String> = param_names
                    .iter()
                    .map(|n| n.as_ref().map(|n| n.name.clone()).unwrap_or_default())
                    .collect();
                let sent = sends.iter().flat_map(|s| [&s.what, &s.to]);
                let statics = self.tie_statics(kills.iter().chain(ret_ties).chain(sent), &names);
                // An `in` ending at `@home` says whose home an owned result is in, as a
                // declaration's does (D-0097); the rest say where a view points.
                let (homes, results): (Vec<_>, Vec<_>) =
                    ret_ties.iter().cloned().partition(ties::ends_at_home);
                let sent = sends.iter().flat_map(|s| [&s.what, &s.to]);
                let keys = self.tie_keys(kills.iter().chain(ret_ties).chain(sent).chain(lends));
                Ty::Fn {
                    params: self.lower_type_list(params),
                    // `!->`: a call through it is fallible, as a fallible function's is, so
                    // its result is the one such a call has (spec §8.1, §9).
                    ret: Arc::new({
                        let r = ret.as_ref().map(|r| self.lower_type_inner(r)).unwrap_or(Ty::Void);
                        if *fallible {
                            Ty::fallible(r)
                        } else {
                            r
                        }
                    }),
                    kills: FnKills::Known {
                        names: names.into(),
                        results: results.into(),
                        paths: kills.iter().cloned().collect(),
                        statics: statics.into(),
                        sends: sends.iter().cloned().collect(),
                        homes: homes.into(),
                        lends: lends.iter().cloned().collect(),
                        keys: keys.into(),
                    },
                    main_thread: ty::MainThread(*main_thread),
                    is_unsafe: ty::Unsafe(*is_unsafe),
                    view: *view,
                }
            }
            // `const &str`, and nothing else yet: static slices wait for a program that
            // needs them (spec §5.3).
            // `const &str`: the constness is the reference's, since what it points at never
            // dies (spec §5.3, D-0093).
            TypeKind::Const(inner) if is_bare_str_type(inner) => {
                self.str_spelling(
                    t.span,
                    "const str",
                    "const &str",
                    "static text is borrowed too, from memory that never dies",
                );
                Ty::ConstStr
            }
            TypeKind::Const(inner) => match self.lower_type_inner(inner) {
                Ty::Str => Ty::ConstStr,
                Ty::Error => Ty::Error,
                other => {
                    let shown = self.name_of(&other);
                    self.error_help(
                        codes::CONST_NOT_STR,
                        t.span,
                        format!("`const {shown}` is not a type"),
                        "only `const &str` is",
                        "`const` before a type says its memory is static, and only text has \
                         that so far: `const &str`, a literal or a constant's (spec §5.3)",
                    );
                    Ty::Error
                }
            },
            TypeKind::SelfType => Ty::SelfTy,
            TypeKind::Error => Ty::Error,
        }
    }

    /// A list of types in which `..T` may stand, spliced: a tuple's, or a function type's
    /// parameters (spec §8.7).
    /// `ty`, written at `span`, is what a field, a parameter or a part of another type holds: a
    /// `void` there has no value (spec §5.1), which is said with the other written types
    /// ([`Ctx::refuse_written_types`]), a signature's being lowered more than once (T-1552).
    pub(crate) fn holds_a_value(&mut self, ty: &Ty, span: Span) {
        if matches!(ty, Ty::Void) {
            self.written_optionals.push((self.file, span, Ty::Void));
        }
    }

    fn lower_type_list(&mut self, ts: &[Type]) -> Vec<Ty> {
        ts.iter()
            .map(|t| match &t.kind {
                TypeKind::Expand(inner, per) => self.lower_expansion(inner, per.as_deref(), t.span),
                _ => self.lower_type_inner(t),
            })
            .collect()
    }

    /// `..T` in a list: `T` names a pack in scope, as written, and nothing else. With `per`,
    /// `..usize per A`, the type is repeated once for each type of the pack `A`, which it
    /// need not name (T-0520).
    pub(crate) fn lower_expansion(&mut self, inner: &Type, per: Option<&Type>, span: Span) -> Ty {
        if let Some(per) = per {
            let Some(Ty::Param(pack)) = self.pack_named(per) else {
                let shown = dz_ast::dump::type_str(per);
                self.error_help(
                    codes::BAD_PACK_USE,
                    per.span,
                    format!("`per` takes a pack, and `{shown}` is not one"),
                    "not a pack",
                    "`..R per A` is `R` once for each type of the pack `A`, declared `<..A>` \
                     (spec §8.7)",
                );
                return Ty::Error;
            };
            let mut scope = HashMap::new();
            scope.insert(pack.name.to_string(), Ty::Param(pack.element()));
            self.param_scopes.push(scope);
            let lowered = self.lower_type_inner(inner);
            self.param_scopes.pop();
            if lowered.is_wildcard() {
                return Ty::Error;
            }
            return ty::each(pack, lowered);
        }
        if let Some(pack) = self.pack_named(inner) {
            return pack;
        }
        // `..Option<A>`: the type written once, with the pack's name standing for each of
        // its types, as C++ writes `Option<Ts>...` (spec §8.7).
        let mut names = Vec::new();
        names_in_type(inner, &mut names);
        let mut packs: Vec<ty::Param> = Vec::new();
        for n in &names {
            if let Some(Ty::Param(p)) = self.param_in_scope(n) {
                if p.pack && !packs.contains(&p) {
                    packs.push(p);
                }
            }
        }
        let shown = dz_ast::dump::type_str(inner);
        match packs.as_slice() {
            [pack] => {
                let pack = pack.clone();
                let mut scope = HashMap::new();
                scope.insert(pack.name.to_string(), Ty::Param(pack.element()));
                self.param_scopes.push(scope);
                let lowered = self.lower_type_inner(inner);
                self.param_scopes.pop();
                if lowered.is_wildcard() {
                    return Ty::Error;
                }
                ty::each(pack, lowered)
            }
            [] => {
                self.error_help(
                    codes::BAD_PACK_USE,
                    span,
                    format!("`{shown}` names no pack, so `..{shown}` is not a type"),
                    "`..` before a type with no pack in it",
                    "`..` repeats a type once for each type of a pack it names, `..Option<A>` \
                     for `<..A>`; a list of known types is written out, `(A, B)` (spec §8.7)",
                );
                Ty::Error
            }
            _ => {
                self.error_help(
                    codes::BAD_PACK_USE,
                    span,
                    format!("`..{shown}` names more than one pack"),
                    "two packs in one pattern",
                    "a pattern is repeated over one pack; name one, and pass the others on \
                     as packs of their own (spec §8.7)",
                );
                Ty::Error
            }
        }
    }

    /// The pack `t` names, when it is a pack's name alone.
    pub(crate) fn pack_named(&self, t: &Type) -> Option<Ty> {
        let TypeKind::Path(p) = &t.kind else { return None };
        let [seg] = &p.segments[..] else { return None };
        if !seg.generics.is_empty() {
            return None;
        }
        match self.param_in_scope(&seg.name.name)? {
            Ty::Param(q) if q.pack => Some(Ty::Param(q)),
            _ => None,
        }
    }

    pub(crate) fn lower_path_type(&mut self, p: &Path, span: Span) -> Ty {
        let Some(first) = p.segments.first() else {
            return Ty::Error;
        };
        if let Some(p) = self.field_type_path(p) {
            return self.lower_path_type(&p, span);
        }
        let name = first.name.name.as_str();
        // A `#for`'s `f`, whose type is `f::Type` and nothing else (spec §13.6).
        if let Some(Ty::Param(q)) = self.param_in_scope(name) {
            if q.is_field() && *q.name != *name {
                return self.not_a_field_type(p, &q, span);
            }
        }

        if p.segments.len() == 1 {
            // A generic parameter shadows everything: inside `struct Buffer<T>`, `T` is
            // the parameter even if a `T` is declared at module scope (spec §8.1).
            if let Some(param) = self.param_in_scope(name) {
                if matches!(&param, Ty::Param(q) if q.pack) {
                    self.error_help(
                        codes::BAD_PACK_USE,
                        span,
                        format!("`{name}` is a pack, not a type"),
                        "a pack written as one type",
                        format!(
                            "a pack stands for several types: write `..{name}` where several \
                             may go, `(..{name})` or `fn(..{name})`, or take its values as \
                             `args: ..{name}` (spec §8.7)"
                        ),
                    );
                    return Ty::Error;
                }
                return param;
            }
            if let Some(builtin) = builtin_type(name) {
                return builtin;
            }
            if let Some(sym) = self.res.lookup_in_file(self.module, self.file, name) {
                return self.named_or_error(sym, first, span);
            }
            // In scope everywhere, as a built-in type's name is, though `std` declares it.
            if name == "Error" {
                return self.error_ty();
            }
            return self.not_a_type(p, span);
        }

        // `T::Item`, and `C::Iter::Item` through a projection's own bounds (spec §8.5).
        if let Some(param) = self.param_in_scope(name) {
            let mut on = param;
            for seg in &p.segments[1..] {
                on = self.project_named(on, &seg.name, span);
            }
            return on;
        }

        // `module::Type`, and `header::ns::Type` for a C++ namespace, which the path walks
        // through one segment at a time (spec §15.2).
        // And `rl::shapes::Rectangle` through a public dependency (spec §3.2). A path may
        // also start at a namespace named bare, by a dependency's `namespaces` or an
        // opened header: `ImGui::Style` (spec §15.2).
        let bare_namespace = || {
            self.res
                .lookup_in_file(self.module, self.file, name)
                .is_some_and(|s| self.res.symbol(s).kind == SymbolKind::Namespace)
        };
        if self.res.module_alias(self.file, name).is_some() || bare_namespace() {
            let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
            let Some((sym, used)) = self.res.path_item(self.module, self.file, &names) else {
                return Ty::Error;
            };
            // A namespace the path stopped inside is not a type.
            if used != names.len() || self.res.symbol(sym).kind == SymbolKind::Namespace {
                return self.not_a_type(p, span);
            }
            return self.named_or_error(sym, &p.segments[used - 1], span);
        }
        self.not_a_type(p, span)
    }

    /// Whether nothing has said yet what is wrong at `span`. A name that resolves to nothing,
    /// or that an import which failed would have given, is told by name resolution, and one
    /// mistake is one error (invariant 6), so nothing is added to a program it refused.
    pub(crate) fn untold(&self, span: Span) -> bool {
        !self.res.diagnostics.has_errors()
            && !self.diags.iter().any(|d| {
                d.severity == dz_diag::Severity::Error
                    && d.primary_span().is_some_and(|(f, s)| {
                        f == self.file && s.start < span.end && span.start < s.end
                    })
            })
    }

    /// A path to something that is not a type, where one is written: a parameter's name, `m: n`,
    /// a variant, `m: Kind::A`, a method or a namespace (spec §3.3, T-0839). It was an error no
    /// one was told of, until the backend met it.
    fn not_a_type(&mut self, p: &Path, span: Span) -> Ty {
        if !self.untold(span) {
            return Ty::Error;
        }
        let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
        let shown = names.join("::");
        let found = self.res.path_item(self.module, self.file, &names);
        let member = found.filter(|(_, used)| *used < names.len()).map(|(sym, used)| {
            let s = self.res.symbol(sym);
            (names[..used].join("::"), s.kind, s.member(names[used]).map(|m| m.sort))
        });
        let (what, help) = match &member {
            Some((owner, _, Some(dz_resolve::MemberSort::Variant))) => (
                format!("`{shown}` is a variant, not a type"),
                format!("a variant is one value of its type: write `{owner}`"),
            ),
            Some((owner, _, Some(_))) => (
                format!("`{shown}` is a member of `{owner}`, not a type"),
                "a type is named here: a struct, a union, an enum or a built-in one".to_owned(),
            ),
            _ if found.is_some() => (
                format!("`{shown}` is not a type"),
                "a type is named here: a struct, a union, an enum or a built-in one".to_owned(),
            ),
            _ => (
                format!("`{shown}` is a value, not a type"),
                "write the type itself; to have the same one twice, make the function generic, \
                 `fn f<T>(a: T, b: T)` (spec §8.1)"
                    .to_owned(),
            ),
        };
        self.error_help(codes::TYPE_MISMATCH, span, what, "not a type", help);
        Ty::Error
    }

    /// `on::name`: an associated type of a type nobody has chosen yet, from whichever of its
    /// bounds declares it — `T::Item` for a `T: Iterate` (spec §8.5).
    ///
    /// Supertraits count, as they do for a bound's methods. Two bounds that both declare
    /// `name` are ambiguous rather than resolved by order: a `T: Mul<f32> + Mul<Vec2>` has
    /// an `Output` for each, and nothing in `T::Output` says which.
    pub(crate) fn project_named(&mut self, on: Ty, name: &Ident, span: Span) -> Ty {
        if on.is_error() {
            return Ty::Error;
        }
        let shown = self.name_of(&on);
        let bounds = self.table.abstract_bounds(&on);
        let mut found: Vec<TraitRef> = Vec::new();
        for r in self.table.trait_closure(&bounds, &on) {
            let declares =
                self.table.assoc_params(r.trait_sym).iter().any(|(n, _)| *n == name.name);
            if declares && !found.iter().any(|x| x.trait_sym == r.trait_sym && x.args == r.args) {
                found.push(r);
            }
        }
        // In the order the bounds were written, supertraits after, so a message lists them
        // as the reader wrote them.
        let written = |r: &TraitRef| {
            bounds
                .iter()
                .position(|b| b.trait_sym == r.trait_sym && b.args == r.args)
                .unwrap_or(bounds.len())
        };
        found.sort_by_key(written);
        let n = &name.name;
        match found.len() {
            1 => {
                let r = found.remove(0);
                Ty::Assoc(Arc::new(ty::Proj {
                    on,
                    trait_sym: r.trait_sym,
                    trait_args: r.args,
                    name: Arc::from(n.as_str()),
                }))
            }
            0 => {
                let help = if n == "Target" && matches!(&on, Ty::Param(_)) {
                    format!(
                        "`Target` is the type a reference points at, which a `ref` parameter \
                         has: write `ref {shown}`, which then takes only a `&T` or a `&mut T` \
                         (spec §22.8)"
                    )
                } else if bounds.is_empty() {
                    format!(
                        "`{shown}` has no bounds, so it has no associated types — bound it by \
                         a trait that declares `type {n}` (spec §8.5)"
                    )
                } else {
                    format!(
                        "an associated type comes from a bound: none of `{shown}`'s declares \
                         `type {n}` (spec §8.5)"
                    )
                };
                self.error_help(
                    codes::NO_ASSOC_TYPE,
                    span,
                    format!("`{shown}` has no associated type `{n}`"),
                    "no bound declares it",
                    help,
                );
                Ty::Error
            }
            _ => {
                let traits: Vec<String> = found
                    .iter()
                    .map(|r| self.name_of(&Ty::Named { sym: r.trait_sym, args: r.args.clone() }))
                    .collect();
                self.error_help(
                    codes::AMBIGUOUS_ASSOC_TYPE,
                    span,
                    format!("`{shown}::{n}` could be the `{n}` of `{}`", traits.join("` or `")),
                    "ambiguous associated type",
                    format!(
                        "each of those implementations chooses its own `{n}`; bound `{shown}` \
                         by only one trait that declares it (spec §8.5, D-0029)"
                    ),
                );
                Ty::Error
            }
        }
    }

    /// Lower a written type-argument list against what the declaration expects (spec §8.1).
    ///
    /// A wrong count yields the parameters' own count of `Ty::Error`s rather than the
    /// written arguments, so that everything downstream still sees a well-formed
    /// instantiation and the one mistake produces one diagnostic.
    pub(super) fn type_args(&mut self, sym: SymbolId, seg: &PathSegment) -> Vec<Ty> {
        let wanted = self.table.type_params(sym).len();
        let handle = self.is_prelude_handle(sym);
        // An imported handle's arguments, `lib::std::vector<lib::std::string>`, only name
        // types: nothing holds a value of one, so a handle is a fine argument (D-0150).
        let named_only = self.table.is_opaque(&Ty::plain(sym));
        let args: Vec<Ty> = seg
            .generics
            .iter()
            .map(|t| match &t.kind {
                TypeKind::Expand(inner, per) => self.lower_expansion(inner, per.as_deref(), t.span),
                _ if named_only => self.lower_type_inner(t),
                _ => self.lower_checked_type(t, handle),
            })
            .collect();
        // A pack takes every argument after the fixed ones, as the tuple of them, so a
        // `Query<i32, f64>` is a `Query` of one argument, `(i32, f64)` (spec §8.7).
        let pack = self.table.type_params(sym).last().is_some_and(|d| d.param.pack);
        if pack && !args.is_empty() && args.len() + 1 >= wanted {
            let fixed = wanted - 1;
            let params: Vec<ParamDef> = self.table.type_params(sym).to_vec();
            for ((def, arg), written) in params.iter().zip(&args).zip(&seg.generics).take(fixed) {
                self.check_view_arg(sym, def, arg, written.span);
            }
            // The pack's are its types', each as a parameter's own would be.
            let mut one = params[fixed].clone();
            one.param.name = format!("..{}", one.param.name).into();
            for (arg, written) in args.iter().zip(&seg.generics).skip(fixed) {
                self.check_view_arg(sym, &one, arg, written.span);
            }
            let mut grouped = args[..fixed].to_vec();
            grouped.push(Ty::Tuple(args[fixed..].to_vec()));
            let given = seg.generics.iter().enumerate().map(|(i, t)| Given {
                param: i.min(fixed),
                part: i.checked_sub(fixed),
                span: t.span,
            });
            self.hold_to_bounds(sym, &grouped, given.collect());
            return grouped;
        }
        if args.len() == wanted {
            let params: Vec<ParamDef> = self.table.type_params(sym).to_vec();
            for ((def, arg), written) in params.iter().zip(&args).zip(&seg.generics) {
                self.check_view_arg(sym, def, arg, written.span);
            }
            let given = seg.generics.iter().enumerate().map(|(i, t)| Given::whole(i, t.span));
            self.hold_to_bounds(sym, &args, given.collect());
            return args;
        }
        let name = self.res.symbol(sym).name.clone();

        // A bare `Buffer` *inside* `Buffer<T>` means `Buffer<T>` — its own parameters are
        // in scope, and writing them out again would be noise. `Self` is the other
        // spelling of the same thing.
        if args.is_empty() {
            let own: Vec<ParamDef> = self.table.type_params(sym).to_vec();
            if own.iter().all(|p| self.param_in_scope(p.name()) == Some(Ty::Param(p.param.clone())))
            {
                return own.iter().map(ParamDef::as_arg).collect();
            }
            self.error_help(
                codes::WRONG_TYPE_ARG_COUNT,
                seg.span,
                format!("`{name}` needs type arguments"),
                format!("expected {wanted}, found none"),
                format!(
                    "write `{name}<{}>` (spec §8.1)",
                    own.iter().map(|p| p.name()).collect::<Vec<_>>().join(", ")
                ),
            );
            return vec![Ty::Error; wanted];
        }

        let got = args.len();
        self.error_help(
            codes::WRONG_TYPE_ARG_COUNT,
            seg.span,
            format!(
                "`{name}` takes {wanted} type {}, but {got} {} given",
                plural(wanted, "argument"),
                if got == 1 { "was" } else { "were" }
            ),
            format!("expected {wanted}, found {got}"),
            format!("`{name}` is declared with {wanted} type {}", plural(wanted, "parameter")),
        );
        vec![Ty::Error; wanted]
    }
}
