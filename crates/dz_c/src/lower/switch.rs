//! `switch` (spec §10.3).

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    pub(super) fn switch(
        &mut self,
        subject: ExprId,
        arms: &[hir::Arm],
        default: Option<BlockId>,
        dest: Dest,
        at: dz_span::Span,
    ) {
        let sty = self.ty(subject).clone();
        let s = self.expr(subject);
        // A text is compared as the view, wherever it is kept.
        let (s, sty) = match is_view(sty.peeled_refs()) {
            true => (self.viewed(s, &sty), sty.peeled_refs().clone()),
            false => (s, sty),
        };
        let by_pointer = matches!(sty, Ty::Ref { .. });
        let peeled = sty.peeled_refs().clone();
        let is_union = matches!(&peeled, Ty::Named { sym, .. } if matches!(self.g.table.get(*sym), Some(ItemSig::Union { .. })));
        // A value the switch owns, not a place it reads: `switch rx.recv() or unreachable`,
        // whose C is the temporary the `or` filled, as simple as a local's name. Asked of the
        // Dazzle expression, since its C cannot tell the two apart (T-0639).
        let s = if s.is_simple() {
            if by_pointer {
                s
            } else {
                self.unowned(subject, s)
            }
        } else if !by_pointer && is_union && is_lvalue(&s) {
            // A union in a place, `g->item.kind`: an arm's `&mut` binding writes its payload,
            // so the switch reads it where it is, through a pointer taken once, never a copy
            // (T-0559). Only a union: an enum, an integer or a `str` is only compared, and a
            // pointer to a C library's enum would be typed with Dazzle's name for it, which
            // MSVC refuses (C4133).
            let c = self.g.c_ty(&sty);
            let name = self.fresh("t");
            self.push(Stmt::Decl { ty: format!("{c}*"), name: name.clone(), init: Some(s.addr()) });
            Expr::raw(name).deref()
        } else {
            // A value, `switch holder()`: the switch's own temporary, dropped when its
            // statement ends, or as a jump in an arm leaves it (T-0562). No arm moves its
            // payload out, since a payload that is not plain is bound by reference (DZ0403).
            let t = self.temp_of(&sty, s);
            if let Some(glue) = self.g.drop_glue(&sty) {
                self.stmt_drops.push((t.clone().addr(), glue));
            }
            t
        };
        let is_str = matches!(peeled, Ty::Str | Ty::ConstStr);
        // C's `case` takes an integer constant only: a `const` is a function in C, so a
        // `switch` with one among its cases is a chain of comparisons too.
        let literal = |l: &Self, v: ExprId| match &l.body.expr(v).kind {
            ExprKind::Int(_) | ExprKind::Char(_) | ExprKind::Bool(_) => true,
            ExprKind::Unary { op: UnaryOp::Neg, operand } => {
                matches!(l.body.expr(*operand).kind, ExprKind::Int(_))
            }
            _ => false,
        };
        let all_literal = arms.iter().all(|a| a.values.iter().all(|&v| literal(self, v)));
        if is_str || !all_literal {
            let subject = if by_pointer && !is_str { s.clone().deref() } else { s.clone() };
            // A chain of comparisons: C's `switch` takes integers only.
            let mut chain: Vec<Stmt> = match default {
                Some(b) => self.nested(|l| l.block_into(b, dest.clone())),
                None => Vec::new(),
            };
            for arm in arms.iter().rev() {
                let mut test: Option<Expr> = None;
                for &v in &arm.values {
                    let x = self.expr(v);
                    let eq = if is_str {
                        Expr::call("dz_str_eq", vec![subject.clone(), x])
                    } else {
                        Expr::binary("==", subject.clone(), x)
                    };
                    test = Some(match test {
                        Some(t) => Expr::binary("||", t, eq),
                        None => eq,
                    });
                }
                let body = arm.body;
                let then = self.nested(|l| l.block_into(body, dest.clone()));
                chain =
                    vec![Stmt::If { cond: test.unwrap_or(Expr::raw("false")), then, els: chain }];
            }
            for st in chain {
                self.push(st);
            }
            return;
        }
        let tag = if is_union {
            if by_pointer {
                s.clone().arrow("tag")
            } else {
                s.clone().field("tag")
            }
        } else if by_pointer {
            s.clone().deref()
        } else {
            s.clone()
        };
        // A `switch` on a `bool` is valid C that gcc and clang warn about (`-Wswitch-bool`).
        let tag = if matches!(peeled, Ty::Bool) {
            Expr::raw(format!("(int)({})", tag.text()))
        } else {
            tag
        };
        let mut cases = Vec::new();
        self.c_switches += 1;
        for arm in arms {
            let values: Vec<Expr> = if arm.values.is_empty() {
                match &peeled {
                    Ty::Named { sym, .. } if self.g.is_enum(*sym) => {
                        let sym = *sym;
                        // Two names of one value, `case A, B`, are one label (spec §7.4).
                        let mut values: Vec<Expr> = Vec::new();
                        for &i in &arm.variants {
                            let v = self.g.enum_value(sym, i);
                            if values.iter().all(|x| x.text() != v.text()) {
                                values.push(v);
                            }
                        }
                        values
                    }
                    _ => arm.variants.iter().map(|i| Expr::raw(format!("{i}"))).collect(),
                }
            } else {
                arm.values.iter().map(|&v| self.expr(v)).collect()
            };
            let body = arm.body;
            let binding = arm.binding;
            let variant = arm.variants.first().copied();
            // A variant with nothing in it has no member in the C union (`types.rs`), so its
            // binding, `case Null(&_)`, is the union's own place as the variant's type:
            // nothing can be read through it.
            let empty = match (&peeled, variant) {
                (Ty::Named { sym, args }, Some(vi)) => match self.g.table.get(*sym) {
                    Some(ItemSig::Union { variants, .. }) => variants
                        .get(vi)
                        .is_some_and(|v| self.g.table.payload_types(*sym, args, v).is_empty()),
                    _ => false,
                },
                _ => false,
            };
            let s2 = s.clone();
            let stmts = self.nested(|l| {
                if let (Some(b), Some(vi)) = (binding, variant) {
                    let bt = l.body.local(b).ty.clone();
                    let c = l.g.c_ty(&bt);
                    let u = if by_pointer { s2.arrow("u") } else { s2.field("u") };
                    let by_ref = matches!(bt, Ty::Ref { .. } | Ty::Ptr { .. });
                    let init = match (empty, by_ref) {
                        (true, true) => Expr::raw(format!("({c})&{}", u.text())),
                        (true, false) => Expr::raw(format!("({c}){{0}}")),
                        (false, true) => u.field(format!("v{vi}")).addr(),
                        (false, false) => u.field(format!("v{vi}")),
                    };
                    let name = l.names[b.index()].clone();
                    l.push(Stmt::Decl { ty: c, name, init: Some(init) });
                }
                l.block_into(body, dest.clone());
            });
            cases.push((values, stmts));
        }
        let mut default = default.map(|b| self.nested(|l| l.block_into(b, dest.clone())));
        // An enum's `switch` covers every variant (spec §10.3), but one from C or C++ can
        // hold a value none of them has, which would fall through every case and leave the
        // switch's result unset: it panics, naming the value and the enum (spec §15.2,
        // T-0379). For a Dazzle enum the path is never taken.
        if let (None, Ty::Named { sym, .. }) = (&default, &peeled) {
            if let Some(ItemSig::Enum { backing, .. }) = self.g.table.get(*sym) {
                let signed = backing.is_signed();
                let name = self.g.res.symbol(*sym).name.clone();
                let value = Expr::cast("uint64_t", tag.clone());
                let flag = Expr::raw(if signed { "true" } else { "false" });
                let at = self.location(at).addr();
                let panic = Expr::call(
                    "dz_panic_enum",
                    vec![value, flag, Expr::raw(format!("\"{name}\"")), at],
                );
                default = Some(vec![Stmt::Expr(panic)]);
            }
        }
        self.c_switches -= 1;
        let closed = matches!(&peeled, Ty::Named { sym, .. }
            if matches!(self.g.table.get(*sym), Some(ItemSig::Union { .. })));
        self.push(Stmt::Switch { subject: tag, cases, default, closed });
    }
}
