//! `parallel { … }`: calls that run at the same time (spec §22.3, D-0118).
//!
//! The checker holds each statement of the block to one call that returns nothing, keeps a
//! function that needs the main thread out of it, and lets an argument cross only as §22.2
//! says: as `&T` when `T` is `Share`, as `&mut T` or by value when `T` is `Send`. Whether two
//! calls reach the same place is the ties analysis's question, asked in `dz_flow`.

use dz_ast::{Block, Expr, ExprKind, PatKind, StmtKind};
use dz_diag::{codes, Diagnostic};
use dz_hir::{self as hir, ExprId, LocalId};
use dz_span::Span;

use super::Body;
use crate::threads::Crossing;
use crate::ty::Ty;

impl Body<'_, '_> {
    /// The number of a `parallel(n)`, worked out before the statement into a local of its own, so
    /// it is once, and whatever it calls or makes is a plain `let`'s (spec §22.3, D-0288). The
    /// local, and the `let`, which goes in `parallel_before` once what is inside is checked.
    pub(super) fn parallel_at_most(&mut self, n: Option<&Expr>) -> Option<(LocalId, hir::StmtId)> {
        let n = n?;
        let c = self.expr(n, None);
        let c = self.read_operand(c, n);
        if !c.ty.is_wildcard() && !c.ty.is_integral() {
            let name = self.cx.name_of(&c.ty);
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                n.span,
                format!("`parallel` takes how many threads, an integer, found `{name}`"),
                "not an integer",
                "`parallel(2)` runs on two threads at most, and plain `parallel` on every core (spec \
                 §22.3)",
            );
            return None;
        }
        let ty = c.ty.defaulted();
        let local = self.hir.local("at most·", ty, false, n.span, hir::LocalKind::Let);
        let kind = hir::StmtKind::Let { local: Some(local), init: Some(c.id) };
        Some((local, self.hir.stmt(n.span, kind)))
    }

    pub(super) fn parallel_stmt(&mut self, at_most: Option<&Expr>, b: &Block) -> hir::StmtKind {
        let at_most = self.parallel_at_most(at_most);
        let mut calls = Vec::new();
        let mut results = Vec::new();
        let mut lets = Vec::new();
        for s in &b.stmts {
            // A line is a call, or a `let` of one, which may take an `or` clause: the clause
            // runs after the block, on this thread, as the `let` does (spec §22.3).
            let (call, line) = match &s.kind {
                StmtKind::Expr(e) if matches!(e.kind, ExprKind::Call { .. }) => (e, None),
                StmtKind::Let(l) => match l.init.as_ref().map(|i| (i, &i.kind)) {
                    Some((init, ExprKind::Call { .. })) => (init, Some((l, init, None))),
                    Some((init, ExprKind::Or { expr, clause }))
                        if matches!(expr.kind, ExprKind::Call { .. }) =>
                    {
                        (&**expr, Some((l, init, Some(clause))))
                    }
                    Some((init, _)) => {
                        self.not_a_call(init.span, "this is not a call");
                        continue;
                    }
                    None => {
                        self.not_a_call(s.span, "a `let` here binds what a call returns");
                        continue;
                    }
                },
                _ => {
                    self.not_a_call(s.span, "this is not a call");
                    continue;
                }
            };
            if line.is_some() && self.deferred.is_some() {
                self.cx.error_help(
                    codes::PARALLEL_NOT_A_CALL,
                    s.span,
                    "a deferred `parallel` block binds nothing",
                    "this runs as the scope ends",
                    "a `defer`red block runs as its scope ends, after everything that could \
                     read what it binds; bind the result in a block that is not deferred (spec \
                     §6.5, §22.3)",
                );
                continue;
            }
            let declared = line.and_then(|(l, _, _)| l.ty.as_ref()).map(|t| {
                let t = self.cx.lower_type(t);
                self.subst(&t)
            });
            // A declared type is what the call is to return, unless an `or` comes between.
            let expected = match line {
                Some((_, _, None)) => declared.clone(),
                _ => None,
            };
            let saved = self.parallel_call.replace(call.span);
            self.stmt_position = line.is_none();
            let c = self.expr(call, expected.as_ref());
            self.stmt_position = false;
            self.parallel_call = saved;
            for (span, why) in std::mem::take(&mut self.parallel_needs) {
                self.cx.error_help(
                    codes::PARALLEL_MAIN_THREAD,
                    span,
                    "a call in `parallel` runs on another thread, and this one needs the main thread",
                    why,
                    "every call in `parallel` but the first runs on a thread of its own, so none \
                     may touch a plain static or call C that needs the main thread; call it \
                     before or after the block (spec §22.3, §22.5)",
                );
            }
            if !matches!(self.hir.kind(c.id), hir::ExprKind::Call { .. } | hir::ExprKind::Error) {
                self.not_a_call(call.span, "this is not a call of a function");
                continue;
            }
            let Some((l, init, clause)) = line else {
                if !matches!(c.ty, Ty::Void | Ty::Error | Ty::Never) {
                    let ty = self.cx.name_of(&c.ty);
                    self.cx.error_help(
                        codes::PARALLEL_NOT_A_CALL,
                        call.span,
                        "a call in `parallel` whose result is lost",
                        format!("this returns `{ty}`"),
                        "bind what it returns with `let`, which is there after the block: \
                         `let x = f(…)` (spec §22.3)",
                    );
                    continue;
                }
                self.parallel_crossings(c.id);
                calls.push(c.id);
                results.push(None);
                continue;
            };
            if matches!(c.ty, Ty::Void) {
                self.cx.error(
                    codes::TYPE_MISMATCH,
                    call.span,
                    "cannot bind a value of type `void`",
                    "this call returns nothing",
                );
                continue;
            }
            // As anywhere else, a failure is handled where the call is (spec §9.7).
            if matches!(c.ty, Ty::Fallible(_)) && clause.is_none() {
                self.cx.error_help(
                    codes::UNUSED_RESULT,
                    call.span,
                    "fallible call not consumed",
                    "a failure cannot be stored, only handled",
                    "add an `or` clause: `let v = f() or return`, or `let v = f() or \
                     <fallback>` (spec §9.7)",
                );
                continue;
            }
            // What the call returns is made on the thread that ran it and read on this one.
            let made = match &c.ty {
                Ty::Fallible(inner) => (**inner).clone(),
                t => t.clone(),
            };
            self.crossing(call.span, &made, Crossing::Send, "result");
            self.parallel_crossings(c.id);
            let result =
                self.hir.local("result·", c.ty.clone(), false, call.span, hir::LocalKind::Let);
            calls.push(c.id);
            results.push(Some(result));
            lets.push((l, init, clause, result, c.ty.clone(), declared));
        }
        // Each `let`, in written order, once every call has finished: the first failure an
        // `or return` passes on is the first line's that failed, and what the others made is
        // dropped as the `let`s that would have bound it are left (spec §22.3).
        // Handed to the block around once all are made: a clause's own block takes what is
        // pending when it ends.
        let mut after = Vec::new();
        for (l, init, clause, result, ty, declared) in lets {
            let read = self.hir.expr(init.span, ty, hir::ExprKind::Local(result));
            let value = match clause {
                Some(clause) => self.or_on(read, init.span, clause, init, false),
                None => read,
            };
            let ty = match &declared {
                Some(d) => {
                    if clause.is_some() {
                        self.expect(d, &value.ty, init.span);
                    }
                    d.clone()
                }
                None => value.ty.defaulted(),
            };
            let locals = self.bind_pattern(&l.pat, &ty, l.mutable, hir::LocalKind::Let);
            let kind = match &l.pat.kind {
                PatKind::Tuple(_) => hir::StmtKind::LetTuple { locals, init: value.id },
                _ => hir::StmtKind::Let {
                    local: locals.into_iter().next().flatten(),
                    init: Some(value.id),
                },
            };
            let id = self.hir.stmt(l.pat.span, kind);
            after.push(id);
        }
        self.parallel_after = after;
        self.parallel_before = at_most.map(|(_, before)| before);
        hir::StmtKind::Parallel { calls, results, at_most: at_most.map(|(n, _)| n) }
    }

    fn not_a_call(&mut self, span: Span, label: &str) {
        self.cx.error_help(
            codes::PARALLEL_NOT_A_CALL,
            span,
            "a statement in `parallel` is one call",
            label,
            "each line of `parallel { … }` is a call to a function or a method, and the calls \
             run at the same time; work out what they need before the block (spec §22.3)",
        );
    }

    /// Hold each argument of the call `id`, and its receiver, to what may cross to another
    /// thread (spec §22.2, §22.3).
    fn parallel_crossings(&mut self, id: ExprId) {
        let hir::ExprKind::Call { callee, args } = self.hir.kind(id).clone() else { return };
        if let hir::Callee::Method { recv, owner, name, .. }
        | hir::Callee::BaseMethod { recv, owner, name } = &callee
        {
            let ty = self.hir.ty(*recv).peeled_refs().clone();
            let takes_self = self.cx.table.methods_sig(*owner).and_then(|s| {
                let key = s.overloads.get(name).and_then(|keys| keys.first()).unwrap_or(name);
                s.methods.get(key).and_then(|m| m.takes_self)
            });
            let span = self.hir.span(*recv);
            match takes_self {
                Some(true) => self.crossing(span, &ty, Crossing::Send, "`&mut self`"),
                Some(false) => self.crossing(span, &ty, Crossing::Share, "`&self`"),
                None => {
                    self.crossing(span, &ty, Crossing::Send, "`self`");
                    self.crossing(span, &ty, Crossing::Share, "`self`");
                }
            }
        }
        // A closure called there is given to it, as one passed to a call is (T-0929).
        let run = match callee {
            hir::Callee::Value(f) => Some(f),
            _ => None,
        };
        for a in run.into_iter().chain(args) {
            if matches!(self.hir.kind(a), hir::ExprKind::DefaultArg(_)) {
                continue;
            }
            let span = self.hir.span(a);
            match self.hir.ty(a).clone() {
                Ty::Ref { mutable: false, inner } => {
                    self.crossing(span, &inner, Crossing::Share, "`&`")
                }
                Ty::Slice { mutable: false, elem } | Ty::ConstSlice(elem) => {
                    self.crossing(span, &elem, Crossing::Share, "`&`")
                }
                Ty::Ref { mutable: true, inner } => {
                    self.crossing(span, &inner, Crossing::Send, "`&mut`")
                }
                Ty::Slice { mutable: true, elem } => {
                    self.crossing(span, &elem, Crossing::Send, "`&mut`")
                }
                ty => self.crossing(span, &ty, Crossing::Send, "value"),
            }
        }
    }

    /// Report `ty`, lent to another thread as `how`, unless it crosses as `which`.
    fn crossing(&mut self, span: Span, ty: &Ty, which: Crossing, how: &str) {
        if ty.is_wildcard() {
            return;
        }
        let Some(blocker) = self.cx.table.parallel_crossing_blocker(ty, which) else { return };
        let name = self.cx.name_of(ty);
        let (trait_name, rule) = match which {
            Crossing::Share => (
                "Share",
                "an argument lent as `&` is read by another thread while this one may read it \
                 too, so its type is `Share`",
            ),
            Crossing::Send => (
                "Send",
                "an argument given by value or lent as `&mut` is the other thread's while the \
                 call runs, so its type is `Send`",
            ),
        };
        let held = self.cx.describe_blocker(&blocker);
        let rule = if how == "result" {
            "a call's result is made on another thread and handed back to this one, so its \
             type is `Send`"
        } else {
            rule
        };
        let own_it = self.cx.own_it_help(&blocker, which).unwrap_or_default();
        let help = format!("{rule}; `{name}` is not, since {held} (spec §22.2, §22.3){own_it}");
        let message = match how {
            "value" => format!("`{name}` may not cross to another thread given by value"),
            "result" => format!("`{name}` may not cross back from another thread as a result"),
            _ => format!("`{name}` may not cross to another thread lent as {how}"),
        };
        let d = Diagnostic::error(codes::PARALLEL_NOT_SEND, message)
            .at(self.cx.file, span, format!("`{name}` is not `{trait_name}`"))
            .with_help(help);
        self.cx.diags.push(d);
    }
}
