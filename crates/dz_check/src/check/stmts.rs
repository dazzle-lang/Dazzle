//! Blocks, statements and jumps (spec §10).

use super::*;

/// Where an arm's value is written: the expression that ends it, or the whole arm.
#[derive(Clone, Copy)]
pub(super) enum ArmEnd<'e> {
    Value(&'e Expr),
    Whole(Span),
}

impl<'e> ArmEnd<'e> {
    pub(super) fn of(b: &'e Block, whole: Span) -> Self {
        match b.stmts.last().map(|s| &s.kind) {
            Some(StmtKind::Expr(e)) => ArmEnd::Value(e),
            _ => ArmEnd::Whole(whole),
        }
    }

    fn span(self) -> Span {
        match self {
            ArmEnd::Value(e) => e.span,
            ArmEnd::Whole(s) => s,
        }
    }
}

impl Body<'_, '_> {
    /// `while true { … }` is `loop { … }` that definite return cannot see never ends (spec
    /// §10.2, D-0102): a warning, with `while true` rewritten as `loop` (T-0226). Only where
    /// both are written as such in this file, since a `while` a macro wrote has its tokens
    /// at the invocation (§12) and no edit could reach it.
    /// `ignore` as a statement: legal inside an `or { … }` clause, where it says the error
    /// is dropped on purpose, and nowhere else (spec §9.4, D-0019).
    fn ignore_stmt(&mut self, span: Span) {
        match self.or_blocks.last_mut() {
            Some(clause) => clause.ignored = true,
            None => self.cx.error_help(
                codes::IGNORE_OUTSIDE_OR,
                span,
                "`ignore` is only written in an `or` clause",
                "no failure is being handled here",
                "`ignore` drops the failure an `or` was given: `f() or ignore`, or \
                 `f() or { ignore; return }` (spec §9.4)",
            ),
        }
    }

    /// An `or { … }` clause given an `Error` that leaves by `return` and neither binds the
    /// error nor says `ignore`. In a `!->` function it reads as `or return` and does the
    /// opposite: it returns success and the error is gone (spec §9.5, D-0019).
    pub(super) fn warn_error_dropped(&mut self, at: Span) {
        let help = if self.fallible {
            "to pass the error on, write `or return`; to drop it on purpose, say so with \
             `or { ignore; return }`; or bind it, `or { e -> … }` (spec §9.5)"
        } else {
            "to drop it on purpose, say so with `or { ignore; return }`, or bind it and use \
             it, `or { e -> … }` (spec §9.5)"
        };
        let d = dz_diag::Diagnostic::warning(
            codes::ERROR_DROPPED_UNSAID,
            "this `return` drops the error without saying so",
        )
        .at(self.cx.file, at, "the error is dropped here")
        .with_help(help);
        self.cx.diags.push(d);
    }

    /// `let x: T` with no value, where `T` has no default to build here (spec §6.2).
    fn refuse_no_default(&mut self, none: crate::NoDefault, d: &Ty, at: Span) {
        let s = match none {
            crate::NoDefault::Struct(s) => s,
            // Judged for each instance.
            crate::NoDefault::Param => return,
            crate::NoDefault::Enum(s) => {
                let (shown, name) = (self.cx.name_of(d), self.cx.res.symbol(s).name.clone());
                return self.cx.error_help(
                    codes::NO_DEFAULT_TO_BUILD,
                    at,
                    format!("`{shown}` has no default to build here"),
                    "declared with no value",
                    format!(
                        "an enum starts as its variant that is 0, and `{name}` has none: give the \
                         binding a value, `let x = …`, make it optional, `{name}?`, which starts \
                         as `none`, or give `{name}` a variant that is 0 (spec §6.2, §7.4)"
                    ),
                );
            }
            crate::NoDefault::NeverNull => {
                let shown = self.cx.name_of(d);
                return self.cx.error_help(
                    codes::NO_DEFAULT_TO_BUILD,
                    at,
                    format!("`{shown}` has no default to build here"),
                    "declared with no value",
                    "a function value is never null, so it has no default: give the binding a \
                     value, `let x = …`, or make the function optional, `(fn())?`, which starts \
                     as `none` (spec §5.4, §6.2)",
                );
            }
        };
        let name = self.cx.res.symbol(s).name.clone();
        let foreign = self.cx.ws.module(self.cx.res.symbol(s).module).foreign.is_some();
        // An imported class is made at its default by its default
        // constructor, which an abstract class, or one with a member
        // that cannot be made with none, does not have (T-0368).
        let help = if foreign {
            format!(
                "C++ makes a `{name}` with no arguments by its default \
                     constructor, and it has none: it is abstract, or a member \
                     or constructor of it needs arguments; give the binding a \
                     value, `let x = …`, made by a constructor or function of \
                     `{name}` (spec §15.2)"
            )
        } else {
            format!(
                "a type with constructors is default-built only through one \
                     that takes no arguments and is visible here; give the \
                     binding a value, `let x = …`, made by a constructor or \
                     function of `{name}` (spec §6.2)"
            )
        };
        self.cx.error_help(
            codes::NO_DEFAULT_TO_BUILD,
            at,
            format!("`{name}` has no default to build here"),
            "declared with no value",
            help,
        );
    }

    fn warn_while_true(&mut self, w: &dz_ast::WhileStmt) {
        if w.is_loop || !matches!(w.cond.kind, ExprKind::Bool(true)) {
            return;
        }
        let Some(file) = self.cx.map.try_get(self.cx.file) else { return };
        let text = file.text();
        let (kw, cond) = (w.keyword, w.cond.span);
        let at = |s: Span| text.get(s.start as usize..s.end as usize);
        if at(kw) != Some("while") || at(cond) != Some("true") || kw.end > cond.start {
            return;
        }
        let d = dz_diag::Diagnostic::warning(codes::WHILE_TRUE, "`while true` is `loop`")
            .at(self.cx.file, kw.to(cond), "write `loop` here")
            .with_help(
                "`loop { … }` says the loop ends only by `break` or `return`, so nothing has \
                 to follow it (spec §10.2)",
            )
            .with_fix(
                "write `loop`",
                vec![dz_diag::Edit { file: self.cx.file, span: kw.to(cond), text: "loop".into() }],
            );
        self.cx.diags.push(d);
    }

    pub(super) fn block(&mut self, b: &Block, expected: Option<&Ty>) -> CheckedBlock {
        self.block_valued(b, expected, expected.is_some())
    }

    /// A `return` in `: Base(…)`: the base is built before the constructor body starts, so
    /// there is no constructor yet to return from and no object to leave half-built. True
    /// when it was reported (spec §7.3).
    pub(super) fn refuse_return_in_base_init(&mut self, span: Span) -> bool {
        if !self.in_base_init {
            return false;
        }
        self.cx.error_help(
            codes::RETURN_IN_BASE_INIT,
            span,
            "a base initialiser cannot `return`",
            "the base is built before the constructor begins",
            "give the argument a value to fall back on — `x or 0`, `x or { … }` — or \
             `panic` (spec §7.3)",
        );
        true
    }

    /// Whether the expression starting here has its value used: something expects a type
    /// of it, or it is not a statement of its own — `let x = switch …` has no expected type
    /// and still keeps what its arms produce. Taken on entry, before a sub-expression can
    /// reset `stmt_position`.
    pub(super) fn value_wanted(&mut self, expected: Option<&Ty>) -> bool {
        let statement = std::mem::replace(&mut self.stmt_position, false);
        expected.is_some() || !statement
    }

    /// A block whose final expression is its value exactly when `wanted` says so.
    pub(super) fn block_valued(
        &mut self,
        b: &Block,
        expected: Option<&Ty>,
        wanted: bool,
    ) -> CheckedBlock {
        let split = split_nested_lets(b);
        let b = split.as_ref().unwrap_or(b);
        self.push();
        let mut result = Ty::Void;
        let mut stmts = Vec::new();
        let last = b.stmts.len().saturating_sub(1);
        for (i, s) in b.stmts.iter().enumerate() {
            // Only the constructor's own opening statements bind: taken here, so a block
            // nested in one of them, or anything after the first other statement, does not.
            let binding = std::mem::take(&mut self.binding_prefix);
            // `ignore` does nothing, so it has no place in the tree: it is checked, and gone.
            if let StmtKind::Ignore = s.kind {
                self.ignore_stmt(s.span);
                continue;
            }
            if i == last {
                if let StmtKind::Expr(e) = &s.kind {
                    // The final expression is the block's value only when something wants
                    // one; otherwise it is an ordinary statement, and `or ignore` is legal.
                    self.stmt_position = !wanted;
                    // A bare `none` as an arm's value, with nothing yet to say whose `none`:
                    // the `if` or `switch` around it types it once its arms are joined.
                    let defer_none = wanted
                        && matches!(e.kind, ExprKind::None)
                        && !matches!(expected.map(|t| self.subst(t)), Some(Ty::Optional(_)))
                        && !self.pending_nones.is_empty();
                    let c = if defer_none {
                        let c = self.mk(e, ty::pending_none(), hir::ExprKind::NoneOpt);
                        if let Some(scope) = self.pending_nones.last_mut() {
                            scope.push((c.id, e.span));
                        }
                        c
                    } else {
                        self.arm_value = wanted;
                        self.own_expr(e, expected)
                    };
                    self.stmt_position = false;
                    // A `T?` that is the block's value is used, not discarded; a fallible
                    // call is unconsumed either way, having nowhere to be kept (spec §9.7).
                    if !wanted || matches!(c.ty, Ty::Fallible(_)) {
                        self.check_unused(&c.ty, e);
                    }
                    let c = if wanted && expected.is_none() { self.view_read_out(e, c) } else { c };
                    result = c.ty.clone();
                    // An element read through `Index` as the value of an arm or a block that
                    // nothing gives a type is the element's value, as `let x = xs[i]` is
                    // (D-0140, T-0493). A type that is wanted reads it already.
                    if wanted && expected.is_none() {
                        if let Some(t) = self.read_element(e, &c, "this value") {
                            result = t;
                        }
                    }
                    stmts.push(self.hir.stmt(s.span, hir::StmtKind::Expr(c.id)));
                    continue;
                }
            }
            let id = match &s.kind {
                // One its body always leaves ends the block it is in, as a plain block does.
                StmtKind::Profile(p) if i == last => {
                    let c = self.profile_stmt(p, s.span, wanted.then_some(expected));
                    result = c.ty;
                    self.hir.stmt(s.span, hir::StmtKind::Expr(c.id))
                }
                StmtKind::Assign { target, op: AssignOp::Assign, value } if binding => {
                    match self.bind_ref_field(target, value) {
                        Some(kind) => {
                            self.binding_prefix = !self.unbound.is_empty();
                            self.hir.stmt(s.span, kind)
                        }
                        None => self.stmt(s),
                    }
                }
                _ => self.stmt(s),
            };
            // Nor does a value ever come of a block that ends in a `loop` nothing breaks out of
            // (spec §10.2).
            if i == last && wanted {
                if let hir::StmtKind::While { forever: true, .. } = self.hir.stmt_kind(id) {
                    result = Ty::Never;
                }
            }
            stmts.extend(self.parallel_before.take());
            stmts.push(id);
            // A `parallel` block's `let`s, bound after it (spec §22.3).
            stmts.append(&mut self.parallel_after);
        }
        self.pop();
        CheckedBlock { ty: result, id: self.hir.block(b.span, stmts) }
    }

    /// `#profile(name) { … }` (spec §16.7): the block, and in a profiled build a guard of `std`'s
    /// as its first local, which every way out of the block drops. `std` has the function that
    /// makes one in such a build alone, so that is how the build is known. In any other the name
    /// is still checked, and one that is more than text stays, under an `if` that never runs, as a
    /// log call below its level does. `wanted` is there when the block this ends has a value to
    /// give, which this has not, and is the type it is to have, when that is known.
    fn profile_stmt(
        &mut self,
        p: &ProfileStmt,
        span: Span,
        wanted: Option<Option<&Ty>>,
    ) -> Checked {
        let name = self.expr(&p.name, Some(&Ty::ConstStr));
        self.expect(&Ty::ConstStr, &name.ty, p.name.span);
        let mut body = self.block_valued(&p.body, wanted.flatten(), wanted.is_some());
        let at = p.macro_span;
        if wanted.is_some() && !matches!(body.ty, Ty::Never | Ty::Void | Ty::Error) {
            self.cx.error_help(
                codes::MACRO_WRONG_POSITION,
                at,
                "`#profile` is a statement, and gives no value",
                "the block around it is to end in a value",
                "set a variable declared before it from inside its block, and end with that \
                 (spec §16.7)",
            );
            body.ty = Ty::Error;
        }
        let found = (
            self.cx.prelude_decl("zone_started", SymbolKind::Fn),
            self.cx.prelude_decl("ZoneGuard", SymbolKind::Struct),
        );
        let first = if let (Some(sym), Some(guard)) = found {
            let ty = Ty::plain(guard);
            let callee = hir::Callee::Fn { sym, type_args: Vec::new() };
            let call = hir::ExprKind::Call { callee, args: vec![name.id] };
            let init = Some(self.hir.expr(at, ty.clone(), call).id);
            let local = Some(self.hir.local("zone·", ty, false, at, LocalKind::Let));
            hir::StmtKind::Let { local, init }
        } else if matches!(self.hir.kind(name.id), hir::ExprKind::Str(_) | hir::ExprKind::Const(_))
        {
            return self.hir.expr(span, body.ty, hir::ExprKind::Block(body.id));
        } else {
            let cond = self.hir.expr(at, Ty::Bool, hir::ExprKind::Bool(false)).id;
            let read = self.hir.stmt(at, hir::StmtKind::Expr(name.id));
            let then = self.hir.block(at, vec![read]);
            let never = hir::ExprKind::If { cond, then, else_branch: None };
            hir::StmtKind::Expr(self.hir.expr(at, Ty::Void, never).id)
        };
        let first = self.hir.stmt(at, first);
        self.hir.prepend_stmt(body.id, first);
        self.hir.expr(span, body.ty, hir::ExprKind::Block(body.id))
    }

    pub(super) fn stmt(&mut self, s: &Stmt) -> StmtId {
        let kind = match &s.kind {
            // Removed by the driver before this phase (spec §12.10).
            StmtKind::CfgIf(_) | StmtKind::Macro(_) => hir::StmtKind::Error,
            StmtKind::Let(l) => {
                let declared = l.ty.as_ref().map(|written| {
                    let t = self.cx.lower_type(written);
                    // A function type here says what a declaration's does (§6.7), as one in
                    // a parameter or a field does.
                    let found = crate::ties::check_fn_types(
                        &self.cx.table,
                        self.cx.res,
                        self.cx.module,
                        &t,
                        Some(written),
                        written.span,
                    );
                    self.cx.report_fn_types(found);
                    self.subst(&t)
                });
                let (ty, init) = match (&declared, &l.init) {
                    (Some(d), Some(init)) => {
                        let c = self.expr(init, Some(d));
                        self.expect(d, &c.ty, init.span);
                        self.reject_temporary_slice(d, init, &c.ty);
                        (d.clone(), Some(c.id))
                    }
                    (Some(d), None) => {
                        self.note_main_thread_value(l.pat.span, d);
                        // `let it: HashMapIter<K, V>` would start at its defaults, and a
                        // reference field has none (spec §6.2, §6.7).
                        if self.cx.table.holds_reference(d) {
                            let shown = self.cx.name_of(d);
                            self.cx.error_help(
                                codes::REF_FIELD_UNBOUND,
                                l.pat.span,
                                format!("`{shown}` holds a reference, so it has no defaults"),
                                "declared with no value",
                                "a reference field must refer to something from the start; \
                                 give the binding a value: `let x = …` (spec §6.2, §6.7)",
                            );
                        } else if let Some(none) = self.cx.table.missing_default(
                            self.cx.res,
                            d,
                            self.cx.module,
                            self.self_ty,
                        ) {
                            self.refuse_no_default(none, d, l.pat.span);
                        }
                        // Built by the constructor that takes no arguments, when it has one.
                        let init = self.default_built(d, l.pat.span).map(|c| c.id);
                        self.note_default_ctors(l.pat.span, d, 0);
                        (d.clone(), init)
                    }
                    (None, Some(init)) => {
                        // The binding takes the value's own type: a `const &str` stays one (§5.3).
                        // A bare number takes the type its first use wants (§2.5, T-0475).
                        let found = self.literal_types.get(&(init.span.start, init.span.end));
                        let found = found.cloned();
                        let before = self.cx.diags.len();
                        let c = self.expr_inner(init, found.as_ref().map(|(t, _)| t));
                        let c = self.view_read_out(init, c);
                        if let Some((t, at)) = &found {
                            self.literal_typed_by_use(before, init.span, t, *at);
                        }
                        if matches!(c.ty, Ty::Void) {
                            self.cx.error(
                                codes::TYPE_MISMATCH,
                                init.span,
                                "cannot bind a value of type `void`",
                                "this expression produces no value",
                            );
                        }
                        // A binding is not an escape hatch for a fallible call: there is
                        // no `T!` to hold, so it must be consumed here (spec §9.7).
                        if matches!(c.ty, Ty::Fallible(_)) {
                            self.cx.error_help(
                                codes::UNUSED_RESULT,
                                init.span,
                                "fallible call not consumed",
                                "a failure cannot be stored, only handled",
                                "add an `or` clause: `let v = f() or return`, or \
                                 `let v = f() or <fallback>` (spec §9.7)",
                            );
                        }
                        // Bound as the clause the help offers would leave it, the value of a
                        // call that succeeded, and `void` as nothing at all: every use of the
                        // binding was a second error otherwise (T-0590).
                        let ty = match &c.ty {
                            Ty::Fallible(inner) => (**inner).clone(),
                            Ty::Void => Ty::Error,
                            _ => self.element_read(init, &l.pat, &c),
                        };
                        (ty, Some(c.id))
                    }
                    // The parser already reported `let` with neither.
                    (None, None) => (Ty::Error, None),
                };
                let locals = self.bind_pattern(&l.pat, &ty, l.mutable, LocalKind::Let);
                // `let k = 7`: `k` is `i32` because nothing typed the `7` (§2.5, T-0475).
                if let (PatKind::Ident(name), None, Some(init), [Some(local)]) =
                    (&l.pat.kind, &l.ty, &l.init, locals.as_slice())
                {
                    if ty.is_numeric() && self.literal_only(init) {
                        let at = Span { start: name.span.end, end: name.span.end };
                        let t = ty.clone();
                        self.note_literal_typed(*local, &name.name, init.span, at, false, &t);
                    }
                }
                // `let start = i` of a `&mut usize` is another reference (D-0035), which a
                // later write through `i` changes: kept to warn of once the body is done.
                if let (PatKind::Ident(_), None, [Some(local)], Some(init)) =
                    (&l.pat.kind, &l.ty, locals.as_slice(), init)
                {
                    if let hir::ExprKind::Local(from) = *self.hir.kind(init) {
                        let plain = match self.hir.local_ty(from) {
                            Ty::Ref { mutable: true, inner } => {
                                let inner = (**inner).clone();
                                self.cx.table.copyable(&inner) && !matches!(inner, Ty::Error)
                            }
                            _ => false,
                        };
                        if plain && from != *local {
                            self.ref_copies.push(((self.at, *local), from, s.span));
                        }
                    }
                }
                if let ([Some(local)], Some(init)) = (locals.as_slice(), &l.init) {
                    let of_self = matches!(&init.kind, ExprKind::Path(p)
                        if matches!(p.segments.as_slice(), [s] if s.name.name == "self"));
                    if of_self && l.mutable && l.ty.is_none() {
                        self.made_of_self.push((self.at, *local));
                    }
                    if let Some(how) = self.lent_by(*local, init) {
                        self.lent.insert((self.at, *local), how);
                    }
                }
                if let (false, [Some(local)], Some(init)) = (l.mutable, locals.as_slice(), init) {
                    if let Some(writes) = self.closure_writes.get(&(self.at, init)).copied() {
                        self.closure_locals.insert((self.at, *local), writes);
                    }
                }
                match (&l.pat.kind, init) {
                    (PatKind::Tuple(_), Some(init)) => hir::StmtKind::LetTuple { locals, init },
                    _ => hir::StmtKind::Let { local: locals.into_iter().next().flatten(), init },
                }
            }
            StmtKind::Assign { target, op, value } => 'assign: {
                // A reference field a constructor binds too late is one mistake, reported
                // once at the constructor (`DZ0574`), not again as a write through it.
                if *op == AssignOp::Assign && !self.unbound.is_empty() {
                    let late = self
                        .self_field_target(target)
                        .and_then(|index| self.unbound.iter().find(|(i, _)| *i == index))
                        .cloned();
                    if let Some(entry) = late {
                        let kind = self.bind_ref_field(target, value);
                        self.unbound.push(entry);
                        if let Some(kind) = kind {
                            break 'assign kind;
                        }
                    }
                }
                // `expr_inner`: a `const &str` place takes only a `const &str` (spec §5.3).
                if *op == AssignOp::Assign {
                    self.member_use = MemberUse::Written;
                }
                let mut t = self.expr_inner(target, None);
                // Assigning to a `&mut T` writes the `T` it refers to (spec §5.2). A `&T` is
                // typed the same way, so the one error about it is that it is read-only.
                // `b[i] = v` through `IndexMut` is the same: its `index_mut` returns the `&mut`.
                // So is a view struct's reference field, once bound (§6.7). A `&T` that is an
                // element of an array or a part of a tuple is replaced, as a `&str` there is:
                // `h[0] = &b` points `h[0]` at `b` (§5.2, T-0916).
                let element = match &target.kind {
                    ExprKind::Index { base, .. } | ExprKind::Field { base, .. } => matches!(
                        self.expr_quiet(base).peeled_refs(),
                        Ty::Array { .. } | Ty::Slice { .. } | Ty::Tuple(_)
                    ),
                    _ => false,
                };
                if element && matches!(t.ty, Ty::Ref { mutable: false, .. }) {
                } else if let (
                    ExprKind::Path(_) | ExprKind::Index { .. } | ExprKind::Field { .. },
                    Ty::Ref { inner, .. },
                ) = (&target.kind, &t.ty)
                {
                    t.ty = (**inner).clone();
                    // `x += 1` where `x` is the place of a `&mut i32` in a container writes the
                    // number, as a method on it does, and so does `x = 1`; `x = r`, `r` a reference,
                    // replaces the one kept there (T-1341).
                    let kept = matches!(self.subst(&t.ty), Ty::Ref { mutable: true, .. });
                    let replaced = kept
                        && *op == AssignOp::Assign
                        && matches!(self.expr_quiet(value), Ty::Ref { .. } | Ty::Never);
                    while let (false, Ty::Ref { mutable: true, inner }) =
                        (replaced, self.subst(&t.ty))
                    {
                        t.id =
                            self.hir.expr(target.span, t.ty.clone(), hir::ExprKind::Deref(t.id)).id;
                        t.ty = (*inner).clone();
                    }
                }
                // What a C global holds is C's to call (spec §22.5, D-0260).
                if let Some(any_thread) = self.hook_type(t.id, &t.ty) {
                    t.ty = any_thread;
                }
                // `m.get_or_insert(k, 0) += 1`: not a place, whatever its type would take.
                if !t.ty.is_wildcard() && self.place_mutability(target).is_none() {
                    self.expr(value, None);
                    self.require_mutable(target);
                    break 'assign hir::StmtKind::Error;
                }
                // `out += format!(…)` on a type that is not a number: its `AddAssign`, in
                // place (spec §11.2, D-0131).
                if *op != AssignOp::Assign
                    && !op.is_bitwise()
                    && !t.ty.is_wildcard()
                    && !t.ty.is_numeric()
                {
                    break 'assign self.assign_through_trait(*op, &t, target, value, s.span);
                }
                if *op == AssignOp::Assign
                    && (self.points_elsewhere(target, value) || self.walks_from_self(target, value))
                {
                    break 'assign hir::StmtKind::Error;
                }
                let wants = !matches!(op, AssignOp::Shl | AssignOp::Shr) || self.types_count(value);
                let v = self.expr(value, wants.then_some(&t.ty));
                self.writing_part = element;
                // A target that has no type was reported where it was read (invariant 6).
                if !matches!(t.ty, Ty::Error) {
                    self.require_mutable(target);
                }
                self.writing_part = false;
                if self.literal_reads_at(value.span, true).is_empty() && !self.literal_only(value) {
                    let vt = self.subst(&v.ty).peeled_refs().clone();
                    self.want_literal_type(target.span, &vt);
                }
                if *op == AssignOp::Assign {
                    self.expect(&t.ty, &v.ty, value.span);
                    self.own_store(&t.ty, value, v.id);
                    self.reject_temporary_slice(&t.ty, value, &v.ty);
                    if let Some(field) = self.bitfield_of(target) {
                        self.check_bitfield_constant(&field, value);
                    }
                } else {
                    // Compound assignment desugars to `a = a op b` (spec §11.2). The bitwise
                    // ones take integers, as `&`, `|`, `^^`, `<<` and `>>` do (T-0473).
                    if op.is_bitwise() && !t.ty.is_wildcard() && !t.ty.is_integral() {
                        let name = self.cx.name_of(&t.ty);
                        let o = op.as_str();
                        self.cx.error(
                            codes::INVALID_OPERANDS,
                            target.span,
                            format!("`{o}` needs an integer, found `{name}`"),
                            "not an integer",
                        );
                    } else if !t.ty.is_wildcard() && !t.ty.is_numeric() {
                        let name = self.cx.name_of(&t.ty);
                        let o = op.as_str();
                        self.cx.error(
                            codes::INVALID_OPERANDS,
                            target.span,
                            format!("`{o}` cannot be applied to `{name}`"),
                            "not a numeric type",
                        );
                    }
                    // A shift's count is any integer, as in `a << b` (T-0535).
                    if matches!(op, AssignOp::Shl | AssignOp::Shr) {
                        if !v.ty.is_wildcard() && !v.ty.is_integral() {
                            let name = self.cx.name_of(&v.ty);
                            let o = op.as_str();
                            self.cx.error(
                                codes::INVALID_OPERANDS,
                                value.span,
                                format!("`{o}` needs an integer count, found `{name}`"),
                                "not an integer",
                            );
                        }
                    } else {
                        self.expect(&t.ty, &v.ty, value.span);
                    }
                    if matches!(op, AssignOp::Div | AssignOp::Rem) && t.ty.is_integral() {
                        self.reject_zero_divisor(op.as_str(), value, &t.ty);
                    }
                }
                hir::StmtKind::Assign { target: t.id, op: *op, value: v.id, bind: false }
            }
            StmtKind::Expr(e) => {
                self.stmt_position = true;
                let c = self.expr(e, None);
                self.stmt_position = false;
                self.check_unused(&c.ty, e);
                hir::StmtKind::Expr(c.id)
            }
            StmtKind::While(w) => {
                let c = self.expr(&w.cond, Some(&Ty::Bool));
                self.require_bool(&c.ty, w.cond.span, "while");
                self.warn_while_true(w);
                let (body, label, left) =
                    self.loop_body(w.label.as_ref(), |b| b.block(&w.body, None).id);
                hir::StmtKind::While { cond: c.id, body, label, forever: w.is_loop && !left }
            }
            StmtKind::For(f) => self.for_stmt(f),
            StmtKind::FieldFor(f) => self.field_for(f),
            StmtKind::Defer(inner) => {
                let outer = self.deferred.replace(self.loops.len());
                let mut at = self.stmt(inner);
                // A `parallel(n)` worked out as the scope ends, with the rest of it.
                if let Some(before) = self.parallel_before.take() {
                    let block = self.hir.block(inner.span, vec![before, at]);
                    let block = self.hir.expr(inner.span, Ty::Void, hir::ExprKind::Block(block));
                    at = self.hir.stmt(inner.span, hir::StmtKind::Expr(block.id));
                }
                self.deferred = outer;
                hir::StmtKind::Defer(at)
            }
            StmtKind::Parallel { at_most, body } => self.parallel_stmt(at_most.as_deref(), body),
            StmtKind::Profile(p) => hir::StmtKind::Expr(self.profile_stmt(p, s.span, None).id),
            // Nested declarations are checked by the top-level walk.
            StmtKind::Ignore => {
                self.ignore_stmt(s.span);
                hir::StmtKind::Error
            }
            StmtKind::Item(_) | StmtKind::Error => hir::StmtKind::Error,
        };
        self.hir.stmt(s.span, kind)
    }

    /// Check a loop's body with the loop on the stack `break` and `continue` resolve
    /// against, and hand back the label C++ needs if a nested loop jumps to this one.
    pub(super) fn loop_body(
        &mut self,
        label: Option<&Ident>,
        check: impl FnOnce(&mut Self) -> BlockId,
    ) -> (BlockId, Option<hir::LoopLabel>, bool) {
        let id = self.next_loop;
        self.next_loop += 1;
        self.loops.push(LoopFrame {
            id,
            label: label.map(|l| l.name.clone()),
            breaks: false,
            continues: false,
            left: false,
            parallel: false,
            fields: false,
        });
        let body = check(self);
        let frame = self.loops.pop().expect("pushed above");
        let label = (frame.breaks || frame.continues).then(|| hir::LoopLabel {
            id,
            name: frame.label.unwrap_or_default(),
            breaks: frame.breaks,
            continues: frame.continues,
        });
        (body, label, frame.left)
    }

    /// Whether a `word` to the loop at `target`, or out of the function where it is `None`,
    /// leaves the `defer` it is written in, which is an error: that code runs while the scope
    /// is already being left, and would replace the `return` or `break` that is leaving it
    /// (spec §10.5, D-0184).
    pub(super) fn leaves_defer(&mut self, span: Span, word: &str, target: Option<usize>) -> bool {
        let Some(open) = self.deferred else { return false };
        if target.is_some_and(|depth| depth >= open) {
            return false;
        }
        self.cx.error_help(
            codes::DEFER_LEAVES,
            span,
            format!("`{word}` would leave a `defer`"),
            "this runs as its scope is already being left",
            "a `defer` runs to its end: handle a failure in it, with `or ignore` or `or { … }`, \
             skip what is left of it with an `if`, and decide what the function returns, or \
             whether the loop goes on, before the scope ends (spec §10.5)",
        );
        true
    }

    /// `break` / `continue`, optionally naming a loop (spec §10.2). `None` targets the
    /// innermost loop; `Some(id)` a loop further out, which C++ reaches with a `goto`.
    pub(super) fn loop_jump(
        &mut self,
        label: Option<&Ident>,
        span: Span,
        is_break: bool,
    ) -> Option<u32> {
        let word = if is_break { "break" } else { "continue" };
        if self.loops.is_empty() {
            self.cx.error_help(
                codes::JUMP_OUTSIDE_LOOP,
                span,
                format!("`{word}` outside a loop"),
                "not inside a `for` or `while`",
                format!("`{word}` leaves or restarts the loop it is written in (spec §10.2)"),
            );
            return None;
        }
        if label.is_none() && self.loops.last().is_some_and(|f| f.fields) {
            let around = self.loops.iter().any(|f| !f.fields);
            self.cx.error_help(
                codes::JUMP_IN_FIELD_LOOP,
                span,
                format!("`{word}` has no loop to act on in a `#for`"),
                "each field's copy of this block runs once",
                if around {
                    format!(
                        "a `#for` is written out as one block per field, so skip what is left of \
                         one with an `if`; for the loop around the `#for`, label it and write \
                         `{word} name` (spec §13.6)"
                    )
                } else {
                    "a `#for` is written out as one block per field, so skip what is left of one \
                     with an `if` (spec §13.6)"
                        .to_owned()
                },
            );
            return None;
        }
        let Some(label) = label else {
            let depth = self.loops.len() - 1;
            if !self.leaves_defer(span, word, Some(depth)) {
                self.leaves_pass(span, word, Some(depth));
            }
            if is_break {
                if let Some(innermost) = self.loops.last_mut() {
                    innermost.left = true;
                }
            }
            return None;
        };
        let Some(depth) = self.loops.iter().rposition(|f| f.label.as_deref() == Some(&label.name))
        else {
            let known: Vec<String> = self
                .loops
                .iter()
                .filter_map(|f| f.label.as_ref().map(|l| format!("`{l}`")))
                .collect();
            let help = if known.is_empty() {
                format!("label a loop to name it: `{}: for … {{ … }}` (spec §10.2)", label.name)
            } else {
                format!("the enclosing loops are labelled {} (spec §10.2)", known.join(", "))
            };
            self.cx.error_help(
                codes::JUMP_OUTSIDE_LOOP,
                label.span,
                format!("no enclosing loop is labelled `{}`", label.name),
                "unknown label",
                help,
            );
            return None;
        };
        if !self.leaves_defer(span, word, Some(depth)) {
            self.leaves_pass(span, word, Some(depth));
        }
        if is_break {
            self.loops[depth].left = true;
        }
        if depth == self.loops.len() - 1 {
            return None;
        }
        let frame = &mut self.loops[depth];
        if is_break {
            frame.breaks = true;
        } else {
            frame.continues = true;
        }
        Some(frame.id)
    }

    /// The type an `if` or `switch` takes from its `arms`, each with its value's type.
    ///
    /// Where a type is wanted of the whole it is wanted of each arm (spec §10.1, D-0251):
    /// arms that would not agree by themselves, or whose own type is not the one wanted, are
    /// each converted to it as a `let` of it would convert them, and one that does not is an
    /// error there. Arms that agree and fit are left as they were, and what holds the value
    /// converts it.
    ///
    /// With nothing wanted, arms that disagree give no value, which is all a statement needs;
    /// where the value is used they are an error, at the arm that disagrees, rather than a
    /// `void` the binding then refuses (T-0493).
    pub(super) fn join_arms(
        &mut self,
        arms: &[(Ty, ArmEnd<'_>)],
        expected: Option<&Ty>,
        what: &str,
        wanted: bool,
    ) -> Ty {
        let Some(((first, _), rest)) = arms.split_first() else { return Ty::Void };
        let mut joined = Some(first.clone());
        for (t, _) in rest {
            joined = joined.and_then(|j| self.joined(&j, t));
        }
        let want = expected.filter(|_| wanted).map(|t| self.subst(t));
        if let Some(want) = want.filter(|w| !w.mentions_error() && !matches!(w, Ty::Void)) {
            let fits = |t: &Ty| self.converts(&want, t);
            let whole = joined.as_ref().is_some_and(fits);
            if !whole && (joined.is_none() || arms.iter().all(|(t, _)| fits(t))) {
                for (t, end) in arms.iter().filter(|(t, _)| !matches!(t, Ty::Never)) {
                    self.expect(&want, t, end.span());
                    if let ArmEnd::Value(e) = end {
                        self.reject_temporary_slice(&want, e, t);
                    }
                }
                return want;
            }
        }
        if let Some(t) = joined {
            return t;
        }
        if !wanted {
            return Ty::Void;
        }
        let mut so_far = first.clone();
        for (t, end) in rest {
            so_far = match self.joined(&so_far, t) {
                Some(j) => j,
                None => return self.arms_disagree(&so_far, t, end.span(), what),
            };
        }
        so_far
    }

    /// Whether a `got` given to a `let` of the type `want` becomes one by itself.
    fn converts(&self, want: &Ty, got: &Ty) -> bool {
        let got = self.subst(got);
        assignable(want, &got)
            || self.base_convertible(want, &got)
            || self.handle_upcast(want, &got)
    }

    fn arms_disagree(&mut self, prev: &Ty, next: &Ty, span: Span, what: &str) -> Ty {
        // A tuple with a mistake in it was told of there.
        if prev.mentions_error() || next.mentions_error() {
            return Ty::Error;
        }
        let (a, b) = (self.cx.name_of(&prev.defaulted()), self.cx.name_of(&next.defaulted()));
        let article = if what == "if" { "an" } else { "a" };
        self.cx.error_help(
            codes::TYPE_MISMATCH,
            span,
            format!("this `{what}`'s arms disagree: `{a}` and `{b}`"),
            format!("this arm is `{b}`"),
            format!(
                "every arm of {article} `{what}` that gives a value gives the same type, or \
                 converts to the one wanted of the whole: write that type, `let x: T = …`, or \
                 convert the arm that differs, `… as T` (spec §10.1)"
            ),
        );
        Ty::Error
    }

    /// An arm, or an array's element, whose value is an untyped literal takes the type its
    /// `if`, `switch` or array settled on, `ty`, and an integer is range-checked as a literal
    /// written with that type is; `others` names the parts that gave the type. Nothing gave
    /// the literal a type while it was checked, so `if k { x } else { 300 }` with `x: u8`
    /// wrapped 300 to 44 unseen (T-0493), and `[x.cos(), -1.0]` with `x: f32` kept an `f64`
    /// element that MSVC's `/WX` refused to narrow (T-0739). An arm that is itself an `if`
    /// or a block passes it on to its own arms, and arithmetic on literals to its operands.
    pub(super) fn settle_literal_arm(&mut self, id: hir::ExprId, ty: &Ty, others: &str) {
        if !matches!(ty, Ty::Int(_) | Ty::Float(_)) || !self.hir.ty(id).is_untyped_literal() {
            return;
        }
        let foreign = |s: &SymbolId| self.cx.table.foreign_ints.get(s).copied();
        let value = match self.hir.kind(id) {
            hir::ExprKind::Int(v) => Some(*v),
            hir::ExprKind::Const(sym) => foreign(sym),
            hir::ExprKind::Float(_) => None,
            hir::ExprKind::Unary { op: UnaryOp::Neg, operand } => {
                let operand = *operand;
                match self.hir.kind(operand) {
                    // Checked as the negative number it is: `-128` fits in `i8`.
                    hir::ExprKind::Int(v) => {
                        let v = -*v;
                        self.hir.set_expr_type(operand, ty.clone());
                        Some(v)
                    }
                    hir::ExprKind::Const(sym) if foreign(sym).is_some() => {
                        let v = foreign(sym).map(|v| -v);
                        self.hir.set_expr_type(operand, ty.clone());
                        v
                    }
                    _ => {
                        self.settle_literal_arm(operand, ty, others);
                        None
                    }
                }
            }
            hir::ExprKind::Binary { lhs, rhs, .. } => {
                let (lhs, rhs) = (*lhs, *rhs);
                self.settle_literal_arm(lhs, ty, others);
                self.settle_literal_arm(rhs, ty, others);
                None
            }
            hir::ExprKind::Block(b) => {
                let b = *b;
                self.settle_literal_block(b, ty, others);
                None
            }
            hir::ExprKind::If { then, else_branch, .. } => {
                let (then, other) = (*then, *else_branch);
                self.settle_literal_block(then, ty, others);
                if let Some(b) = other {
                    self.settle_literal_block(b, ty, others);
                }
                None
            }
            _ => return,
        };
        if let (Some(v), Ty::Int(it)) = (value, ty) {
            let (lo, hi) = it.range(self.cx.ws.target.pointer_bits());
            if v < lo || v > hi {
                let n = it.name();
                self.cx.error_help(
                    codes::LITERAL_OUT_OF_RANGE,
                    self.hir.span(id),
                    format!("`{v}` does not fit in `{n}`, the type of the other {others}"),
                    format!("outside the range of `{n}`"),
                    format!("valid values are {lo} to {hi}"),
                );
            }
        }
        self.hir.set_expr_type(id, ty.clone());
    }

    pub(super) fn settle_literal_block(&mut self, b: BlockId, ty: &Ty, others: &str) {
        if let Some(tail) = self.hir.block_tail(b) {
            self.settle_literal_arm(tail, ty, others);
        }
    }

    pub(super) fn require_bool(&mut self, t: &Ty, span: Span, what: &str) {
        if t.is_wildcard() || matches!(t, Ty::Bool) {
            return;
        }
        let name = self.cx.name_of(t);
        self.cx.error_help(
            codes::CONDITION_NOT_BOOL,
            span,
            format!("`{what}` needs a `bool`, found `{name}`"),
            format!("this is `{name}`"),
            "there is no truthiness in Dazzle — compare explicitly, e.g. `x != 0` or \
             `p != null` (spec §10.1)",
        );
    }

    /// A fallible call must be consumed in the statement it appears in; discarding a `T?`
    /// is a warning (spec §9.7).
    fn check_unused(&mut self, t: &Ty, e: &Expr) {
        // An `or` clause has already consumed it. A block, an `if` and a `switch` have
        // already checked their own last statements, where the unconsumed call is; asking
        // again here reported one call once per enclosing block (invariant 6).
        if matches!(
            e.kind,
            ExprKind::Or { .. }
                | ExprKind::Block(_)
                | ExprKind::Unsafe(_)
                | ExprKind::If(_)
                | ExprKind::Switch(_)
        ) {
            return;
        }
        // A statement with no effect is a mistake, whatever its type: one diagnostic for it,
        // not this one and a discarded `T?`'s warning at the same place (invariant 6). One
        // whose expression is already wrong has had its error.
        if !matches!(t, Ty::Error) && has_no_effect(e) {
            let (label, help) = match (&e.kind, t) {
                (ExprKind::Path(_), Ty::Fn { .. }) => (
                    "this names a function and does not call it",
                    "to call it, add its arguments in parentheses: `name(…)` (spec §10.8)",
                ),
                _ => (
                    "this is worked out and thrown away",
                    "keep its value, `let name = …`, or remove the statement (spec §10.8)",
                ),
            };
            self.cx.error_help(
                codes::STATEMENT_HAS_NO_EFFECT,
                e.span,
                "this statement does nothing",
                label,
                help,
            );
            return;
        }
        match t {
            Ty::Fallible(_) => {
                self.cx.error_help(
                    codes::UNUSED_RESULT,
                    e.span,
                    "fallible call not consumed",
                    "this may fail, and the failure is discarded",
                    "add an `or` clause: `or return` to propagate, `or <value>` to fall \
                     back, or `or ignore` to drop it deliberately (spec §9.7)",
                );
            }
            Ty::Optional(_) => {
                let name = self.cx.name_of(t);
                self.cx.diags.push(
                    dz_diag::Diagnostic::warning(codes::UNUSED_RESULT, format!("unused `{name}`"))
                        .at(self.cx.file, e.span, "this may be absent, and that is discarded"),
                );
            }
            _ => {}
        }
    }
}

/// The type a call expression has.
///
/// A `!->` call yields a `Ty::Fallible`, which is not a type anyone can write (spec §9):
/// it exists only between the call and the `or` clause that must consume it in the same
/// statement, and the consumption rule is what stops it going anywhere else.
/// Whether an expression, as a statement, can do nothing at all: it is made only of literals,
/// names, field reads, indexing, operators, casts, references, ranges and closures, with no
/// call anywhere in it (spec §10.8, T-0731). An operator a type defines is read for its value,
/// as `==` and `+` are everywhere else. What may do something is left alone: a call, a macro,
/// an `or`, a block, `if` and `switch`, control flow, `move`, which drops what it moves, and a
/// read through a raw pointer, which may be a device's register.
fn has_no_effect(e: &Expr) -> bool {
    let fields = |fs: &[FieldInit]| fs.iter().all(|f| has_no_effect(&f.value));
    match &e.kind {
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Str(_)
        | ExprKind::RawStr(_)
        | ExprKind::Char(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::None
        | ExprKind::Path(_)
        | ExprKind::Closure(_) => true,
        ExprKind::DotInfer { init, .. } => init.as_deref().is_none_or(fields),
        ExprKind::DotLit(fs) | ExprKind::StructLit { fields: fs, .. } => fields(fs),
        ExprKind::ArrayLit(es) | ExprKind::Tuple(es) => es.iter().all(has_no_effect),
        ExprKind::Index { base, index } => has_no_effect(base) && has_no_effect(index),
        ExprKind::Binary { lhs, rhs, .. } => has_no_effect(lhs) && has_no_effect(rhs),
        ExprKind::Field { base, .. } => has_no_effect(base),
        ExprKind::Unary { operand, .. } => has_no_effect(operand),
        ExprKind::Cast { expr, .. } | ExprKind::Ref { expr, .. } => has_no_effect(expr),
        ExprKind::Range { start, end, .. } => {
            start.as_deref().is_none_or(has_no_effect) && end.as_deref().is_none_or(has_no_effect)
        }
        _ => false,
    }
}

/// Does this expression have no type of its own, so that it needs one from context?
///
/// `.Variant`, `none` and an empty array literal are the three. Each already reports
/// `DZ0521` when there is nothing to read a type from, so this only decides which side of a
/// comparison to check first.
pub(super) fn needs_context(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::DotInfer { .. } | ExprKind::None => true,
        ExprKind::ArrayLit(elems) => elems.is_empty(),
        _ => false,
    }
}

/// `let ((a, b), c) = e` as `let (tuple·0, c) = e` and then `let (a, b) = tuple·0`: one
/// level of a tuple at a time, which is what a `let` of a tuple binds (`LetTuple`, whose
/// names are one list). `None` when no `let` in the block nests (spec §10.1, T-0455).
fn split_nested_lets(b: &Block) -> Option<Block> {
    let nests = |p: &dz_ast::Pat| match &p.kind {
        PatKind::Tuple(elems) => elems.iter().any(|e| matches!(e.kind, PatKind::Tuple(_))),
        _ => false,
    };
    if !b.stmts.iter().any(|s| matches!(&s.kind, StmtKind::Let(l) if nests(&l.pat))) {
        return None;
    }
    let mut out = Vec::with_capacity(b.stmts.len());
    let mut hidden = 0usize;
    let mut todo: std::collections::VecDeque<Stmt> = b.stmts.iter().cloned().collect();
    while let Some(s) = todo.pop_front() {
        let StmtKind::Let(l) = &s.kind else {
            out.push(s);
            continue;
        };
        if !nests(&l.pat) {
            out.push(s);
            continue;
        }
        let PatKind::Tuple(elems) = &l.pat.kind else { unreachable!() };
        let mut outer = Vec::with_capacity(elems.len());
        let mut inner = Vec::new();
        for e in elems {
            if !matches!(e.kind, PatKind::Tuple(_)) {
                outer.push(e.clone());
                continue;
            }
            // A name no source can write, for the part the next `let` takes apart.
            let name = Ident { span: e.span, name: format!("tuple·{hidden}") };
            hidden += 1;
            let whole = Expr {
                span: e.span,
                kind: ExprKind::Path(Path {
                    span: e.span,
                    segments: vec![dz_ast::PathSegment {
                        span: e.span,
                        name: name.clone(),
                        generics: Vec::new(),
                    }],
                }),
            };
            outer.push(dz_ast::Pat { span: e.span, mutable: false, kind: PatKind::Ident(name) });
            // Its own nesting is taken apart when this one comes round in its turn.
            inner.push(Stmt {
                span: e.span,
                docs: Default::default(),
                kind: StmtKind::Let(dz_ast::LetStmt {
                    span: e.span,
                    mutable: l.mutable,
                    pat: e.clone(),
                    ty: None,
                    init: Some(whole),
                }),
            });
        }
        let mut first = l.clone();
        first.pat = dz_ast::Pat { span: l.pat.span, mutable: false, kind: PatKind::Tuple(outer) };
        out.push(Stmt { span: s.span, docs: s.docs.clone(), kind: StmtKind::Let(first) });
        for (i, st) in inner.into_iter().enumerate() {
            todo.insert(i, st);
        }
    }
    Some(Block { span: b.span, stmts: out })
}
