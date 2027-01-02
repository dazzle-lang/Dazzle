//! Expressions: each kind, and the ones it hands to a file of its own.

use super::*;

impl Body<'_, '_> {
    /// Type of an expression without emitting diagnostics or keeping nodes, for place
    /// analysis and for what a call's type arguments are. Found once for each expression with
    /// others in it: those are looked at in turn, so one inside another inside another would be
    /// checked twice, or more, at each level (T-0844, T-1494).
    pub(super) fn expr_quiet(&mut self, e: &Expr) -> Ty {
        match self.own_quiet(e) {
            Ty::ConstStr => Ty::Str,
            t => t,
        }
    }

    /// [`Self::expr_quiet`] of an expression that says what a type parameter is, where static text
    /// is a `const &str` (spec §5.3).
    pub(super) fn own_quiet(&mut self, e: &Expr) -> Ty {
        let holds = match &e.kind {
            ExprKind::Field { base, .. } | ExprKind::Index { base, .. } => {
                !matches!(base.kind, ExprKind::Path(_))
            }
            ExprKind::Call { .. }
            | ExprKind::Ref { .. }
            | ExprKind::Unary { .. }
            | ExprKind::Binary { .. }
            | ExprKind::Cast { .. }
            | ExprKind::Deref(_)
            | ExprKind::Move(_)
            | ExprKind::Or { .. }
            | ExprKind::Tuple(_)
            | ExprKind::ArrayLit(_)
            | ExprKind::StructLit { .. }
            | ExprKind::Block(_)
            | ExprKind::Unsafe(_)
            | ExprKind::If(_)
            | ExprKind::Switch(_) => true,
            _ => false,
        };
        if !holds {
            self.keeps_static = true;
            return self.probe(e, None);
        }
        let key = (self.env, e as *const Expr, e.span.start, e.span.end);
        if let Some(t) = self.quiet_types.get(&key) {
            return t.clone();
        }
        self.keeps_static = true;
        let t = self.probe(e, None);
        self.quiet_types.insert(key, t.clone());
        t
    }

    /// [`Self::expr_quiet`] in a context that wants `want`, which is what a literal takes
    /// its type from.
    pub(super) fn expr_quiet_as(&mut self, e: &Expr, want: &Ty) -> Ty {
        self.probe(e, Some(want))
    }

    pub(super) fn probe(&mut self, e: &Expr, want: Option<&Ty>) -> Ty {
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

    /// [`Self::expr`] where the value gives what it is put in its type, when nothing is wanted
    /// there: an element of a tuple or an array, an arm's value. A `const &str` stays one, as in
    /// a `let` (spec §5.3, D-0277); a literal is a `&str`, which can later be any text.
    pub(super) fn own_expr(&mut self, e: &Expr, expected: Option<&Ty>) -> Checked {
        self.keeps_static = expected.is_none();
        self.expr(e, expected)
    }

    pub(super) fn expr(&mut self, e: &Expr, expected: Option<&Ty>) -> Checked {
        let lends_place = std::mem::take(&mut self.lends_place);
        // Since r525: in a module for 0.6 a tuple's, an arm's or a `T`'s is a `&str`, as it was.
        let keeps_static =
            (std::mem::take(&mut self.keeps_static) && !self.cx.is_before_0_7()) || lends_place;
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
        // A number given for a `T?` is a `T`, typed and held to its range as one, then wrapped:
        // `let a: u8? = 300` stored 44 (spec §2.5, §9.1, T-0812).
        let number = expected
            .and_then(|t| match self.subst(t) {
                Ty::Optional(t) if t.is_numeric() => Some((*t).clone()),
                _ => None,
            })
            .filter(|_| self.literals_only(e));
        let expected = number.as_ref().or(expected);
        let mut checked = self.expr_inner(e, expected);
        if let Some(want) = expected {
            checked = self.object_of_a_view(checked, want, e.span);
        }
        // A `const &str` read where no `const &str` is wanted is a plain `str`: one C++ type,
        // so nothing converts, and every operation on text applies (spec §5.3). Where a place
        // of it is written, its type is kept (`assign`, `&mut`).
        // A `(const &str)?` wants one too, which becomes its optional (T-0611).
        if checked.ty == Ty::ConstStr && !keeps_static && !self.wants_const_str(expected) {
            self.hir.set_expr_type(checked.id, Ty::Str);
            checked.ty = Ty::Str;
        }
        // And static C text a borrowed C string (T-0112).
        if checked.ty == Ty::ConstCStr
            && !lends_place
            && !matches!(self.wanted_inside(expected), Some(Ty::ConstCStr | Ty::RawCStr))
        {
            self.hir.set_expr_type(checked.id, Ty::CStr);
            checked.ty = Ty::CStr;
        }
        // So is a static table a read-only slice (§5.3, T-0110).
        if let Ty::ConstSlice(elem) = checked.ty.clone() {
            let wanted = matches!(self.wanted_inside(expected), Some(Ty::ConstSlice(_)));
            if !wanted && !lends_place {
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
            // Or the optional itself, read whole: `return r` from a `&i32?` into an
            // `i32?` (T-0701), which the value's type alone never fits.
            let fits = |t: &Ty| assignable(&value, t) || assignable(&want, t);
            if !want.is_wildcard() && !lends_array && !assignable(&want, &got) {
                let mut behind = &got;
                while let Ty::Ref { inner, .. } = behind {
                    behind = inner;
                    if fits(behind) {
                        return self.read_to(e.span, checked, fits);
                    }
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

    pub(super) fn expr_inner(&mut self, e: &Expr, expected: Option<&Ty>) -> Checked {
        let e = &*self.spelled(e);
        let used = std::mem::take(&mut self.member_use);
        if std::mem::take(&mut self.arm_value) {
            return self.expr_kind(e, expected, used);
        }
        // `(if a { none } else { none }) or b` inside an arm: the arm's value is the `or`'s, so
        // these `none`s are not the arm's to type. They were, the `or` had no type, and its
        // value was never stored (T-1115).
        let outer = std::mem::take(&mut self.pending_nones);
        let checked = self.expr_kind(e, expected, used);
        self.pending_nones = outer;
        checked
    }

    fn expr_kind(&mut self, e: &Expr, expected: Option<&Ty>, used: MemberUse) -> Checked {
        match &e.kind {
            ExprKind::Int(text) => {
                let mut ty = Ty::IntLit;
                // A suffix types the literal whatever the context wants; a context that wants
                // something else reports a mismatch where it is checked (spec §2.5).
                let suffix = crate::literal_suffix_type(text);
                let context = match suffix {
                    Some(t) => Some(t),
                    None => expected.map(|t| self.subst(t)),
                };
                // Past what an `i128` holds, which a float may still hold (T-0831).
                let Some(value) = parse_int_literal(text) else {
                    if let Some(Ty::Float(f)) = context {
                        let value = crate::int_literal_as_float(text);
                        return self.mk(e, Ty::Float(f), hir::ExprKind::Float(value));
                    }
                    // `0x` with no digits is the lexer's mistake, reported there.
                    if crate::int_literal_has_digits(text) {
                        self.cx.error_help(
                            codes::LITERAL_OUT_OF_RANGE,
                            e.span,
                            format!("`{text}` does not fit in any integer type"),
                            "too large",
                            "the largest value an integer holds is a `u64`'s, \
                             18446744073709551615 (spec §5.1)",
                        );
                    }
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                };
                if let Some(exp) = context {
                    let v = value;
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
            // sees the literal itself (spec §5.3, §18.39). So it is where a `(&cstr)?` is (T-0712).
            ExprKind::Str(text) => {
                let ty = match self.wanted_inside(expected) {
                    Some(t @ (Ty::CStr | Ty::ConstCStr | Ty::RawCStr)) => t,
                    // And a `const &str` wherever one is wanted, or a `(const &str)?`: it
                    // never dies (spec §5.3, T-0611).
                    _ if self.wants_const_str(expected) => Ty::ConstStr,
                    _ => Ty::Str,
                };
                let kind = hir::ExprKind::Str(decode_string_literal(text));
                self.mk(e, ty, kind)
            }
            ExprKind::RawStr(text) => {
                let ty = match self.wanted_inside(expected) {
                    Some(t @ (Ty::CStr | Ty::ConstCStr | Ty::RawCStr)) => t,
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
            // Not where the optional holds a pointer, which `null` is a value of.
            ExprKind::Null if matches!(expected, Some(Ty::Optional(r)) if !matches!(**r, Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::RawCStr | Ty::Error)) =>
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
                    "an optional with nothing in it is `none`, a reference or nothing included; \
                     `null` is a C pointer's, `^T` (spec §9.4, T-0323)",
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
            // Every literal that takes one consumes it before getting here.
            ExprKind::Pair { key, value } => {
                self.expr(key, None);
                self.expr(value, None);
                self.mk(e, Ty::Error, hir::ExprKind::Error)
            }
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
                let want = self.wanted_inside(expected);
                let checked: Vec<Checked> = match &want {
                    Some(Ty::Tuple(want)) if want.len() == elems.len() => {
                        elems.iter().zip(want).map(|(x, w)| self.expr(x, Some(w))).collect()
                    }
                    _ => elems
                        .iter()
                        .map(|x| {
                            let c = self.own_expr(x, None);
                            self.part_value(x, c)
                        })
                        .collect(),
                };
                let mut tys: Vec<Ty> = checked.iter().map(|c| c.ty.defaulted()).collect();
                // An array where the tuple is wanted to hold a slice is one there, as an
                // array's element is: `(1, &[2, 3])` as an `(i32, &[]i32)` (T-0771). So is a
                // `T` a `T?`: `(6, 7)` as an `(i32?, u8)` (T-0811), and a `&Derived` a `&Base`.
                if let Some(Ty::Tuple(want)) = want {
                    if want.len() == tys.len() {
                        for ((ty, want), x) in tys.iter_mut().zip(want).zip(elems) {
                            if self.base_convertible(&want, ty) || self.handle_upcast(&want, ty) {
                                self.expect(&want, ty, x.span);
                                *ty = want;
                            } else if crate::lift::converts(&want, ty) && assignable(&want, ty) {
                                self.refuse_lending_its_own(&want, ty, x.span);
                                *ty = want;
                            }
                        }
                    }
                }
                let parts = checked.iter().map(|c| c.id).collect();
                self.mk(e, Ty::Tuple(tys), hir::ExprKind::Tuple(parts))
            }
            ExprKind::Ref { mutable, expr } => {
                let wanted = self.wanted_inside(expected);
                let expected = wanted.as_ref();
                // `&[]` where a slice is wanted is the empty slice `[]` is there, and views nothing.
                if let ExprKind::ArrayLit(elems) = &expr.kind {
                    if elems.is_empty() && self.wants_slice(expected, *mutable) {
                        return self.array_literal(elems, e, expected);
                    }
                }
                // What the reference is wanted to point at is the operand's context, so
                // `map.get(&7)` on a `HashMap<u8, …>` settles the literal as a `u8` (§2.5).
                let wanted = match expected {
                    Some(Ty::Ref { inner, .. }) | Some(Ty::Ptr { inner, .. }) => {
                        Some((**inner).clone())
                    }
                    // `&[1, 2]` where a `&[]u32` is wanted is two `u32`s, as `[1, 2]` is
                    // there: the literal reads its element type from the slice (T-0764).
                    // `&[]` for a `&mut []T` refers to an array of none, so it is told of its `mut`.
                    Some(want) if matches!(expr.kind, ExprKind::ArrayLit(_)) => {
                        match self.subst(want) {
                            Ty::Slice { elem, .. } if matches!(&expr.kind, ExprKind::ArrayLit(xs) if xs.is_empty()) => {
                                Some(Ty::Array { len: 0, elem })
                            }
                            t @ Ty::Slice { .. } => Some(t),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                // Through a `&mut`, a `const &str` place is written, so it keeps its type,
                // whatever is wanted (T-1519). A value made here is read back by nobody else.
                let place = match &expr.kind {
                    ExprKind::Path(_) | ExprKind::Field { .. } | ExprKind::Deref(_) => true,
                    ExprKind::Index { index, .. } => !matches!(index.kind, ExprKind::Range { .. }),
                    _ => false,
                };
                let mut inner = if *mutable && wanted.is_none() {
                    self.expr_inner(expr, None)
                } else {
                    self.lends_place = *mutable && place;
                    self.expr(expr, wanted.as_ref())
                };
                if let Some(want) = wanted.as_ref().filter(|_| *mutable && !place) {
                    let want = self.subst(want);
                    if !want.is_wildcard() && !inner.ty.is_wildcard() && ty::is_a(&want, &inner.ty)
                    {
                        inner.ty = want;
                    }
                }
                if *mutable {
                    // One that has no type was reported where it was read (invariant 6).
                    if !matches!(self.expr_quiet(expr), Ty::Error) {
                        self.require_mutable(expr);
                    }
                }
                if *mutable && self.hook_type(inner.id, &inner.ty).is_some() {
                    self.refuse_hook_lent(e.span);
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
                            "is a member of a packed struct",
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
                let ty = Ty::Ref { mutable: *mutable, inner: Arc::new(pointee) };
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
                            let why = match &**i {
                                Ty::Named { sym, .. } => self.cx.why_handle(*sym),
                                _ => None,
                            };
                            let why = match why {
                                Some(why) => format!("`{n}` is {why}"),
                                None => format!("its header only declares `{n}`"),
                            };
                            self.cx.error_help(
                                codes::OPAQUE_BY_VALUE,
                                e.span,
                                format!("`{n}` cannot be read out of a pointer"),
                                "its size is unknown here",
                                format!(
                                    "{why}, so it is a handle: pass \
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
                        // `x ^= x >> 3`: C's xor in place (T-1245).
                        let end = e.span.end;
                        let assigned = self.cx.text(Span { start: end, end: end + 1 });
                        let help = if t.is_integral() && assigned == Some("=") {
                            "xor in place is `^^=`, as xor is `^^`; `^` after a pointer follows it, \
                             `p^ = v` (spec §11.1)"
                        } else {
                            "postfix `^` dereferences a `^T`; `.` already reaches through \
                             pointers on its own (spec §5.2)"
                        };
                        self.cx.error_help(
                            codes::NOT_DEREFERENCEABLE,
                            e.span,
                            format!("`{n}` cannot be dereferenced"),
                            "not a pointer",
                            help,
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
                    if let Some((v, suffix)) = self.whole_number(operand) {
                        let want = suffix.or_else(|| expected.map(|t| self.subst(t)));
                        if let Some(Ty::Int(i)) = want {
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
                // A `&i32` is read as its number here as it is beside a `+` (spec §5.2).
                let c = self.read_operand(c, operand);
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
                        self.require_bool(&t, operand.span, "!");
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
                let made = self.mk(e, ty, hir::ExprKind::Unary { op: *op, operand: c.id });
                if *op == UnaryOp::Neg {
                    self.note_constant_sum(&made, e);
                }
                made
            }
            ExprKind::Binary { op, lhs, rhs } => self.binary(*op, lhs, rhs, e, expected),
            ExprKind::Cast { expr, ty } => {
                let target = self.cx.lower_type(ty);
                let target = self.subst(&target);
                // `"x" as cstr`: a literal is typed by what it is cast to (spec §18.39). Only
                // for `cstr`, so a numeric literal still meets its cast as `{integer}`.
                // One past an `i32` is typed here, as `wide_operand` says.
                let wide = self.wide_operand(expr);
                let hint = matches!(target, Ty::CStr).then_some(&target).or(wide.as_ref());
                let mark = self.hir.mark();
                let from = self.expr(expr, hint);
                self.address_until_0_7(&from.ty, &target, e.span);
                let from = self.held_operand(from, expr.span);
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
                        // A `List<{unknown}>` has had its error where it was made.
                        None if mentions_error(&a) || mentions_error(&b) => Ty::Error,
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
                self.mk(e, Ty::Range(Arc::new(elem)), kind)
            }
            ExprKind::Index { base, index }
                if matches!(index.kind, ExprKind::Range { inclusive: false, .. }) =>
            {
                let ExprKind::Range { start, end, .. } = &index.kind else { unreachable!() };
                self.slice_range(e, base, start.as_deref(), end.as_deref())
            }
            ExprKind::Index { base, index } => {
                if let Some(c) = self.field_read(e, base, index) {
                    return c;
                }
                let reached_into = std::mem::replace(&mut self.reaching_into, true);
                let b = self.expr(base, None);
                let b = self.read_to_one(base.span, b);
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
                let mut i = self.expr(index, Some(&want));
                // `xs[i]` with `i` a `&i32`, as a loop by reference binds it: the number it
                // refers to, as an operator's operand is (spec §5.2, D-0132).
                if !by_impl {
                    i = self.read_operand(i, index);
                }
                // A type with no `Index` at all is told so, whatever the index is.
                let no_impl = !by_impl
                    && matches!(b.ty.peeled_refs(), Ty::Named { sym, .. }
                        if !matches!(self.cx.table.get(*sym), Some(ItemSig::Enum { .. })));
                if !by_impl && !no_impl && !i.ty.is_wildcard() && !i.ty.is_integral() {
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
                        let help = self.no_index_help(*sym, &n);
                        self.cx.error_help(
                            codes::NOT_INDEXABLE,
                            base.span,
                            format!("`{n}` cannot be indexed"),
                            "no `Index` implementation",
                            help,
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
                // An array's or a slice's own element, of one behind a pointer, is read through it
                // no less (T-1401).
                if matches!(b.ty.peeled_refs(), Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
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
                let called = self.method_callee.take() == Some(e.span);
                self.member_use = match used {
                    MemberUse::Vouched(1) => MemberUse::Read,
                    MemberUse::Vouched(n) => MemberUse::Vouched(n - 1),
                    _ => MemberUse::Into,
                };
                let b = self.expr(base, None);
                let b = self.read_to_one(base.span, b);
                self.reaching_into = reached_into;
                if called {
                    self.method_callee = Some(e.span);
                }
                // Nothing is read of what never comes, `panic!(…).x`.
                if matches!(b.ty, Ty::Never) {
                    return b;
                }
                if matches!(b.ty.peeled_refs(), Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
                    self.require_unsafe(e.span, "reaching through a `^T` with `.`");
                }
                let (ty, index) = self.field_type(&b.ty, name, base.span);
                // A C union's member is whatever was last written through any of them, so
                // reading one whose type not every bit pattern is, a `bool`, an enum, a
                // pointer, is undefined unless the program knows it was the one written
                // (spec §15.2, D-0041, T-0380). A number is safe to read: any bits are one.
                if matches!(used, MemberUse::Read)
                    && self.cx.table.has_invalid_values(&ty)
                    && self.in_c_union(base, &b.ty, &name.name)
                {
                    let n = self.cx.name_of(&ty);
                    // One with a tag is read by it (D-0237).
                    let tagged = b.ty.peeled().named().is_some_and(|s| {
                        self.cx.table.foreign_tags.get(&s).is_some_and(|t| {
                            t.members.iter().any(|m| m.path == [name.name.as_str()])
                        })
                    });
                    let help = match tagged {
                        true => format!(
                            "a `{n}` has bit patterns that are no value, and the tag says whether \
                             one is there: read it in a `switch` on the whole, `case {0}(m) {{ … }}`, \
                             or in `unsafe {{ … }}` where the program knows `{0}` is (spec §15.2)",
                            name.name
                        ),
                        false => format!(
                            "a `{n}` has bit patterns that are no value, and nothing records \
                             which member was written last. Wrap the read in `unsafe {{ … }}` \
                             where the program knows `{}` holds one; a number member is safe \
                             to read (spec §15.2)",
                            name.name
                        ),
                    };
                    self.require_unsafe_because(
                        e.span,
                        &format!("reading `{}`, a `{n}` in a C union,", name.name),
                        help,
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
                // An imported C array member is a value where its elements are plain data, read
                // and written by its bytes (§15.2, D-0230). One in a packed struct, where it may
                // start at any byte, is only reached into.
                if !reached_into && self.c_array_not_a_value(base, &ty) {
                    let n = self.cx.name_of(&ty);
                    self.cx.error_help(
                        codes::C_ARRAY_BY_VALUE,
                        e.span,
                        format!("`{}` is a C array member that is not a value here", name.name),
                        format!("this `{n}` cannot be copied whole"),
                        "read or assign its elements, by index; a C array is copied where its \
                         elements are plain data and its struct is not packed (spec §15.2)",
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
                    None => self.call(callee, args, expected, e),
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
                self.wait_with_arm(&block, e.span);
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
                let block = self.mk(e, c.ty, hir::ExprKind::Block(c.id));
                self.wait_with_arm(&block, e.span);
                block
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
                        self.if_let_bindings.push((self.at, local));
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
                        self.arm_value = wanted;
                        let other = self.own_expr(else_expr, expected);
                        // The parser only ever produces a block or another `if` here, and
                        // both are single expressions, so the branch is one HIR block.
                        let block = self.hir.block(else_expr.span, vec![]);
                        let stmt = self.hir.stmt(else_expr.span, hir::StmtKind::Expr(other.id));
                        self.hir.set_block_stmts(block, vec![stmt]);
                        let ty = if cond_refused && join(&then.ty, &other.ty).is_none() {
                            Ty::Error
                        } else {
                            let end = match &else_expr.kind {
                                ExprKind::Block(b) => ArmEnd::of(b, else_expr.span),
                                _ => ArmEnd::Value(else_expr),
                            };
                            let arms = [
                                (then.ty.clone(), ArmEnd::of(&i.then, i.then.span)),
                                (other.ty.clone(), end),
                            ];
                            self.join_arms(&arms, expected, "if", wanted)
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
                if self.leaves_defer(e.span, "return", None) {
                    // What it would have returned is held to nothing: there is one mistake.
                    if let Some(value) = v {
                        self.expr(value, None);
                    }
                    return self.mk(e, Ty::Never, hir::ExprKind::Error);
                }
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
                        // What a closure returns says what a type parameter is (`own_expr`).
                        self.keeps_static = self.body_returns.is_some();
                        let c = self.expr(expr, Some(&want));
                        value = Some(c.id);
                        let t = c.ty;
                        if let Some(seen) = &mut self.body_returns {
                            seen.push(t.clone());
                        }
                        // `return error(...)` is the failure case of a `!->` function
                        // (spec §9.1); its payload is `Never`, so it unifies with any
                        // success type and only the signature has to be checked.
                        if self.ret_unsaid.is_some()
                            && !matches!(t, Ty::Void | Ty::Never | Ty::Error | Ty::Fallible(_))
                        {
                            if self.ret_unsaid.replace(true) == Some(false) {
                                let n = self.cx.name_of(&t.defaulted());
                                self.cx.error_help(
                                    codes::TYPE_MISMATCH,
                                    expr.span,
                                    "this closure returns a value, and nothing says its type",
                                    format!("this is `{n}`"),
                                    format!(
                                        "a closure with no result type returns nothing, unless what \
                                         it is passed as says otherwise: write `-> {n}` before its \
                                         `{{` (spec §7.8)"
                                    ),
                                );
                            }
                        } else if let Ty::Fallible(inner) = &t {
                            if self.fallible {
                                // `return g()`: what `g` gives where it succeeds is what this
                                // function gives too (T-1092).
                                if !matches!(**inner, Ty::Never) {
                                    self.expect(&ret, inner, expr.span);
                                }
                            } else {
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
            // Taken by the query it is given to, before anything reads it as a value.
            ExprKind::MacroCall(_) | ExprKind::Type(_) | ExprKind::Error => {
                self.mk(e, Ty::Error, hir::ExprKind::Error)
            }
        }
    }

    /// `#load("path")`, a file's text as a `const &str`, or `#load_bytes("path")`, its bytes
    /// as a `const &[]u8` (spec §12.7, T-0441). The driver read the file before checking
    /// (`SourceMap::loaded`); the C holds its bytes, so it costs nothing at run time.
    fn load(&mut self, e: &Expr, name: &dz_ast::Ident, args: &[Expr]) -> Checked {
        let text = name.name == "load";
        let ty = if text { Ty::ConstStr } else { Ty::ConstSlice(Arc::new(Ty::Int(IntTy::U8))) };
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

    pub(super) fn mk(&mut self, e: &Expr, mut ty: Ty, kind: hir::ExprKind) -> Checked {
        if self.never_comes_back(&kind) {
            ty = Ty::Never;
        }
        if matches!(kind, hir::ExprKind::Call { .. } | hir::ExprKind::StructLit { .. }) {
            self.note_main_thread_value(e.span, &ty);
        }
        self.hir.expr(e.span, ty, kind)
    }

    /// Whether this is a call of a `#[no_return]` function, `Process::exit` among them, after which
    /// nothing runs (spec §12.8): it never gives a value, as `panic!` never does (T-1558, T-1570).
    fn never_comes_back(&self, kind: &hir::ExprKind) -> bool {
        let hir::ExprKind::Call { callee, .. } = kind else { return false };
        let sig = match callee {
            hir::Callee::Fn { sym, .. } => match self.cx.table.get(*sym) {
                Some(ItemSig::Fn(sig)) => Some(sig),
                _ => None,
            },
            hir::Callee::Method { owner, name, .. }
            | hir::Callee::BaseMethod { owner, name, .. }
            | hir::Callee::Assoc { owner, name, .. } => {
                self.cx.table.methods_sig(*owner).and_then(|s| s.methods.get(name))
            }
            _ => None,
        };
        sig.is_some_and(|s| s.no_return)
    }
}

/// Whether part of `t` is not known, an error having been said of it.
fn mentions_error(t: &Ty) -> bool {
    match t {
        Ty::Error => true,
        Ty::Named { args, .. } => args.iter().any(mentions_error),
        _ => false,
    }
}
