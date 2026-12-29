//! Fields, elements and slices of a value (spec §5.3, §7.3).

use super::*;

impl Body<'_, '_> {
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

    pub(super) fn field_type(
        &mut self,
        base: &Ty,
        name: &Ident,
        base_span: Span,
    ) -> (Ty, Option<usize>) {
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
                d = match habits::method_meant(&name.name, &names) {
                    Some(s) => d.did_you_mean(&s),
                    None if matches!(peeled, Ty::Str | Ty::ConstStr)
                        && matches!(name.name.as_str(), "to_string" | "to_owned" | "as_string") =>
                    {
                        d.with_help("`String(text)` makes a `String`, a copy of it (spec §14.2)")
                    }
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
            } else if let Some(help) = self.held_help(&peeled) {
                d = d.with_help(help);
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
    pub(super) fn read_operand(&mut self, c: Checked, at: &Expr) -> Checked {
        let c = self.view_read_out(at, c);
        let Ty::Ref { inner, .. } = self.subst(&c.ty) else { return c };
        let machine = match inner.peeled_refs() {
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
        self.read_to(at.span, c, |t| !matches!(t, Ty::Ref { .. }))
    }

    /// What `as` converts where `c` is a reference to a pointer, a view or a function, as an element
    /// of a `List<^T>` is: the one it refers to, copied out as by any other read (spec §5.2, T-1527).
    pub(super) fn held_operand(&mut self, c: Checked, span: Span) -> Checked {
        let Ty::Ref { inner, .. } = self.subst(&c.ty) else { return c };
        let held = match inner.peeled_refs() {
            Ty::Ptr { .. } | Ty::Fn { .. } | Ty::Str | Ty::ConstStr | Ty::Slice { .. } => true,
            Ty::Optional(t) => matches!(**t, Ty::Fn { .. }),
            t => matches!(t, Ty::ConstSlice(_) | Ty::CStr | Ty::ConstCStr | Ty::RawCStr),
        };
        if !held {
            return c;
        }
        self.read_to(span, c, |t| !matches!(t, Ty::Ref { .. }))
    }

    /// `c` as the thing a member is reached on: `x.hit()` where `x` is `&mut list[0]` of a list of
    /// `&mut A` is called on the `A` the list refers to, not on where the list keeps its reference
    /// (spec §5.2, T-1340). Written into the tree, so that the ties check follows it there too.
    pub(super) fn read_to_one(&mut self, span: Span, mut c: Checked) -> Checked {
        while let Ty::Ref { mutable, inner } = self.subst(&c.ty) {
            let Ty::Ref { mutable: held, inner: value } = &*inner else { break };
            // Reached through a `&`, it is read as one, as a view struct's `&mut` field is.
            let ty = Ty::reference(mutable && *held, (**value).clone());
            c = self.hir.expr(span, ty, hir::ExprKind::Deref(c.id));
        }
        c
    }

    /// `c`, a reference, read through as often as it takes for its type to be one `stop` takes: the
    /// `&T` of a container of `&i32` is a `&&i32` to the checker, and there is no reference to a
    /// reference to who wrote the program (spec §5.2, T-1341).
    pub(super) fn read_to(
        &mut self,
        span: Span,
        mut c: Checked,
        stop: impl Fn(&Ty) -> bool,
    ) -> Checked {
        while let Ty::Ref { inner, .. } = self.subst(&c.ty) {
            c = self.hir.expr(span, (*inner).clone(), hir::ExprKind::Deref(c.id));
            if stop(&inner) {
                break;
            }
        }
        c
    }

    /// `static_slice(p, n)`: the `n` elements `p` points at, as a `const &[]T`, which nothing
    /// ever kills. Only `unsafe` code calls it, promising the memory is never freed nor
    /// written for the rest of the program, as C keeps a table it never frees (spec §5.3,
    /// D-0176). A null `p` panics where it is called.
    pub(super) fn static_slice_call(&mut self, e: &Expr, args: &[Expr]) -> Checked {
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

    /// `xs[a..b]` (spec §5.3). On an array or a slice both ends are checked when it runs;
    /// on a pointer nothing is, so it is `unsafe` and needs its end written. The slice is as
    /// writable as what it views: a `[]mut T`, a `^mut T`, or an array that may be written.
    pub(super) fn slice_range(
        &mut self,
        e: &Expr,
        base: &Expr,
        start: Option<&Expr>,
        end: Option<&Expr>,
    ) -> Checked {
        let b = self.expr(base, None);
        let b = self.read_to_one(base.span, b);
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
        let ty = Ty::Slice { mutable, elem: Arc::new(elem) };
        self.mk(e, ty, hir::ExprKind::SliceRange { base: b.id, start: start_id, end: end_id })
    }

    /// Whether `t` is text, a `&str` or a `String`, however referenced.
    pub(super) fn is_text(&self, t: &Ty) -> bool {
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
    pub(super) fn text_has_no_brackets(&mut self, span: Span, range: bool) {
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
                self.hir.expr(e.span, Ty::Optional(Arc::new(usize_ty)), hir::ExprKind::NoneOpt).id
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
}
