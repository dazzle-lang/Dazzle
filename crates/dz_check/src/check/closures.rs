//! Closures and what they capture (spec §7.8).

use super::*;

impl Body<'_, '_> {
    /// Push the node the checker just decided on, tagged with its source expression.
    /// A closure (spec §7.8, D-0112): its body checked as a function's, in an arena of its
    /// own, with every name around it in scope as a capture. What the body uses of them is
    /// captured by reference, `&` where it only reads and `&mut` where it writes, and the
    /// closure's value is a `view fn` holding a reference to each.
    pub(super) fn closure(
        &mut self,
        c: &dz_ast::Closure,
        e: &Expr,
        expected: Option<&Ty>,
    ) -> Checked {
        // A generic call inferring its type arguments asks what this closure returns: with no
        // result written, it is what the body's `return`s give, not the expected type's.
        let from_body = std::mem::take(&mut self.closure_ret_from_body) && c.ret.is_none();
        let wanted = match expected.map(|t| self.subst(t)) {
            Some(Ty::Fn { params, ret, kills, main_thread, .. }) => {
                Some((params, ret, kills, main_thread))
            }
            _ => None,
        };
        let mut params = Vec::new();
        for (i, p) in c.params.iter().enumerate() {
            let given = wanted.as_ref().and_then(|w| w.0.get(i).cloned());
            let ty = match (&p.ty, given) {
                (Some(t), _) => self.cx.lower_type(t),
                (None, Some(t)) => t,
                (None, None) => {
                    self.cx.error_help(
                        codes::CLOSURE_PARAM_TYPE,
                        p.name.span,
                        format!("the type of `{}` is not known here", p.name.name),
                        "nothing says what this parameter is",
                        format!(
                            "a closure's parameters take their types from the `view fn` it is \
                             passed as; where there is none, write it: `fn({}: T)` (spec §7.8)",
                            p.name.name
                        ),
                    );
                    Ty::Error
                }
            };
            params.push(ty);
        }
        let (ret, fallible) = match (&c.ret, wanted.as_ref().map(|w| (*w.1).clone())) {
            (Some(t), _) => (self.cx.lower_type(t), c.fallible),
            (None, Some(Ty::Fallible(t))) => ((*t).clone(), true),
            (None, Some(t)) => (t, c.fallible),
            // Nothing says the result: it is none, as a function's with no `->`, unless a
            // parameter's type was not known either, when what the call gives is unknown too
            // and the mistake is reported once, there.
            (None, None) if params.contains(&Ty::Error) => (Ty::Error, c.fallible),
            (None, None) => (Ty::Void, c.fallible),
        };
        let unsaid = !from_body && wanted.is_none() && c.ret.is_none() && matches!(ret, Ty::Void);
        // Read from the body below; until then any `return` fits.
        let ret = if from_body { Ty::Error } else { ret };
        let (kills, main_thread) = match &wanted {
            Some((_, _, k, m)) => (k.clone(), *m),
            None => (ty::FnKills::none(), ty::MainThread(false)),
        };
        let fn_ty = Ty::Fn {
            params: params.clone(),
            ret: std::sync::Arc::new(if fallible {
                Ty::fallible(ret.clone())
            } else {
                ret.clone()
            }),
            kills,
            main_thread,
            // A closure's body is Dazzle's, checked as it stands, so calling it is safe.
            is_unsafe: ty::Unsafe(false),
            view: true,
        };

        // Every name in scope, as the closure may capture it. One scope holds them all, and
        // the parameters after them, which shadow any of the same name.
        let mut visible: HashMap<String, Local> = HashMap::new();
        for scope in &self.scopes {
            for (name, local) in scope {
                visible.insert(name.clone(), local.clone());
            }
        }
        let mut sources = Vec::new();
        let mut scope = HashMap::new();
        for (name, local) in visible {
            // Not a value, so there is nothing of it to capture.
            if let Slot::Field(_) = local.slot {
                scope.insert(name, local);
                continue;
            }
            let k = sources.len();
            let span = match local.slot {
                Slot::Local(id) => Some(self.hir.local_span(id)),
                Slot::Capture(k) => self.closure_frames.last().and_then(|f| f.sources[k].span),
                Slot::SelfField { .. } | Slot::Field(_) => None,
            };
            let source =
                CaptureSource { name: name.clone(), slot: local.slot, ty: local.ty.clone(), span };
            sources.push(source);
            scope.insert(
                name,
                Local { ty: local.ty, mutable: local.mutable, slot: Slot::Capture(k) },
            );
        }

        let index = self.hir.closures.len();
        let owner = BodyOwner::Closure { parent: Box::new(self.hir.owner().clone()), index };
        let file = self.cx.file;
        let parent =
            std::mem::replace(&mut self.hir, BodyBuilder::new(owner, file, e.span, ret.clone()));
        self.closure_frames.push(ClosureFrame { sources, parent, at: self.at });
        self.last_at += 1;
        self.at = self.last_at;
        let scopes = std::mem::replace(&mut self.scopes, vec![scope]);
        let env = self.env;
        self.new_env();
        let saved_ret = std::mem::replace(&mut self.ret, ret);
        let saved_fallible = std::mem::replace(&mut self.fallible, fallible);
        let loops = std::mem::take(&mut self.loops);
        // A closure written in a `defer` is a function of its own, which may return.
        let deferred = self.deferred.take();
        let self_local = self.self_local.take();
        let self_local_ty = self.self_local_ty.take();
        let unbound = std::mem::take(&mut self.unbound);
        let binding_prefix = std::mem::replace(&mut self.binding_prefix, false);
        let in_base_init = std::mem::replace(&mut self.in_base_init, false);
        let stmt_position = std::mem::replace(&mut self.stmt_position, false);
        let pending_nones = std::mem::take(&mut self.pending_nones);
        let or_blocks = std::mem::take(&mut self.or_blocks);
        // Its parameters may have other types the next time it is checked.
        let or_settled = std::mem::take(&mut self.or_settled);
        let body_returns = std::mem::replace(&mut self.body_returns, from_body.then(Vec::new));
        let ret_unsaid = std::mem::replace(&mut self.ret_unsaid, unsaid.then_some(false));

        for (p, ty) in c.params.iter().zip(&params) {
            self.bind(&p.name.name, ty.clone(), false, LocalKind::Param, p.name.span);
        }
        let root = self.block(&c.body, None).id;

        let returned = std::mem::replace(&mut self.body_returns, body_returns);
        // What it returns was reported: what is wanted of the closure is not a mistake of its own.
        let unsaid = std::mem::replace(&mut self.ret_unsaid, ret_unsaid) == Some(true);
        let returned = returned.or(unsaid.then(|| vec![Ty::Error]));
        let fn_ty = match returned {
            // The first `return` with a value says the result: `error(…)` gives none, and a
            // fallible call returned from a fallible closure gives its success type.
            Some(seen) => {
                let any_text = seen.contains(&Ty::Str);
                let ret = seen
                    .into_iter()
                    .filter(|_| !unsaid)
                    .map(|t| match t {
                        Ty::Fallible(inner) => (*inner).clone(),
                        t => t,
                    })
                    .find(|t| !matches!(t, Ty::Never | Ty::Error))
                    .map(|t| if t == Ty::ConstStr && any_text { Ty::Str } else { t.defaulted() })
                    .unwrap_or(if unsaid { Ty::Error } else { Ty::Void });
                match fn_ty {
                    Ty::Fn { params, kills, main_thread, is_unsafe, view, .. } => Ty::Fn {
                        params,
                        ret: std::sync::Arc::new(if fallible { Ty::fallible(ret) } else { ret }),
                        kills,
                        main_thread,
                        is_unsafe,
                        view,
                    },
                    other => other,
                }
            }
            None => fn_ty,
        };

        self.pending_nones = pending_nones;
        self.or_blocks = or_blocks;
        self.or_settled = or_settled;
        self.stmt_position = stmt_position;
        self.in_base_init = in_base_init;
        self.binding_prefix = binding_prefix;
        self.unbound = unbound;
        self.self_local_ty = self_local_ty;
        self.self_local = self_local;
        self.deferred = deferred;
        self.loops = loops;
        self.fallible = saved_fallible;
        self.ret = saved_ret;
        self.scopes = scopes;
        self.env = env;
        let frame = self.closure_frames.pop().expect("the closure's own frame");
        let mut own = std::mem::replace(&mut self.hir, frame.parent);
        own.settle_captures();
        if let Ty::Fn { kills, .. } = &fn_ty {
            own.closure_kills = Some(kills.clone());
        }
        let captured = own.captured.clone();
        report_literals_past_type(self.cx, &own);
        let mut body = own.finish(root, fallible);
        super::places::refuse_addresses(self.cx, &body);
        super::function::warn_saved_references(self.cx, &body, &self.copies_here());
        self.at = frame.at;
        crate::moves::insert(&mut body, &self.cx.table);
        // Looked for by where it is: one met before, as this was checked for a call's other
        // overload, is not noted again.
        let inside = |s: &Span| e.span.start <= s.start && s.end <= e.span.end;
        body.main_thread_need = (self.main_thread_needs.iter().chain(&self.parallel_needs))
            .find(|(s, _)| inside(s))
            .cloned();

        // The environment, built here, in the body around the closure: a reference to each
        // place captured, in the order of the closure's parameters for them.
        // Its nodes are the compiler's, at the closure's first byte, which no name or type
        // the editor is asked about is at.
        let at = Span { start: e.span.start, end: e.span.start };
        let mut env = Vec::new();
        for cap in &captured {
            let source = &frame.sources[cap.source];
            let ty = source.ty.clone();
            if cap.written {
                let local = match source.slot {
                    Slot::Local(id) => Some(Some(id)),
                    Slot::SelfField { .. } => Some(None),
                    Slot::Capture(_) | Slot::Field(_) => None,
                };
                if let Some(local) = local {
                    let name = source.name.clone();
                    self.parallel_capture_written(e.span, local, &name);
                }
            }
            let place = match source.slot {
                Slot::Local(id) => self.hir.expr(at, ty.clone(), hir::ExprKind::Local(id)).id,
                Slot::SelfField { index } => {
                    let self_ty = self.self_local_ty.clone().unwrap_or(Ty::Error);
                    let kind = match self.self_local {
                        Some(me) => {
                            let base = self.hir.expr(at, self_ty, hir::ExprKind::Local(me));
                            hir::ExprKind::Field { base: base.id, index }
                        }
                        None => hir::ExprKind::Error,
                    };
                    self.hir.expr(at, ty.clone(), kind).id
                }
                Slot::Field(_) => self.hir.expr(at, Ty::Error, hir::ExprKind::Error).id,
                Slot::Capture(k) => {
                    if cap.written {
                        self.capture_written(k, at);
                    }
                    let outer = self.capture(k, at);
                    self.hir.expr(at, ty.clone(), hir::ExprKind::Deref(outer)).id
                }
            };
            let ref_ty = Ty::Ref { mutable: cap.written, inner: std::sync::Arc::new(ty) };
            let kind = hir::ExprKind::Ref { mutable: cap.written, place, temporary: false };
            env.push(self.hir.expr(at, ref_ty, kind).id);
        }
        self.hir.closures.push(body);
        let closure = self.mk(e, fn_ty, hir::ExprKind::Closure { index, env });
        let writes = captured.iter().any(|c| c.written);
        self.closure_writes.insert((self.at, closure.id), writes);
        closure
    }

    /// A node naming the innermost closure's capture `k`, typed `&T` until the body is seen
    /// to write it.
    pub(super) fn capture(&mut self, k: usize, span: Span) -> hir::ExprId {
        let cap = self.capture_local(k, span);
        let ty = self.hir.local_ty(cap).clone();
        self.hir.expr(span, ty, hir::ExprKind::Local(cap)).id
    }

    /// The parameter holding the innermost closure's capture `k`, made if it is not yet.
    fn capture_local(&mut self, k: usize, span: Span) -> hir::LocalId {
        match self.hir.captured.iter().find(|c| c.source == k) {
            Some(c) => c.local,
            None => {
                let frame = self.closure_frames.last().expect("a capture inside a closure");
                let source = &frame.sources[k];
                let name = source.name.clone();
                let ty = Ty::Ref { mutable: false, inner: std::sync::Arc::new(source.ty.clone()) };
                let at = source.span.unwrap_or(span);
                let local = self.hir.local(&name, ty, false, at, LocalKind::Param);
                self.hir.captured.push(crate::build::Captured { source: k, local, written: false });
                local
            }
        }
    }

    /// The innermost closure writes its capture `k`, which it therefore holds as `&mut`.
    pub(super) fn capture_written(&mut self, k: usize, span: Span) {
        self.capture_local(k, span);
        if let Some(c) = self.hir.captured.iter_mut().find(|c| c.source == k) {
            c.written = true;
        }
    }
}
