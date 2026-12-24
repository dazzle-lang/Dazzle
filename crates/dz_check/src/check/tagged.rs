//! `switch` on a C union with a tag, which its recipe's `tags` gives it (spec §15.2, D-0237).
//!
//! The C type stays what it is, its bytes C's own, so the `switch` becomes one on the number its
//! tag is, and each arm's binding a `let` of the member that number says is there:
//! `case key(&k) { … }` is `case 768, 769 { let k = &ev.key … }`. Every later phase sees that.

use super::*;
use dz_project::{Tagged, TaggedMember, OTHER_CASE};

/// Which arm a `case` names: a member, by its index, or the one for every other value.
#[derive(Clone, Copy)]
enum Named {
    Member(usize),
    Other,
}

impl Body<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tagged_switch(
        &mut self,
        s: &SwitchExpr,
        e: &Expr,
        expected: Option<&Ty>,
        wanted: bool,
        subject_ty: &Ty,
        sym: SymbolId,
        tagged: &Tagged,
    ) -> Checked {
        let owner = self.cx.res.symbol(sym).name.clone();
        if !is_named_place(&s.subject) {
            // Its tag and a member are read apart, and it is worked out once.
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                s.subject.span,
                format!("this `switch` needs its `{owner}` in a place with a name"),
                "worked out here",
                format!(
                    "an arm refers into the `{owner}`, so give it a name first, `let ev = …`, and \
                     `switch ev` (spec §15.2)"
                ),
            );
            self.expr(&s.subject, None);
        }
        let tag = self.tag_of(s, sym, tagged);
        let names: Vec<&str> =
            tagged.members.iter().map(TaggedMember::name).chain([OTHER_CASE]).collect();

        let mut covered: Vec<String> = Vec::new();
        let mut result: Option<Ty> = None;
        let mut arms: Vec<hir::Arm> = Vec::new();
        let mut default: Option<BlockId> = None;
        for arm in &s.arms {
            self.push();
            let mut values = Vec::new();
            let mut other = false;
            let mut bound: Option<StmtId> = None;
            for pat in &arm.patterns {
                let (name, whole) = match pat {
                    CasePat::Variant(v) => (&v.name, Some(v)),
                    // `case key` split over lines lands here as a one-name path.
                    CasePat::Value(Expr { kind: ExprKind::Path(p), .. })
                        if p.segments.len() == 1 =>
                    {
                        (&p.segments[0].name, None)
                    }
                    CasePat::Value(v) => {
                        self.cx.error_help(
                            codes::BAD_CASE_LABEL,
                            v.span,
                            format!("a `case` on `{owner}` names one of its members"),
                            "not a member's name",
                            format!(
                                "its recipe's `tags` says which values of the tag each member has: \
                                 `case {}`, or `case {OTHER_CASE}(t)` for the rest, `t` the tag \
                                 (spec §15.2)",
                                names[0]
                            ),
                        );
                        continue;
                    }
                };
                let named = match tagged.members.iter().position(|m| m.name() == name.name) {
                    Some(i) => Named::Member(i),
                    None if name.name == OTHER_CASE => Named::Other,
                    None => {
                        self.no_such_case(&owner, name, &names);
                        if let Some(b) = whole.and_then(|w| w.binding.as_ref()) {
                            self.bind(&b.name, Ty::Error, true, LocalKind::Binding, b.span);
                        }
                        continue;
                    }
                };
                self.note_duplicate_variant(&covered, &[], &name.name, name.span);
                covered.push(name.name.clone());
                match named {
                    Named::Member(i) => {
                        for &v in &tagged.members[i].values {
                            values.push(self.tag_value(v, &tag.ty, name.span));
                        }
                    }
                    Named::Other => other = true,
                }
                let Some((pat, b)) = whole.and_then(|w| Some((w, w.binding.as_ref()?))) else {
                    continue;
                };
                if arm.patterns.len() > 1 {
                    self.cx.error_help(
                        codes::BAD_CASE_LABEL,
                        pat.span,
                        format!("`{}` is bound in an arm for more than one member", b.name),
                        "which member it is depends on the tag",
                        "give the member an arm of its own, or bind nothing (spec §15.2)",
                    );
                    self.bind(&b.name, Ty::Error, true, LocalKind::Binding, b.span);
                    continue;
                }
                let init = match named {
                    Named::Member(i) => {
                        self.tagged_payload(s, pat, subject_ty, sym, &tagged.members[i])
                    }
                    Named::Other => {
                        if pat.mode != BindMode::Value {
                            self.cx.error_help(
                                codes::BAD_CASE_LABEL,
                                pat.span,
                                format!("`{OTHER_CASE}` gives the tag, a number, not a place"),
                                "bound by reference",
                                format!(
                                    "bind it by value, `case {OTHER_CASE}({})` (spec §15.2)",
                                    b.name
                                ),
                            );
                        }
                        self.tag_of(s, sym, tagged)
                    }
                };
                // `case key(_)` binds nothing, so it reads nothing.
                if b.name == "_" {
                    continue;
                }
                let l = self.bind(&b.name, init.ty, false, LocalKind::Binding, b.span);
                let kind = hir::StmtKind::Let { local: Some(l), init: Some(init.id) };
                bound = Some(self.hir.stmt(pat.span, kind));
            }
            let body = self.block_valued(&arm.body, expected, wanted);
            if let Some(b) = bound {
                self.hir.prepend_stmt(body.id, b);
            }
            result = Some(match result {
                Some(prev) => self.join_arms(&prev, &body.ty, arm.body.span, "switch", wanted),
                None => body.ty.clone(),
            });
            // An arm for the rest is what the C `switch` does where no value matches, so the
            // values another member of it has need no label.
            if other && default.is_none() {
                default = Some(body.id);
            } else {
                arms.push(hir::Arm {
                    span: arm.span,
                    variants: Vec::new(),
                    values,
                    binding: None,
                    body: body.id,
                });
            }
            self.pop();
        }
        if let Some(d) = &s.default {
            self.no_second_default(s, d);
            let c = self.block_valued(&d.body, expected, wanted);
            if default.is_some() && names.iter().all(|n| covered.iter().any(|c| c == n)) {
                self.cx.error_help(
                    codes::DUPLICATE_CASE,
                    d.at,
                    "every member and every other value has an arm above",
                    "never runs",
                    format!("`case {OTHER_CASE}` is for the values no member has; keep one of them (spec §15.2)"),
                );
            }
            result = Some(match result {
                Some(prev) => self.join_arms(&prev, &c.ty, d.body.span, "switch", wanted),
                None => c.ty,
            });
            // `other` has the values no member has, and `default` the members with no arm: one
            // C label each, so theirs are spelt.
            match default.replace(c.id) {
                Some(other) if names.iter().any(|n| !covered.iter().any(|c| c == n)) => {
                    let left =
                        tagged.members.iter().filter(|m| !covered.iter().any(|c| c == m.name()));
                    let values: Vec<i128> = left.flat_map(|m| m.values.clone()).collect();
                    let values =
                        values.into_iter().map(|v| self.tag_value(v, &tag.ty, d.at)).collect();
                    arms.push(hir::Arm {
                        span: d.at,
                        variants: Vec::new(),
                        values,
                        binding: None,
                        body: c.id,
                    });
                    default = Some(other);
                }
                Some(other) => default = Some(other),
                None => {}
            }
        } else {
            let missing: Vec<&str> =
                names.iter().copied().filter(|n| !covered.iter().any(|c| c == n)).collect();
            if !missing.is_empty() {
                let list = missing.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ");
                let written: Vec<String> =
                    missing.iter().map(|n| format!("case {n}(_) {{}}")).collect();
                let mut d = Diagnostic::error(
                    codes::NON_EXHAUSTIVE_SWITCH,
                    format!("`switch` on `{owner}` is not exhaustive"),
                )
                .at(self.cx.file, s.span, format!("{list} not covered"))
                .with_help(format!(
                    "add the missing arms, or a `default` arm; `case {OTHER_CASE}(t)` is for a tag no \
                     member has, which C may add (spec §15.2)"
                ));
                let gives_value =
                    wanted && !matches!(result, None | Some(Ty::Void | Ty::Never | Ty::Error));
                let fix = self.cx.insert_inside_braces(s.span, &written);
                if let Some(edit) = fix.filter(|_| !gives_value) {
                    d = d.with_fix("add the missing arms", vec![edit]);
                }
                self.cx.diags.push(d);
            }
        }
        let ty = result.unwrap_or(Ty::Void);
        for body in arms.iter().map(|a| a.body).chain(default) {
            self.settle_literal_block(body, &ty, "arms");
        }
        let kind = hir::ExprKind::Switch { subject: tag.id, arms, default };
        let c = self.mk(e, ty, kind);
        self.settle_pending_nones(wanted, c, e.span)
    }

    /// The tag of the `switch`'s subject, as a number: an enum of C's may hold a value none of
    /// its names has.
    fn tag_of(&mut self, s: &SwitchExpr, sym: SymbolId, tagged: &Tagged) -> Checked {
        let place = member_place(&s.subject, &tagged.tag, s.subject.span);
        let writing = self.writing_member.replace(place.span);
        let read = self.expr(&place, None);
        self.writing_member = writing;
        let backing = match self.cx.table.member_type(sym, &tagged.tag) {
            Some(Ty::Named { sym, .. }) => match self.cx.table.get(sym) {
                Some(ItemSig::Enum { backing, .. }) => Ty::Int(*backing),
                _ => return read,
            },
            _ => return read,
        };
        let kind = hir::ExprKind::Cast { operand: read.id, explicit: true };
        self.hir.expr(s.subject.span, backing, kind)
    }

    /// A value of the tag's, as a label of the `switch` on it.
    fn tag_value(&mut self, v: i128, ty: &Ty, at: Span) -> hir::ExprId {
        let n = self.hir.expr(at, ty.clone(), hir::ExprKind::Int(v.abs()));
        if v >= 0 {
            return n.id;
        }
        let kind = hir::ExprKind::Unary { op: UnaryOp::Neg, operand: n.id };
        self.hir.expr(at, ty.clone(), kind).id
    }

    /// What `case key(k)`, `case key(&k)` or `case key(&mut k)` binds: the member the tag says is
    /// there, copied or where it is.
    fn tagged_payload(
        &mut self,
        s: &SwitchExpr,
        pat: &VariantPat,
        subject_ty: &Ty,
        sym: SymbolId,
        member: &TaggedMember,
    ) -> Checked {
        let Some(payload) = self.cx.table.member_type(sym, &member.path) else {
            // The recipe names no such member, which was said of it.
            return self.hir.expr(pat.span, Ty::Error, hir::ExprKind::Error);
        };
        let place = member_place(&s.subject, &member.path, pat.span);
        let ty = self.case_binding_type(pat, payload, &s.subject, subject_ty);
        if pat.mode == BindMode::RefMut {
            let first = member.path.first().map_or("", String::as_str);
            if self.cx.table.tag_inside(sym) && self.cx.table.tag_vouches_for(sym, first) {
                let t = self.cx.res.symbol(sym).name.clone();
                self.require_unsafe_because(
                    pat.span,
                    &format!(
                        "a `&mut` to `{}`, which shares its bytes with the tag,",
                        member.name()
                    ),
                    super::places::tagged_write_help(&t),
                );
            }
            self.refuse_const_member(&place);
        }
        let writing = self.writing_member.replace(place.span);
        let read = self.expr(&place, None);
        self.writing_member = writing;
        let kind = match pat.mode {
            BindMode::Value => return Checked { ty, id: read.id },
            BindMode::Ref => {
                hir::ExprKind::Ref { mutable: false, place: read.id, temporary: false }
            }
            BindMode::RefMut => {
                hir::ExprKind::Ref { mutable: true, place: read.id, temporary: false }
            }
        };
        self.hir.expr(pat.span, ty, kind)
    }

    fn no_such_case(&mut self, owner: &str, name: &Ident, names: &[&str]) {
        let mut d = Diagnostic::error(
            codes::NO_SUCH_FIELD,
            format!("`{owner}`'s recipe gives no member `{}` a value of its tag", name.name),
        )
        .at(self.cx.file, name.span, "not in `tags`")
        .with_help(format!(
            "the cases are {} (spec §15.2)",
            names.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ")
        ));
        if let Some(x) = dz_resolve::closest(&name.name, names.iter().copied()) {
            d = d.did_you_mean(&x);
        }
        self.cx.diags.push(d);
    }
}

/// Whether reading `e` twice reads one place and runs nothing: a name, and fields, elements and
/// pointers from it.
fn is_named_place(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Path(_) => true,
        ExprKind::Field { base, .. } => is_named_place(base),
        ExprKind::Deref(inner) => is_named_place(inner),
        ExprKind::Index { base, index } => {
            is_named_place(base)
                && (matches!(index.kind, ExprKind::Int(_)) || is_named_place(index))
        }
        _ => false,
    }
}

/// `subject.a.b`, for the path `a.b`, as if it were written at `at`.
fn member_place(subject: &Expr, path: &[String], at: Span) -> Expr {
    path.iter().fold(subject.clone(), |base, name| Expr {
        span: at,
        kind: ExprKind::Field {
            base: Box::new(base),
            name: Ident { span: at, name: name.clone() },
            generics: Vec::new(),
        },
    })
}
