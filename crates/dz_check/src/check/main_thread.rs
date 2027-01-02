//! What only the main thread may run (spec §22.5).

use super::*;

impl Body<'_, '_> {
    /// The type of what may be stored in `e`, a C global of type `ty` that holds a function
    /// pointer its recipe's `same_thread` does not name: a function any thread may call, though
    /// one read from it is called on the main thread (spec §22.5, D-0260).
    pub(super) fn hook_type(&self, e: hir::ExprId, ty: &Ty) -> Option<Ty> {
        let hir::ExprKind::Static(sym) = self.hir.kind(e) else { return None };
        let Ty::Fn { params, ret, kills, is_unsafe, view, .. } = ty else { return None };
        self.cx.table.foreign_hooks.contains(sym).then(|| {
            // An optional, as a C function pointer is anywhere else, and as `none` clears it.
            Ty::Optional(Arc::new(Ty::Fn {
                params: params.clone(),
                ret: ret.clone(),
                kills: kills.clone(),
                main_thread: MainThread(false),
                is_unsafe: *is_unsafe,
                view: *view,
            }))
        })
    }

    /// `&mut c::g_tick`: what is written through it is no longer known to be written there.
    pub(super) fn refuse_hook_lent(&mut self, span: Span) {
        self.cx.error_help(
            codes::MAIN_THREAD_FN_VALUE,
            span,
            "the library may call the function in this C global on any thread",
            "lent to be written",
            "assign the global itself, `c::on_tick = f`, so that `f` is held to running anywhere; \
             or, if the library calls it only on the thread that called the library, name the \
             global in the recipe's `same_thread` (spec §15.1, §22.5)",
        );
    }

    /// Something this body does outside `unsafe` that only the main thread may do: touch a
    /// plain static, or call a `#[main_thread]` function or C that is not thread-safe.
    pub(super) fn needs_main_thread(&mut self, span: Span, why: String) {
        self.needs_main_thread_as(span, why, false);
    }

    /// [`Self::needs_main_thread`], `call` saying whether it is a call: inside `unsafe`, a
    /// static is vouched for, but which thread a function runs on never is.
    pub(super) fn needs_main_thread_as(&mut self, span: Span, why: String, call: bool) {
        // A pass of a `parallel for` runs on a thread of its own (spec §22.3).
        if !self.parallel_loops.is_empty() && (call || self.unsafe_depth == 0) {
            let already = self.cx.diags.iter().any(|d| {
                d.code == Some(codes::PARALLEL_MAIN_THREAD)
                    && d.labels.iter().any(|l| l.span == span)
            });
            if !already {
                self.cx.error_help(
                    codes::PARALLEL_MAIN_THREAD,
                    span,
                    "a pass of `parallel for` runs on another thread, and this needs the main \
                     thread",
                    why,
                    "the passes run on several threads at once, so none may touch a plain static \
                     or call C that needs the main thread; do it before or after the loop (spec \
                     §22.3, §22.5)",
                );
            }
            return;
        }
        if self.parallel_call == Some(span) {
            if !self.parallel_needs.iter().any(|(s, _)| *s == span) {
                self.parallel_needs.push((span, why));
            }
            return;
        }
        // A place may be checked more than once, as a receiver and then as a place; it is
        // one use. A call counts inside `unsafe` too (T-0707).
        if (call || self.unsafe_depth == 0)
            && !self.main_thread_needs.iter().any(|(s, _)| *s == span)
        {
            self.main_thread_needs.push((span, why));
        }
    }

    /// A call to `name`, whose signature is `sig`, from this body.
    pub(super) fn note_main_thread_call(&mut self, span: Span, sig: &FnSig, name: &str) {
        if !sig.main_thread {
            return;
        }
        let why = if sig.kills_unknown {
            format!("calls `{name}`, from C or C++ its recipe does not mark `thread_safe`")
        } else {
            format!("calls `{name}`, which runs on the main thread only")
        };
        self.needs_main_thread_as(span, why, true);
    }

    /// The constructors a `t` at its default runs where no call of them is in the tree: an
    /// array's elements', and those of a field or a payload whose type is given (T-0798). A default
    /// the checker wrote for a field is asked of here, where it is used, and not where the field is
    /// declared: a value that is given the field never runs it (T-1644).
    pub(super) fn note_default_ctors(&mut self, span: Span, t: &Ty, depth: usize) {
        // A type cannot hold itself inline; the bound only keeps a mistake from looping.
        if depth > 32 {
            return;
        }
        if let Ty::Named { sym, .. } = t {
            // Whichever it is, though this body may not name it: the type's own default runs it.
            let ctors = self.cx.table.struct_sig(*sym).map(|s| s.ctors.as_slice());
            let ctors = ctors.unwrap_or_default();
            if !ctors.is_empty() {
                let Some(sig) = ctors.iter().find(|c| c.required() == 0).cloned() else { return };
                let name = self.cx.res.symbol(*sym).name.clone();
                return self.note_main_thread_call(span, &sig, &name);
            }
        }
        let parts = match t {
            Ty::Array { elem, .. } => vec![elem.as_ref().clone()],
            Ty::Tuple(parts) => parts.clone(),
            Ty::Named { sym, args } => match self.cx.table.get(*sym) {
                Some(ItemSig::Struct(s)) if !self.cx.is_prelude_handle(*sym) => {
                    // A default that is written is held to this itself.
                    let types = self.cx.table.field_types(*sym, args, &s.fields);
                    let own = |f: &crate::FieldSig| !f.has_default;
                    s.fields.iter().zip(types).filter(|(f, _)| own(f)).map(|(_, t)| t).collect()
                }
                Some(ItemSig::Union { variants, .. }) => variants
                    .first()
                    .map_or(Vec::new(), |v| self.cx.table.payload_types(*sym, args, v)),
                _ => return,
            },
            _ => return,
        };
        for p in &parts {
            self.note_default_ctors(span, p, depth + 1);
        }
    }

    /// What the `clone` of `owner` runs before its own statements: the default of each field, one it
    /// assigns later too (spec §6.2). What a constructor does is `dz_mono`'s to say, since an
    /// opening statement gives a field its first value (spec §6.2).
    pub(super) fn note_field_defaults(&mut self, span: Span, owner: SymbolId) {
        let Some(sig) = self.cx.table.struct_sig(owner) else { return };
        let types: Vec<Ty> =
            sig.fields.iter().filter(|f| !f.has_default).map(|f| f.ty.clone()).collect();
        for t in &types {
            self.note_default_ctors(span, t, 0);
        }
    }

    /// A value made here, or taken by value, that runs a `#[main_thread]` drop when it
    /// dies: wherever it is made or kept, it must die on the main thread (spec §22.5).
    pub(super) fn note_main_thread_value(&mut self, span: Span, ty: &Ty) {
        // A default builds part of a value whose type holds it, and that value is noted
        // wherever it is built.
        if matches!(
            self.hir.owner(),
            BodyOwner::FieldDefault { .. } | BodyOwner::PayloadDefault { .. }
        ) {
            return;
        }
        if self.cx.table.dies_on_main_thread(ty) {
            let n = self.cx.name_of(ty);
            self.needs_main_thread(
                span,
                format!("holds a `{n}`, whose drop runs on the main thread only"),
            );
        }
    }

    /// A static named in this body. One every thread has its own, or one whose type
    /// synchronises, needs nothing; any other is the main thread's (spec §7.7, §22.5).
    pub(super) fn note_static(&mut self, span: Span, sym: SymbolId, ty: &Ty) {
        if self.cx.table.is_thread_local(sym) || self.cx.table.synchronises(ty) {
            return;
        }
        let name = self.cx.res.symbol(sym).name.clone();
        self.needs_main_thread(span, format!("touches the static `{name}`"));
    }

    /// What `#[main_thread]` may be on this body's function: `Some(false)` when it
    /// implements a trait method or overrides a `virtual` one that does not say it, since a
    /// call through the trait or the base may run anywhere; `None` when it is the function's
    /// own to say.
    fn main_thread_ceiling(&self, sig: &FnSig) -> Option<(bool, String)> {
        match self.hir.owner() {
            BodyOwner::Copy(_) => Some((false, "`Clone::clone`".to_owned())),
            BodyOwner::ImplMethod { imp, name } => {
                let imp = self.cx.table.impls().get(*imp as usize)?;
                let theirs = self.cx.table.trait_method(&imp.trait_ref, &imp.self_ty, name)?;
                let t = self.cx.res.symbol(imp.trait_ref.trait_sym).name.clone();
                Some((theirs.main_thread, format!("`{t}::{name}`")))
            }
            BodyOwner::Method { owner, name } if sig.dispatch == Dispatch::Override => {
                let name = name.split('#').next().unwrap_or(name);
                self.cx.table.with_bases(*owner).into_iter().skip(1).find_map(|b| {
                    let bsig = self.cx.table.struct_sig(b)?;
                    let key = bsig.overloads.get(name)?.first()?;
                    let theirs = bsig.methods.get(key)?;
                    let base = self.cx.res.symbol(b).name.clone();
                    Some((theirs.main_thread, format!("`{base}::{name}`")))
                })
            }
            _ => None,
        }
    }

    /// Hold a function's `#[main_thread]` to its body, as a `kills` clause is held (spec
    /// §22.5): a body that needs the main thread says so, and one that says so needs it.
    pub(super) fn settle_main_thread(&mut self, f: &FnDecl, sig: &FnSig) {
        // An `extern fn` is `std`'s, whose native code vouches for itself; a function with
        // no body promises only what its signature says.
        if f.body.is_none() || f.is_extern {
            return;
        }
        let needs = std::mem::take(&mut self.main_thread_needs);
        let ceiling = self.main_thread_ceiling(sig);
        let name = f.name.name.clone();
        let file = self.cx.file;
        if let Some((span, why)) = needs.first().cloned() {
            if sig.entry_point && !sig.any_thread {
                return;
            }
            let may_need_it = ceiling.as_ref().map_or(sig.main_thread, |c| c.0);
            match ceiling {
                _ if f.is_event() && !may_need_it => {
                    let name = self.cx.text(f.name.span).unwrap_or(&name).to_owned();
                    let d = Diagnostic::error(
                        codes::MAIN_THREAD_NOT_IN_TRAIT,
                        format!("`{name}` may run on many threads at once, and this needs the main one"),
                    )
                    .at(file, span, why)
                    .with_help(
                        "its library calls it from any thread, with the state lent as `&`: keep what it \
                         changes in the state, in a `Mutex` or an atomic, and call what needs the main \
                         thread from an event that is lent `&mut` (spec §3.1, §22.5)",
                    );
                    self.cx.diags.push(d);
                }
                Some((false, theirs)) => {
                    self.cx.diags.push(
                        Diagnostic::error(
                            codes::MAIN_THREAD_NOT_IN_TRAIT,
                            format!("`{name}` runs on the main thread only, and {theirs} may run on any"),
                        )
                        .at(file, span, why)
                        .with_help(format!(
                            "a call through {theirs} may run on any thread, so what implements it \
                             may not need the main thread: reach the static through a `Mutex` or \
                             an atomic, or mark {theirs} `#[main_thread]` (spec §22.5)"
                        )),
                    );
                }
                _ if sig.main_thread => {}
                _ => {
                    let mut d = Diagnostic::error(
                        codes::MAIN_THREAD_NOT_DECLARED,
                        format!("`{name}` runs on the main thread only, and does not say so"),
                    )
                    .at(file, span, why)
                    .with_help(
                        "a function that touches a plain static, or calls one that does or C \
                         that needs the main thread, is written `#[main_thread]`, so no other \
                         thread ever runs it; or reach the static through a `Mutex` or an \
                         atomic (spec §22.5)",
                    );
                    if needs.len() > 1 {
                        d = d.with_note(format!(
                            "and {} more place{} in the body",
                            needs.len() - 1,
                            if needs.len() == 2 { "" } else { "s" }
                        ));
                    }
                    // A callback C is given would be refused with the mark (DZ0594) but for
                    // the recipe's word, and no `unsafe` does instead (T-1104).
                    let method = matches!(self.hir.owner(), BodyOwner::Method { .. });
                    if !method && !self.cx.ws.module(self.cx.module).cpp_deps.is_empty() {
                        d = d.with_note(format!(
                            "where C calls `{name}`, on the thread it is given it on, mark it and \
                             name the C function in its recipe's `same_thread` (spec §15.1)"
                        ));
                    }
                    if let Some(edit) = self.main_thread_insertion(f) {
                        d = d.with_fix("add `#[main_thread]`", vec![edit]);
                    }
                    self.cx.diags.push(d);
                }
            }
            return;
        }
        let Some(written) = sig.main_thread_span else { return };
        // The mark a library's `on tick` is given, wherever it is written without one.
        if written == f.name.span {
            return;
        }
        // A `virtual` method and a trait's default body speak for what replaces them, which
        // may need the main thread where they do not.
        let speaks_for_others = f.dispatch == Dispatch::Virtual
            || matches!(self.hir.owner(), BodyOwner::Method { owner, .. }
                if self.cx.res.symbol(*owner).kind == SymbolKind::Trait);
        // What it gives a generic may need the main thread there, which its instances say: one
        // that had to be marked for them could not be left unmarked (T-1160).
        let given = self.hir.types_given();
        let for_an_instance = given.iter().any(|t| self.cx.table.may_be_built_on_main_thread(t, 0));
        // Nor can the part of its body this build leaves out be read here: `#if DEBUG { … }` may
        // hold all that needs it, and a mark cannot be under a flag (T-1568).
        let in_another_build = f.part_left_out && !sig.entry_point;
        if speaks_for_others || for_an_instance || in_another_build {
            return;
        }
        let why = if sig.entry_point && !sig.any_thread {
            "an entry point is on the main thread already"
        } else {
            "nothing in the body needs the main thread"
        };
        let mut d = Diagnostic::error(
            codes::MAIN_THREAD_UNNEEDED,
            format!("`{name}` is `#[main_thread]`, and nothing in it needs to be"),
        )
        .at(file, written, why)
        .with_help(
            "`#[main_thread]` keeps a function off every other thread, so it is written only \
             where the body touches a plain static or calls what does (spec §22.5)",
        );
        // The mark is often written to pass the function where a `#[main_thread] fn` is
        // wanted, read as a promise the value must make; it is a permission (T-0411). Said
        // always: whether the function is used as a value is known only once every body is.
        if !sig.entry_point {
            d = d.with_note(format!(
                "any function fits a `#[main_thread] fn` type, so the mark is not needed to \
                 pass `{name}` where one is wanted (spec §22.5)"
            ));
        }
        if let Some(edit) = self.main_thread_removal(written) {
            d = d.with_fix("remove `#[main_thread]`", vec![edit]);
        }
        self.cx.diags.push(d);
    }

    /// A field's or a payload's default runs wherever its struct is built, on any thread, so
    /// it may need nothing of the main thread (spec §22.5).
    pub(super) fn settle_main_thread_value(&mut self) {
        let needs = std::mem::take(&mut self.main_thread_needs);
        let Some((span, why)) = needs.into_iter().next() else { return };
        // Each thread builds its own `#[thread_local]` static when it first touches it, and drops
        // it as it ends (spec §7.7, T-1164).
        if matches!(self.hir.owner(), BodyOwner::Static(s) if self.cx.table.is_thread_local(*s)) {
            self.cx.error_help(
                codes::MAIN_THREAD_NOT_DECLARED,
                span,
                "every thread has its own `#[thread_local]` static, and this one needs the main \
                 thread",
                why,
                "a `#[thread_local]` static is built by each thread that touches it, and dropped \
                 there as the thread ends, so it may not hold what only the main thread may build \
                 or drop; use a plain static, which is the main thread's (spec §7.7, §22.5)",
            );
            return;
        }
        if !matches!(
            self.hir.owner(),
            BodyOwner::FieldDefault { .. } | BodyOwner::PayloadDefault { .. }
        ) {
            return;
        }
        self.cx.error_help(
            codes::MAIN_THREAD_NOT_DECLARED,
            span,
            "a default runs wherever its value is built, and this one needs the main thread",
            why,
            "a default runs on whichever thread builds the value, so it may not touch a plain \
             static or call what does; set the field in a constructor or a function marked \
             `#[main_thread]` instead (spec §22.5)",
        );
    }

    /// `#[main_thread]` written on its own line above `f`, indented as `f` is.
    fn main_thread_insertion(&self, f: &FnDecl) -> Option<dz_diag::Edit> {
        let text = self.cx.map.try_get(self.cx.file)?.text();
        // A function a macro wrote has its tokens at the invocation (§12): no edit here can
        // reach its declaration.
        let name = f.name.span;
        if text.get(name.start as usize..name.end as usize) != Some(f.name.name.as_str()) {
            return None;
        }
        let at = f.span.start as usize;
        let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let indent: String =
            text[line_start..at].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let first = line_start + indent.len();
        Some(dz_diag::Edit {
            file: self.cx.file,
            span: Span::new(first, first),
            text: format!("#[main_thread]\n{indent}"),
        })
    }

    /// The written `#[main_thread]` gone, with the space after it up to the next token.
    fn main_thread_removal(&self, written: Span) -> Option<dz_diag::Edit> {
        let text = self.cx.map.try_get(self.cx.file)?.text();
        let start = written.start as usize;
        let rest = text.get(written.end as usize..)?;
        let end = written.end as usize + (rest.len() - rest.trim_start().len());
        Some(dz_diag::Edit { file: self.cx.file, span: Span::new(start, end), text: String::new() })
    }
}
