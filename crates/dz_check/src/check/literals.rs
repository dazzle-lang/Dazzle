//! The type a number literal takes, from its context or from its uses (spec §2.5).

use super::*;

impl Body<'_, '_> {
    /// The type a block produces: its final expression statement, or `void`.
    /// Is this an untyped literal, or arithmetic of nothing but untyped literals, `7` or
    /// `60 * 60`? What `let` binds from it has §2.5's default type (T-0475).
    pub(super) fn literal_only(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Int(text) | ExprKind::Float(text) => {
                crate::literal_suffix_type(text).is_none()
            }
            ExprKind::Unary { op: dz_ast::UnaryOp::Neg, operand: expr } => self.literal_only(expr),
            ExprKind::Binary { lhs, rhs, .. } => self.literal_only(lhs) && self.literal_only(rhs),
            ExprKind::Path(_) => self.foreign_number(e),
            _ => false,
        }
    }

    /// The value of the imported integer constant `e` names, a macro or an enumerator, which
    /// behaves as a literal of that value does wherever one may stand (spec §15.2, D-0038).
    pub(super) fn foreign_int(&self, e: &Expr) -> Option<i128> {
        self.cx.table.foreign_ints.get(&self.foreign_const(e)?).copied()
    }

    /// Whether `e` names an imported constant with no type of its own, an integer or a float.
    pub(super) fn foreign_number(&self, e: &Expr) -> bool {
        self.foreign_const(e).is_some_and(|sym| {
            matches!(self.cx.table.get(sym), Some(ItemSig::Const(t)) if t.is_untyped_literal())
        })
    }

    /// The constant `e` names, where no local has its name.
    fn foreign_const(&self, e: &Expr) -> Option<SymbolId> {
        let ExprKind::Path(p) = &e.kind else { return None };
        if self.cx.table.foreign_ints.is_empty() {
            return None;
        }
        if p.segments.len() == 1 && self.local(&p.segments[0].name.name).is_some() {
            return None;
        }
        let (sym, used) = self.path_head(p)?;
        (used == p.segments.len() && self.cx.res.symbol(sym).kind == SymbolKind::Const)
            .then_some(sym)
    }

    /// The integer `e` is, written as a literal or named as an imported constant, and the
    /// type its suffix gives it.
    pub(super) fn whole_number(&self, e: &Expr) -> Option<(i128, Option<Ty>)> {
        match &e.kind {
            ExprKind::Int(text) => {
                Some((parse_int_literal(text)?, crate::literal_suffix_type(text)))
            }
            ExprKind::Path(_) => Some((self.foreign_int(e)?, None)),
            _ => None,
        }
    }

    /// An untyped integer, `7`, `-7` or an imported constant, as written: no suffix (§2.5).
    /// Its own span.
    pub(super) fn untyped_int(&self, e: &Expr) -> Option<Span> {
        match &e.kind {
            ExprKind::Int(text) if crate::literal_suffix_type(text).is_none() => Some(e.span),
            ExprKind::Path(_) => self.foreign_int(e).map(|_| e.span),
            ExprKind::Unary { op: dz_ast::UnaryOp::Neg, operand } => self.untyped_int(operand),
            _ => None,
        }
    }

    /// The type a number past an `i32` with nothing to type it is converted from by `as`:
    /// whole, not cut to an `i32` first. An `i64` for `-5000000000`, as for a literal with no
    /// minus (T-0391, T-0813), and for an imported constant the first of `i64` and `u64` that
    /// holds it, since C's text for one is read at its type (T-0949).
    pub(super) fn wide_operand(&self, e: &Expr) -> Option<Ty> {
        let past = |v: i128| (v < i32::MIN as i128 || v > i32::MAX as i128).then_some(v);
        let holds = |v: i128| match v > i64::MAX as i128 {
            true => Ty::Int(IntTy::U64),
            false => Ty::Int(IntTy::I64),
        };
        if let ExprKind::Unary { op: dz_ast::UnaryOp::Neg, operand } = &e.kind {
            let (v, None) = self.whole_number(operand)? else { return None };
            return (-v < i32::MIN as i128).then_some(Ty::Int(IntTy::I64));
        }
        self.foreign_int(e).and_then(past).map(holds)
    }

    /// Whether `e` is made of number literals, imported constants and operators alone,
    /// `(3 - 3)` or `-2.5`: what has no type but a literal's, and can be checked again with
    /// one at no cost (D-0134).
    pub(super) fn literals_only(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Int(_) | ExprKind::Float(_) => true,
            ExprKind::Path(_) => self.foreign_number(e),
            ExprKind::Unary { operand, .. } => self.literals_only(operand),
            ExprKind::Binary { lhs, rhs, .. } => self.literals_only(lhs) && self.literals_only(rhs),
            _ => false,
        }
    }

    /// Is `e` a number written out, `0.5`, `-1` or `2.0 * 3.0`, or an imported constant, which
    /// has no type of its own until its context gives it one (spec §2.5)? Decided from the
    /// syntax and the names, so asking costs nothing: probing the left operand of every
    /// operator instead would check a long sum `a + b + c + …` once more at each level.
    pub(super) fn literal_shaped(&self, e: &Expr) -> bool {
        use BinaryOp::*;
        match &e.kind {
            ExprKind::Int(_) | ExprKind::Float(_) => true,
            ExprKind::Path(_) => self.foreign_number(e),
            ExprKind::Unary { op: UnaryOp::Neg | UnaryOp::BitNot, operand } => {
                self.literal_shaped(operand)
            }
            ExprKind::Binary {
                op: Add | Sub | Mul | Div | Rem | BitAnd | BitOr | BitXor | Shl | Shr,
                lhs,
                rhs,
            } => self.literal_shaped(lhs) && self.literal_shaped(rhs),
            _ => false,
        }
    }

    /// Remember that `local` is typed by the default of the literal at `origin`, where the
    /// source spells it in this file; a macro's binding has nowhere to write a type.
    pub(super) fn note_literal_typed(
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
            (self.at, local),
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
    pub(super) fn literal_typed_by_use(&mut self, before: usize, origin: Span, t: &Ty, at: Span) {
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
    pub(super) fn literal_reads_at(&self, span: Span, pending: bool) -> Vec<OwnLocal> {
        let key = (span.start, span.end);
        let ids: Vec<OwnLocal> = match self.operand_reads.get(&key) {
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
    pub(super) fn want_literal_type(&mut self, span: Span, ty: &Ty) {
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
    pub(super) fn want_from_operand(&mut self, x: &Expr, other: &Expr, other_ty: &Ty) {
        if !self.literal_reads_at(other.span, true).is_empty() || self.literal_only(other) {
            return;
        }
        let t = self.subst(other_ty);
        self.want_literal_type(x.span, &t);
    }

    /// `t + 1`: arithmetic whose operands are literal-typed bindings and literals stands
    /// for those bindings, so `take(t + 1)` wanting a `u64` wants it of `t`.
    pub(super) fn note_operand_reads(&mut self, e: &Expr, lhs: &Expr, rhs: &Expr) {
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
    pub(super) fn literal_retypes(&self) -> Vec<((u32, u32), (Ty, Span))> {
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
    pub(super) fn literal_typed_mismatch(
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

    /// `n as char` (spec §10.6, T-0394): a `char` is a Unicode scalar value (§5.1), and
    /// `as` never fails, so only an integer that is always one converts: a `u8`, every
    /// value of which is, or a constant that is one, `0x41 as char`. Any other is
    /// `char::from_u32(n)`, a `char?`. False, having said so, when `from` is refused.
    pub(super) fn integer_as_char(&mut self, from: &Ty, operand: &Expr, span: Span) -> bool {
        if !from.peeled().is_integral() || matches!(from.peeled(), Ty::Int(IntTy::U8)) {
            return true;
        }
        let scalar = |n: i128| (0..0xD800).contains(&n) || (0xE000..=0x10FFFF).contains(&n);
        match self.const_int(operand, None) {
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
}

/// An integer literal that nothing typed is an `i32` (spec §2.5), and must fit one, as a
/// literal given any other type must fit it: `let d = 3000000000` wrapped silently (T-0571).
/// Asked once its body is finished, since a later use may still type the literal (T-0475). So is
/// whether a sum of constants fits its type, `255 + 1` in a `u8` (T-1639).
///
/// A shift by a constant past the width of what it shifts is a warning, asked here for the same
/// reason. And a float literal its type holds only as infinity, `let x: f32 = 1e40` (T-0831).
pub(super) fn report_literals_past_type(cx: &mut Ctx, hir: &crate::build::BodyBuilder) {
    let file = cx.file;
    for (span, ty) in hir.floats_past_type() {
        let (name, max) = match ty {
            ty::FloatTy::F32 => ("f32", "3.4028235e38"),
            ty::FloatTy::F64 => ("f64", "1.7976931348623157e308"),
        };
        let text = cx
            .map
            .try_get(file)
            .and_then(|f| f.text().get(span.start as usize..span.end as usize).map(str::to_owned));
        let shown = text.map_or("this number".to_owned(), |t| format!("`{t}`"));
        cx.error_help(
            codes::LITERAL_OUT_OF_RANGE,
            span,
            format!("{shown} does not fit in `{name}`"),
            format!("outside the range of `{name}`"),
            format!("the largest value an `{name}` holds is {max} (spec §2.5)"),
        );
    }
    for (id, e) in &hir.constant_sums {
        if let Ty::Int(i) = hir.type_of(*id).peeled_refs().defaulted() {
            cx.refuse_overflow(e, i);
        }
    }
    for (span, by, width, ty) in hir.shifts_past_width(&cx.table.foreign_ints) {
        let name = cx.name_of(&ty);
        cx.warn_shift(file, span, by, width, &name);
    }
    for (span, v, named) in hir.untyped_past_default(&cx.table.foreign_ints) {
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
        if let Some(sym) = named {
            let name = &cx.res.symbol(sym).name;
            let (what, wide) =
                (format!("`{name}` is `{v}`"), if v > i64::MAX as i128 { "u64" } else { "i64" });
            cx.error_help(
                codes::LITERAL_OUT_OF_RANGE,
                span,
                format!("{what}, which does not fit in `i32`, the type a number with nothing to type it takes"),
                "outside the range of `i32`".to_owned(),
                format!(
                    "give it a type that holds it, `let n: {wide} = …` or `… as {wide}`; an imported \
                     constant has no type of its own, as a literal has none (spec §2.5, §15.2)"
                ),
            );
            continue;
        }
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

/// Whether `t` at its default is built as the literal `T{}`: a struct of the program's or
/// `std`'s with no constructors, and a field whose type is a struct, whose default may
/// build what a placement is wanted for. One of numbers and pointers stays its fields'
/// defaults, which never allocate.
pub(super) fn default_literal(cx: &Ctx, t: &Ty) -> bool {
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

/// Something of type `void` given where a value is needed: it was the C compiler that said so
/// (T-1552).
pub(super) fn report_nothing_as_a_value(cx: &mut Ctx, hir: &crate::build::BodyBuilder) {
    let file = cx.file;
    for span in hir.nothing_as_a_value() {
        // "expected `(i32, i32)`, found `(i32, void)`" has said it already.
        let said = |l: &dz_diag::Label| {
            l.file == file && l.primary && l.span.start <= span.start && span.end <= l.span.end
        };
        if cx.diags.iter().any(|d| d.labels.iter().any(said)) {
            continue;
        }
        cx.error_help(
            codes::TYPE_MISMATCH,
            span,
            "a value is needed here, and this gives none",
            "of type `void`",
            "a function that returns nothing is called in a statement of its own (spec §5.1)",
        );
    }
}
