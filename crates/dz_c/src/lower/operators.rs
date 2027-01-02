//! Operators, casts and what is known when the program is built.

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    pub(super) fn binary(&mut self, op: BinaryOp, lhs: ExprId, rhs: ExprId, ty: &Ty) -> Expr {
        if op == BinaryOp::And {
            if let Some(whole) = self.compares_whole(lhs, rhs) {
                return whole;
            }
        }
        if matches!(op, BinaryOp::And | BinaryOp::Or) {
            let a = self.expr(lhs);
            let drops_before = self.stmt_drops.len();
            // In a list of its own from the start, so a value lent in it knows it is made on a
            // branch, and is declared above it (`held`, T-0994).
            self.out.push(Vec::new());
            let b = self.expr(rhs);
            let lifted = self.out.pop().expect("the list just pushed");
            if lifted.is_empty() {
                return Expr::binary(if op == BinaryOp::And { "&&" } else { "||" }, a, b);
            }
            // The right side lifted work: it may run only when the left side says so.
            let t = self.temp_of(&Ty::Bool, a);
            let mut then = lifted;
            then.push(Stmt::Assign { place: t.clone(), op: "=", value: b });
            // Its temporaries are made only there, so they are dropped there too, once the
            // answer is taken: at the end of the statement they are out of scope, and on the
            // path that skipped the right side they were never made (T-0452).
            let drops = self.stmt_drops.split_off(drops_before.min(self.stmt_drops.len()));
            for (place, glue) in drops.into_iter().rev() {
                then.push(Stmt::Expr(Expr::call(glue, vec![place])));
            }
            let cond =
                if op == BinaryOp::And { t.clone() } else { Expr::Unary("!", Box::new(t.clone())) };
            self.push(Stmt::If { cond, then, els: Vec::new() });
            return t;
        }
        let vals = self.args_in_order(&[lhs, rhs]);
        let (a, lt) = self.referred(vals[0].clone(), self.ty(lhs).clone());
        let (b, rt) = self.referred(vals[1].clone(), self.ty(rhs).clone());
        // `2 == wielded` is `wielded == 2`: the optional's comparison wants it on the left.
        let (a, b, lt, rt, lhs, rhs) = if matches!(op, BinaryOp::Eq | BinaryOp::Ne)
            && matches!(rt.peeled_refs(), Ty::Optional(_))
            && !matches!(lt.peeled_refs(), Ty::Optional(_))
        {
            (b, a, rt, lt, rhs, lhs)
        } else {
            (a, b, lt, rt, lhs, rhs)
        };
        let peeled = lt.peeled_refs().clone();
        match op {
            BinaryOp::Eq
            | BinaryOp::Ne
            | BinaryOp::Lt
            | BinaryOp::Gt
            | BinaryOp::Le
            | BinaryOp::Ge => {
                let sym = match op {
                    BinaryOp::Eq => "==",
                    BinaryOp::Ne => "!=",
                    BinaryOp::Lt => "<",
                    BinaryOp::Gt => ">",
                    BinaryOp::Le => "<=",
                    _ => ">=",
                };
                // `x == x` where C compares with its own operator: its answer, which Dazzle
                // warned about (DZ0923), so the C compiler has nothing to warn of (T-0622).
                // Not a float's, whose `x == x` is false for a NaN, and which C does not warn
                // about; nor a type whose `==` is a function, which may say anything.
                let itself = !matches!(peeled, Ty::Float(_)) && same_place(self.body, lhs, rhs);
                let sym_or_answer = |a: Expr, b: Expr| {
                    if itself {
                        let always = matches!(op, BinaryOp::Eq | BinaryOp::Le | BinaryOp::Ge);
                        Expr::raw(if always { "true" } else { "false" })
                    } else {
                        Expr::binary(sym, a, b)
                    }
                };
                match &peeled {
                    // Equality is the lengths first, then one `memcmp`: no three-way order,
                    // which costs a call and the comparison of lengths after it (T-0341).
                    Ty::Str | Ty::ConstStr if matches!(op, BinaryOp::Eq | BinaryOp::Ne) => {
                        let eq = Expr::call("dz_str_eq", vec![a, b]);
                        if matches!(op, BinaryOp::Eq) {
                            eq
                        } else {
                            Expr::Unary("!", Box::new(eq))
                        }
                    }
                    Ty::Str | Ty::ConstStr => {
                        let cmp = Expr::call("dz_str_cmp", vec![a, b]);
                        Expr::binary(sym, cmp, Expr::raw("0"))
                    }
                    // Two trait objects are the same when their objects are.
                    Ty::Ptr { .. } | Ty::OwnPtr { .. }
                        if self.g.trait_object(&peeled).is_some() =>
                    {
                        sym_or_answer(a.field("data"), b.field("data"))
                    }
                    Ty::Int(_)
                    | Ty::Float(_)
                    | Ty::Bool
                    | Ty::Char
                    | Ty::Ptr { .. }
                    | Ty::OwnPtr { .. }
                    | Ty::RawCStr => sym_or_answer(a, b),
                    Ty::Named { sym: s, .. } if self.g.is_enum(*s) => sym_or_answer(a, b),
                    // Two plain functions, as the C pointers they are: the same function or
                    // not (spec §5.4, T-0612). The checker refuses a `view fn` and an order.
                    // Each version of code that can be swapped has its own address for one.
                    Ty::Fn { view: false, .. } if self.g.ws.hot => {
                        let one = |f| Expr::call("dz_hot_fn_of", vec![Expr::cast("dz_hot_any", f)]);
                        sym_or_answer(one(a), one(b))
                    }
                    Ty::Fn { view: false, .. } => sym_or_answer(a, b),
                    Ty::Optional(inner)
                        if matches!(self.body.expr(rhs).kind, ExprKind::NoneOpt)
                            || matches!(self.body.expr(lhs).kind, ExprKind::NoneOpt) =>
                    {
                        let (o, o_id) = if matches!(self.body.expr(rhs).kind, ExprKind::NoneOpt) {
                            (a, lhs)
                        } else {
                            (b, rhs)
                        };
                        // An optional the expression made, a call's result most often, is a
                        // temporary only its `has` is read of: dropped at the statement's
                        // end, as any other (spec §6.5). `Process::env("PATH") != none`
                        // leaked the variable's text.
                        let oty = self.ty(o_id).clone();
                        let o = match self.g.drop_glue(&oty) {
                            Some(_) if !matches!(oty, Ty::Ref { .. }) => self.unowned(o_id, o),
                            _ => o,
                        };
                        let (has, _) = opt_parts(o, self.g.niche(inner));
                        // The answer is a `bool`, which may be passed by its address.
                        let has = match self.g.niche(inner) || self.g.flag_type(inner) == "bool" {
                            true => has,
                            false => Expr::binary("!=", has, Expr::raw("0")),
                        };
                        if op == BinaryOp::Eq {
                            Expr::Unary("!", Box::new(has))
                        } else {
                            has
                        }
                    }
                    // Two optionals of a plain value, or of text, are equal when both are
                    // empty or both hold equal values (spec §5.6, §9.4): `image.uri() ==
                    // "planks.png"` compares the text (T-0735).
                    Ty::Optional(inner)
                        if matches!(op, BinaryOp::Eq | BinaryOp::Ne)
                            && (self.plain_eq(inner)
                                || matches!(**inner, Ty::Str | Ty::ConstStr)) =>
                    {
                        let text = matches!(**inner, Ty::Str | Ty::ConstStr);
                        let b = self.coerce(b, &rt, &peeled);
                        let a = if a.is_simple() { a } else { self.temp_of(&peeled, a) };
                        let b = if b.is_simple() { b } else { self.temp_of(&peeled, b) };
                        let same_has =
                            Expr::binary("==", a.clone().field("has"), b.clone().field("has"));
                        let same_value = if text {
                            Expr::call(
                                "dz_str_eq",
                                vec![a.clone().field("value"), b.field("value")],
                            )
                        } else {
                            Expr::binary("==", a.clone().field("value"), b.field("value"))
                        };
                        let empty_or_same = Expr::binary(
                            "||",
                            Expr::Unary("!", Box::new(a.field("has"))),
                            same_value,
                        );
                        let eq = Expr::binary("&&", same_has, empty_or_same);
                        if op == BinaryOp::Eq {
                            eq
                        } else {
                            Expr::Unary("!", Box::new(eq))
                        }
                    }
                    // One side never gives a value, `x == return`: it has left by now, and what
                    // is written after it only has to be C (T-1552).
                    Ty::Never => Expr::raw("false"),
                    other => {
                        let what = format!("comparing {other:?}");
                        self.unsupported(what)
                    }
                }
            }
            _ => {
                let at = self.body.expr(lhs).span;
                self.arith(op, ty, a, b, at)
            }
        }
    }

    /// Arithmetic on `ty`. A sum that does not fit its type stops the program in a debug build,
    /// and wraps in a release one (spec §5.1, [`Self::stops_at_overflow`]).
    /// `at` is where the operation is written, which a division by zero names.
    pub(super) fn arith(
        &mut self,
        op: BinaryOp,
        ty: &Ty,
        a: Expr,
        b: Expr,
        at: dz_span::Span,
    ) -> Expr {
        let sym = match op {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Rem => "%",
            BinaryOp::Shl => "<<",
            BinaryOp::Shr => ">>",
            BinaryOp::BitAnd => "&",
            BinaryOp::BitXor => "^",
            BinaryOp::BitOr => "|",
            _ => "?",
        };
        match ty {
            Ty::Int(i) => {
                let c = int_name(*i);
                let stops = match op {
                    BinaryOp::Add => Some("sum"),
                    BinaryOp::Sub => Some("diff"),
                    BinaryOp::Mul => Some("prod"),
                    // Only `MIN / -1` does not fit, so a literal divisor that is not -1 needs no test.
                    BinaryOp::Div if i.is_signed() => Some("quot"),
                    _ => None,
                };
                if let Some(what) = stops.filter(|_| self.stops_at_overflow()) {
                    let other = |n: i128| n != 0 && n != -1;
                    if what != "quot" || !literal_int(&b).is_some_and(other) {
                        let where_ = self.location(at).addr();
                        return Expr::call(format!("dz_{what}_{}", i.name()), vec![a, b, where_]);
                    }
                }
                match op {
                    BinaryOp::Div | BinaryOp::Rem => {
                        let f = format!(
                            "dz_{}_{}",
                            if op == BinaryOp::Div { "div" } else { "rem" },
                            i.name()
                        );
                        // A literal divisor other than 0 and -1 cannot make C's operator
                        // undefined, so it is C's, which a C compiler folds as it likes.
                        if literal_int(&b).is_some_and(|n| n != 0 && n != -1) {
                            let sym = if op == BinaryOp::Div { "/" } else { "%" };
                            return Expr::cast(c, Expr::binary(sym, a, b));
                        }
                        let where_ = self.location(at).addr();
                        Expr::call(f, vec![a, b, where_])
                    }
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => wrapped(sym, *i, a, b),
                    BinaryOp::Shl | BinaryOp::Shr => {
                        // The shift count is taken modulo the width, as on the machine.
                        let bits = int_bits(*i);
                        let count = Expr::binary(
                            "&",
                            Expr::cast("unsigned", b),
                            Expr::raw(format!("{}", bits - 1)),
                        );
                        if op == BinaryOp::Shl {
                            let u = wrapping_of(*i);
                            Expr::cast(c, Expr::binary("<<", Expr::cast(u, a), count))
                        } else {
                            Expr::cast(c, Expr::binary(">>", a, count))
                        }
                    }
                    _ => Expr::cast(c, Expr::binary(sym, a, b)),
                }
            }
            // `0.0 / 0.0` is NaN, but MSVC rejects a constant float division by zero (C2124).
            Ty::Float(f) if op == BinaryOp::Div && is_zero_literal(&b) => {
                let f = if *f == FloatTy::F32 { "dz_fdiv_f32" } else { "dz_fdiv_f64" };
                Expr::call(f, vec![a, b])
            }
            // C's `%` takes integers only: a float's is `fmod`'s remainder, the dividend's sign
            // (spec §5.1, T-0730).
            Ty::Float(f) if op == BinaryOp::Rem => {
                Expr::call(if *f == FloatTy::F32 { "fmodf" } else { "fmod" }, vec![a, b])
            }
            _ => Expr::binary(sym, a, b),
        }
    }

    pub(super) fn cast(&mut self, v: Expr, from: &Ty, to: &Ty) -> Expr {
        // A pointer to an implementation, made a trait object (spec §7.6).
        if let Some(trait_sym) = self.g.trait_object(to) {
            if self.g.trait_object(from).is_some() {
                return v;
            }
            // A reference to one, `index_mut`'s `&mut &Named` read into a `let t`: the
            // object it refers to, not a table for `&Named` as if that were the type (T-0689).
            if let Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } = from {
                if self.g.trait_object(inner) == Some(trait_sym) {
                    return v.deref();
                }
            }
            let concrete = from.peeled().clone();
            let handle = self.g.c_ty(to);
            let thin = self.g.thin_trait(trait_sym);
            if matches!(v, Expr::Raw(ref s) if s == "NULL") {
                let words = if thin { 1 } else { 2 };
                return Expr::Compound(handle, vec![Expr::raw("NULL"); words]);
            }
            let data = match from {
                // What a `&` of a text is in C is the text (`lends_view`).
                Ty::Ref { .. } if lends_view(from) => v.addr(),
                Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. } => v,
                _ => v.addr(),
            };
            if thin {
                // The object holds its table (D-0103).
                return Expr::Compound(handle, vec![Expr::cast("void*", data)]);
            }
            let vt = self.g.vtable(trait_sym, &concrete);
            return Expr::Compound(
                handle,
                vec![Expr::cast("void*", data), Expr::raw(format!("&{vt}"))],
            );
        }
        // A trait object as another pointer or an address is the object it refers to (spec §10.6).
        let v = if self.g.trait_object(from).is_some() { v.field("data") } else { v };
        let views =
            |t: &Ty| matches!(t, Ty::Str | Ty::ConstStr | Ty::Slice { .. } | Ty::ConstSlice(_));
        if views(from) && views(to) && self.g.mangle(from) != self.g.mangle(to) {
            // `str` and `[]u8` have the same layout and are two C types.
            let v = if v.is_simple() { v } else { self.temp_of(from, v) };
            let c = self.g.c_ty(to);
            let ptr_c = match to {
                Ty::Str | Ty::ConstStr => "const uint8_t*".to_owned(),
                Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => format!("{}*", self.g.c_ty(elem)),
                _ => "void*".to_owned(),
            };
            return Expr::Compound(
                c,
                vec![Expr::cast(ptr_c, v.clone().field("ptr")), v.field("len")],
            );
        }
        match (from, to) {
            (Ty::Str | Ty::ConstStr, Ty::Str | Ty::ConstStr) => v,
            // `c as str` (spec §5.3): the C string, measured; a null one is empty.
            (Ty::CStr | Ty::ConstCStr | Ty::RawCStr, Ty::Str | Ty::ConstStr) => {
                Expr::call("dz_cstr_as_str", vec![v])
            }
            (a, b) if views(a) && views(b) => v,
            // Out of range saturates and NaN is 0, where C leaves it undefined (spec §11).
            (Ty::Float(_), Ty::Int(i)) => Expr::call(format!("dz_f2i_{}", i.name()), vec![v]),
            // One of 2^63 or more, which TCC rounds twice (T-1598). A literal it converts itself.
            (Ty::Int(IntTy::U64 | IntTy::Usize), Ty::Float(f)) if !is_constant(&v) => {
                Expr::call(if *f == FloatTy::F32 { "dz_u2f_f32" } else { "dz_u2f_f64" }, vec![v])
            }
            // A function to or from a data pointer (T-0094), through an integer: C leaves
            // the direct conversion out of the standard, and MSVC warns of it at `/W4`.
            (Ty::Fn { .. } | Ty::Optional(_), Ty::Ptr { .. })
            | (Ty::Ptr { .. }, Ty::Fn { .. } | Ty::Optional(_)) => {
                let c = self.g.c_ty(to);
                Expr::cast(c, Expr::cast("uintptr_t", v))
            }
            (_, Ty::Int(_) | Ty::Float(_) | Ty::Char | Ty::Bool)
            | (_, Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::RawCStr | Ty::CStr | Ty::ConstCStr) => {
                let c = self.g.c_ty(to);
                Expr::cast(c, v)
            }
            (Ty::Ref { .. }, Ty::Ref { .. }) => v,
            // Bits to a `#[flags]` enum, which is its backing integer in C (D-0175).
            (Ty::Int(_) | Ty::IntLit, t) if self.g.table.is_flags_enum(t) => {
                let c = self.g.c_ty(to);
                Expr::cast(c, v)
            }
            _ if from == to => v,
            _ => {
                let what = format!("a conversion from {from:?} to {to:?}");
                self.unsupported(what)
            }
        }
    }

    /// Whether a statement is an `if` known not to run, a log call below the build's level
    /// (spec §12.9) being one: nothing of it is written, its line neither.
    pub(super) fn never_runs(&self, s: &hir::Stmt) -> bool {
        let StmtKind::Expr(e) = s.kind else { return false };
        match self.body.expr(e).kind {
            ExprKind::If { cond, else_branch: None, .. } => self.folded_cond(cond) == Some(false),
            _ => false,
        }
    }

    /// The answer of a condition made only of what is known at compile time (spec §8.3):
    /// `bool` literals and type queries, `!`, and `&&` and `||` of two such, and a comparison
    /// of two numbers so known, `T::count` and literals. `T::size` and `T::align` are the C
    /// compiler's to know, so a comparison of them is emitted, and the C compiler folds it.
    pub(super) fn folded_cond(&self, e: ExprId) -> Option<bool> {
        match &self.body.expr(e).kind {
            ExprKind::Bool(b) => Some(*b),
            ExprKind::TypeQuery { ty, query } => {
                let table = self.g.table;
                match query {
                    hir::TypeQuery::IsTriviallyCopyable => Some(table.trivially_copyable(ty)),
                    hir::TypeQuery::IsRelocatable => Some(table.relocatable(ty)),
                    hir::TypeQuery::IsCopyable => Some(table.copyable(ty)),
                    hir::TypeQuery::HasDrop => Some(table.needs_drop(ty)),
                    hir::TypeQuery::CountedAcrossThreads => {
                        Some(self.g.shared_counts.counted_across_threads(table, ty))
                    }
                    hir::TypeQuery::ComparedByBytes => Some(compared_by_bytes(ty)),
                    _ => None,
                }
            }
            ExprKind::Unary { op: UnaryOp::Not, operand } => Some(!self.folded_cond(*operand)?),
            ExprKind::Binary { op: BinaryOp::And, lhs, rhs } => {
                Some(self.folded_cond(*lhs)? & self.folded_cond(*rhs)?)
            }
            ExprKind::Binary { op: BinaryOp::Or, lhs, rhs } => {
                Some(self.folded_cond(*lhs)? | self.folded_cond(*rhs)?)
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let ordered = |a: i128, b: i128| match op {
                    BinaryOp::Eq => Some(a == b),
                    BinaryOp::Ne => Some(a != b),
                    BinaryOp::Lt => Some(a < b),
                    BinaryOp::Gt => Some(a > b),
                    BinaryOp::Le => Some(a <= b),
                    BinaryOp::Ge => Some(a >= b),
                    _ => None,
                };
                match (self.folded_number(*lhs), self.folded_number(*rhs)) {
                    (Some(a), Some(b)) => ordered(a, b),
                    _ => {
                        let (a, b) = (self.folded_cond(*lhs)?, self.folded_cond(*rhs)?);
                        match op {
                            BinaryOp::Eq => Some(a == b),
                            BinaryOp::Ne => Some(a != b),
                            _ => None,
                        }
                    }
                }
            }
            _ => None,
        }
    }

    /// Integer arithmetic on literals alone, as the value it makes.
    pub(super) fn folded_int(&self, e: ExprId) -> Option<i128> {
        let bits = self.g.ws.target.pointer_bits();
        folded_int(self.body, e, bits, None, self.stops_at_overflow())
    }

    /// Whether a sum that does not fit its type stops the program here (spec §5.1, D-0063): in a
    /// debug build, and in a release one where the program's `check_overflow` says so, or that of
    /// the module this body is written in. A generic's instance, a closure and a default are their
    /// writer's, and what a macro makes is a part of the body its invocation is in.
    pub(super) fn stops_at_overflow(&self) -> bool {
        let asked = || {
            let of = self.g.res.module_of_file(self.body.file);
            of.is_some_and(|m| self.g.ws.module(m).build.check_overflow)
        };
        self.g.checks_overflow || asked()
    }

    /// A number known at compile time: a literal, arithmetic of literals, or `T::count`.
    fn folded_number(&self, e: ExprId) -> Option<i128> {
        match &self.body.expr(e).kind {
            ExprKind::TypeQuery { ty, query: hir::TypeQuery::Count } => match ty {
                Ty::Tuple(ts) => Some(ts.len() as i128),
                _ => Some(1),
            },
            _ => self.folded_int(e),
        }
    }

    pub(super) fn type_query(&mut self, t: &Ty, query: hir::TypeQuery) -> Expr {
        let flag = |b: bool| Expr::raw(if b { "true" } else { "false" });
        match query {
            hir::TypeQuery::Size => {
                let c = self.g.c_ty(t);
                Expr::raw(format!("sizeof({c})"))
            }
            hir::TypeQuery::Align => {
                let c = self.g.c_ty(t);
                Expr::raw(format!("_Alignof({c})"))
            }
            hir::TypeQuery::IsTriviallyCopyable => flag(self.g.table.trivially_copyable(t)),
            hir::TypeQuery::IsRelocatable => flag(self.g.table.relocatable(t)),
            hir::TypeQuery::IsCopyable => flag(self.g.table.copyable(t)),
            hir::TypeQuery::HasDrop => flag(self.g.table.needs_drop(t)),
            hir::TypeQuery::CountedAcrossThreads => {
                flag(self.g.shared_counts.counted_across_threads(self.g.table, t))
            }
            hir::TypeQuery::ComparedByBytes => flag(compared_by_bytes(t)),
            hir::TypeQuery::Count => match t {
                Ty::Tuple(ts) => Expr::raw(format!("{}", ts.len())),
                _ => Expr::raw("1"),
            },
            // The type as its source writes it (spec §5.5), at this instance when in a generic
            // (T-0586): a `&str` of a literal, as a string literal is.
            hir::TypeQuery::Name => {
                let name = dz_check::type_name(self.g.res, t);
                let n = self.g.string_literal(&name);
                Expr::raw(format!("dz_str_of({n}, {})", name.len()))
            }
        }
    }
}

/// `compared_by_bytes(T)` of `std`, where [`hir::TypeQuery::ComparedByBytes`] says of what.
fn compared_by_bytes(t: &Ty) -> bool {
    matches!(t, Ty::Int(_) | Ty::Bool | Ty::Char)
}

/// The integer `e` is, where it is written as one.
fn literal_int(e: &Expr) -> Option<i128> {
    match e {
        Expr::Raw(t) => t.trim_end_matches(['u', 'U', 'l', 'L']).parse().ok(),
        _ => None,
    }
}

/// `a + b`, `a - b` or `a * b` of `i`, which wraps: a release build's sum, and `wrapping_add` and its
/// like in every build, so that one written out costs what the other does.
pub(crate) fn wrapped(sym: &'static str, i: IntTy, a: Expr, b: Expr) -> Expr {
    let c = int_name(i);
    if !i.is_signed() && int_bits(i) >= 32 {
        return Expr::cast(c, Expr::binary(sym, a, b));
    }
    let u = wrapping_of(i);
    Expr::cast(c, Expr::binary(sym, wrapping_operand(u, c, a), Expr::cast(u, b)))
}
