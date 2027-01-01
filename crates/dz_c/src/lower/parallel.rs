//! `parallel for` and `parallel` calls (spec §22).

use super::*;

/// Who runs the passes of a `parallel for`.
pub(super) enum Threads {
    /// Every worker, or no more than the local says.
    AtMost(Option<LocalId>),
    /// This thread, a range of them: the loop in a `parallel for … into` (D-0289).
    OneOf(ExprId, ExprId),
}

impl<'g, 'a> Lower<'g, 'a> {
    /// `parallel for` (spec §22.3). The subject is evaluated here, once, and its passes
    /// counted; the body becomes a function of its own, `(context, lo, hi)`, that walks the
    /// passes `lo..hi`, and the runtime cuts the passes into one range per core and runs it on
    /// each, returning once all have. The function reaches the locals the body names through
    /// the context, an array of pointers to them, as the C++ output's lambda captures them by
    /// reference. A range or an array is indexed; an iterator walks the part
    /// `ParallelIterate::part` makes of it. The bindings are a `for`'s.
    pub(super) fn parallel_for(
        &mut self,
        bindings: &[Option<LocalId>],
        subject: ExprId,
        body: BlockId,
        shape: hir::ForShape,
        label: Option<u32>,
        threads: Threads,
    ) {
        let subject_ty = self.ty(subject).clone();
        let looked = match &subject_ty {
            Ty::Ptr { inner, .. } => inner.peeled_refs().clone(),
            t => t.peeled_refs().clone(),
        };
        let behind = matches!(subject_ty, Ty::Ref { .. } | Ty::Ptr { .. });
        // What the subject leaves for the passes: C locals of the outer function, by name and
        // C type, which the pass function reads through the context too.
        let mut held: Vec<(String, String)> = Vec::new();
        let k = "dz_k";
        enum Head {
            /// Indexed passes, `lo..hi`, each reaching `item`.
            Index(Pass),
            /// An iterator's part: `cut`, the call `part(&it, lo, hi)`, which gives an `it_c`,
            /// walked with `valid`, `get` and `advance`, which take `walked`, its address.
            Part {
                it_c: String,
                cut: Expr,
                walked: Expr,
                valid: String,
                get: String,
                advance: String,
                item_ty: Ty,
                /// What drops a part, where one owns something.
                glue: Option<String>,
            },
        }
        let (count, head) = match (&self.body.expr(subject).kind, &looked) {
            (ExprKind::Range { start, end, inclusive }, Ty::Range(elem)) => {
                let (start, end, inclusive) = (*start, *end, *inclusive);
                let elem = (**elem).clone();
                let c = self.g.c_ty(&elem);
                let s = match start {
                    Some(s) => self.expr(s),
                    None => Expr::raw("0"),
                };
                let s = self.temp_of(&elem, s);
                let Some(e) = end else {
                    self.unsupported("a `parallel for` over a range with no end");
                    return;
                };
                let e = self.expr(e);
                let e = self.temp_of(&elem, e);
                let (st, et) = (s.text(), e.text());
                held.push((st.clone(), c.clone()));
                held.push((et.clone(), c.clone()));
                // Apart in unsigned arithmetic of 64 bits: the subtraction in the element's own
                // type overflows on a range spanning it, which C leaves undefined (T-0402).
                let apart = format!("((uint64_t){et} - (uint64_t){st})");
                let count = if inclusive {
                    format!("({et} >= {st} ? dz_passes_inclusive({apart}) : 0)")
                } else {
                    format!("({et} > {st} ? (size_t){apart} : 0)")
                };
                let item = Expr::raw(format!("({c})({st} + {k})"));
                (Expr::raw(count), Head::Index(Pass { item, ty: elem, owned: false, moved: false }))
            }
            (_, Ty::Range(elem)) => {
                let elem = (**elem).clone();
                let c = self.g.c_ty(&elem);
                let v = self.expr(subject);
                let v = if behind { v.deref() } else { v };
                let rc = self.g.c_ty(&looked);
                let r = self.temp_of(&looked, v).text();
                held.push((r.clone(), rc));
                let count = range_passes(&r);
                let item = Expr::raw(format!("({c})({r}.start + {k})"));
                (Expr::raw(count), Head::Index(Pass { item, ty: elem, owned: false, moved: false }))
            }
            (_, Ty::Slice { elem, .. } | Ty::ConstSlice(elem) | Ty::Array { elem, .. }) => {
                let elem = (**elem).clone();
                let is_array = matches!(looked, Ty::Array { .. });
                let s = self.expr(subject);
                let s = match (behind, is_array) {
                    (true, true) => s.deref(),
                    (true, false) => self.viewed(s, &subject_ty),
                    _ => s,
                };
                let ec = self.g.c_ty(&elem);
                let (data, len) = match &looked {
                    Ty::Array { len, .. } => {
                        let s = if is_lvalue(&s) { s } else { self.temp_of(&looked, s) };
                        (s.field("v"), format!("{len}"))
                    }
                    _ => {
                        let s = if s.is_simple() { s } else { self.temp_of(&looked, s) };
                        let len = s.clone().field("len").text();
                        (s.field("ptr"), len)
                    }
                };
                let base = self.fresh("base");
                self.push(Stmt::Decl {
                    ty: format!("{ec}*"),
                    name: base.clone(),
                    init: Some(Expr::Cast(format!("{ec}*"), Box::new(data))),
                });
                held.push((base.clone(), format!("{ec}*")));
                let n = self.fresh("n");
                self.push(Stmt::Decl {
                    ty: "size_t".into(),
                    name: n.clone(),
                    init: Some(Expr::raw(len)),
                });
                let item = Expr::Index(Box::new(Expr::raw(base)), Box::new(Expr::raw(k)));
                // A consuming loop's pass owns its element and drops it on its own thread. The
                // array was moved out of its place, which is left empty, and no pass can stop
                // early (DZ0431), so every element is taken and none is left to drop: the
                // slot needs no reset, as a `for` that may `break` does.
                let consuming = shape == hir::ForShape::Consuming;
                let pass = Pass { item, ty: elem, owned: consuming, moved: false };
                (Expr::raw(n), Head::Index(pass))
            }
            (_, Ty::Named { .. }) => {
                let iterated = looked.clone();
                let walk = self.g.iterate_fns(&iterated);
                let split = self.g.parallel_iterate_fns(&iterated);
                let (Some((valid, get, advance, by)), Some((passes, cut, part_ty))) = (walk, split)
                else {
                    self.unsupported(format!(
                        "a `parallel for` over {}, which is not a `ParallelIterate`",
                        self.g.mangle(&iterated)
                    ));
                    return;
                };
                let Some(item_ty) = self.g.requested_body(&get).map(|b| b.ret.clone()) else {
                    self.unsupported(format!("a `parallel for` over {}", self.g.mangle(&iterated)));
                    return;
                };
                let v = self.expr(subject);
                let v = if matches!(subject_ty, Ty::Ref { .. }) { v.deref() } else { v };
                let c = self.g.c_ty(&iterated);
                let it = self.fresh("it");
                self.push(Stmt::Decl { ty: c.clone(), name: it.clone(), init: Some(v) });
                held.push((it.clone(), c.clone()));
                let glue = self.g.drop_glue(&iterated);
                if let Some(glue) = glue.filter(|_| !matches!(subject_ty, Ty::Ref { .. })) {
                    let at = Expr::raw(it.clone()).addr();
                    self.scopes.last_mut().unwrap().drops.push((at, glue));
                }
                let whole = self.g.as_implementer(Expr::raw(&it).addr(), &iterated, &part_ty);
                let count = Expr::call(passes, vec![whole.clone()]);
                // Each part is an iterator of its own, dropped where it is walked (T-0992).
                let glue = self.g.drop_glue(&part_ty);
                let part = Expr::raw("dz_part").addr();
                let walked = self.g.as_implementer(part, &part_ty, &by);
                let it_c = self.g.c_ty(&part_ty);
                let cut = Expr::call(cut, vec![whole, Expr::raw("dz_lo"), Expr::raw("dz_hi")]);
                (count, Head::Part { it_c, cut, walked, valid, get, advance, item_ty, glue })
            }
            (_, t) => {
                let t = format!("{t:?}");
                self.unsupported(format!(
                    "a `parallel for` over {}",
                    t.split(['{', '(']).next().unwrap_or("").trim()
                ));
                return;
            }
        };
        self.keep_subject_temps();

        // The locals the body names that are declared outside it: what the context points at.
        let span = self.body.block(body).span;
        let inside = |s: dz_span::Span| s.start >= span.start && s.end <= span.end && s.end > 0;
        let mut captured: Vec<LocalId> = Vec::new();
        for e in &self.body.exprs {
            if let ExprKind::Local(l) = e.kind {
                if Some(l) == self.self_ptr {
                    // A destructor's `self`, a pointer already: copied in as one.
                    if inside(e.span) && !held.iter().any(|(n, _)| n == "self") {
                        let c = self.g.c_ty(&self.body.local(l).ty);
                        held.insert(0, ("self".to_owned(), format!("{c}*")));
                    }
                } else if inside(e.span)
                    && !inside(self.body.local(l).span)
                    && !bindings.contains(&Some(l))
                    && !captured.contains(&l)
                {
                    captured.push(l);
                }
            }
        }
        // Each one's C variable: its name, and the type it is declared with.
        let mut slots: Vec<(String, String)> = Vec::new();
        for &l in &captured {
            let c = self.g.c_ty(&self.body.local(l).ty);
            slots.push((self.names[l.index()].clone(), c));
        }
        slots.extend(held.iter().cloned());
        let fname = format!("{}__pass{}", self.fn_c_name, self.lifted_count);
        self.lifted_count += 1;
        let ctx = self.fresh("cap");
        // A local that is a pointer's target already (`*dz_out`, or one a pass around this one
        // took) is passed as that pointer.
        let addrs: Vec<String> = slots
            .iter()
            .map(|(n, _)| match n.strip_prefix(DEREF) {
                Some(p) => format!("(void*){p}"),
                None => format!("(void*)&{n}"),
            })
            .collect();
        let init = if addrs.is_empty() { "0".to_owned() } else { addrs.join(", ") };
        self.push(Stmt::Decl {
            ty: "void*".into(),
            name: format!("{ctx}[{}]", slots.len().max(1)),
            init: Some(Expr::raw(format!("{{ {init} }}"))),
        });

        // The pass function: the outer function's names for what it reaches point into the
        // context, and it has scopes and statements of its own.
        // Each is read as `*dz_cN`, a pointer the pass function declares, so it is a place
        // as the local was: a method can borrow it, an assignment write it.
        let saved_names = self.names.clone();
        for (i, &l) in captured.iter().enumerate() {
            self.names[l.index()] = format!("{DEREF}dz_c{i}");
        }
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_drops = std::mem::take(&mut self.stmt_drops);
        let saved_mark = self.stmt_mark;
        self.stmt_mark = 0;
        let saved_depth = (self.stmt_out_depth, self.stmt_scope_depth);
        let saved_switches = std::mem::replace(&mut self.c_switches, 0);
        let saved_trace = std::mem::replace(&mut self.trace, false);
        // What a closure made in the pass keeps (`closure`) is the pass function's own.
        let saved_envs = std::mem::take(&mut self.envs);
        let n_captured = captured.len();
        let stmts = self.nested(|l| {
            l.stmt_out_depth = l.out.len();
            l.stmt_scope_depth = 0;
            l.push(Stmt::Decl {
                ty: "void**".into(),
                name: "dz_cap".into(),
                init: Some(Expr::raw("(void**)dz_context")),
            });
            l.push(Stmt::Expr(Expr::raw("(void)dz_cap")));
            for (i, (_, c)) in slots.iter().take(n_captured).enumerate() {
                l.push(Stmt::Decl {
                    ty: format!("{c}*"),
                    name: format!("dz_c{i}"),
                    init: Some(Expr::raw(format!("({c}*)dz_cap[{i}]"))),
                });
            }
            // What the subject left, read once: a range's bounds, an array's elements, the
            // iterator the parts are cut from.
            for (i, (name, c)) in held.iter().enumerate() {
                let j = n_captured + i;
                l.push(Stmt::Decl {
                    ty: c.clone(),
                    name: name.clone(),
                    init: Some(Expr::raw(format!("*({c}*)dz_cap[{j}]"))),
                });
            }
            let info = l.new_loop(label);
            let count = (shape == hir::ForShape::Indexed).then(|| l.fresh("count"));
            if let Some(n) = &count {
                // A pass count starts where the part does: the passes are cut in order.
                l.push(Stmt::Decl {
                    ty: "size_t".into(),
                    name: n.clone(),
                    init: Some(Expr::raw("dz_lo")),
                });
            }
            let (init, cond, step, pass) = match &head {
                Head::Index(pass) => (
                    Stmt::Decl {
                        ty: "size_t".into(),
                        name: k.into(),
                        init: Some(Expr::raw("dz_lo")),
                    },
                    Expr::raw(format!("{k} < dz_hi")),
                    Expr::raw(format!("{k}++")),
                    Pass {
                        item: pass.item.clone(),
                        ty: pass.ty.clone(),
                        owned: pass.owned,
                        moved: pass.moved,
                    },
                ),
                Head::Part { it_c, cut, walked: p, valid, get, advance, item_ty, glue } => {
                    let owned = !matches!(item_ty, Ty::Ref { .. });
                    let made = Stmt::Decl {
                        ty: it_c.clone(),
                        name: "dz_part".into(),
                        init: Some(cut.clone()),
                    };
                    let init = match glue {
                        Some(_) => {
                            l.push(made);
                            Stmt::Expr(Expr::raw("(void)0"))
                        }
                        None => made,
                    };
                    (
                        init,
                        Expr::call(valid.clone(), vec![p.clone()]),
                        Expr::call(advance.clone(), vec![p.clone()]),
                        Pass {
                            item: Expr::call(get.clone(), vec![p.clone()]),
                            ty: item_ty.clone(),
                            owned,
                            moved: false,
                        },
                    )
                }
            };
            let body_stmts = l.nested(|l| {
                l.open_scope(Some(info));
                l.open_scope(None);
                l.bind_pass(bindings, shape, pass, count.as_deref());
                l.block_into(body, Dest::None);
                l.end_scope();
                let scope = l.scopes.pop().unwrap();
                l.out_loop_labels = Some(scope.lp.unwrap());
            });
            let info = l.out_loop_labels.take().unwrap();
            l.push(Stmt::For {
                init: Box::new(init),
                cond,
                step,
                body: body_stmts,
                brk: info.brk_used.then_some(info.brk),
                cont: info.cont_used.then_some(info.cont),
            });
            if let Head::Part { glue: Some(glue), .. } = &head {
                let part = Expr::raw("dz_part").addr();
                l.push(Stmt::Expr(Expr::call(glue.clone(), vec![part])));
            }
        });
        self.names = saved_names;
        self.scopes = saved_scopes;
        self.stmt_drops = saved_drops;
        self.stmt_mark = saved_mark;
        (self.stmt_out_depth, self.stmt_scope_depth) = saved_depth;
        self.c_switches = saved_switches;
        self.trace = saved_trace;

        let mut stmts = stmts;
        stmts.splice(0..0, std::mem::replace(&mut self.envs, saved_envs));
        self.at_the_head(&mut stmts);
        // A pass reads what the subject left only as far as it needs: not a range's end.
        let (text, _) = print_marked(&mut stmts, &[], &self.unread());
        let mut def =
            format!("static void {fname}(void* dz_context, size_t dz_lo, size_t dz_hi) {{\n");
        def.push_str(&text);
        def.push_str("}\n\n");
        self.lift_text(&def);
        let (run, last) = match threads {
            Threads::AtMost(n) => ("dz_parallel_range", vec![self.parallel_at_most(n)]),
            Threads::OneOf(part, of) => ("dz_parallel_one", vec![self.expr(part), self.expr(of)]),
        };
        let args = [count, Expr::raw(fname), Expr::raw(ctx)].into_iter().chain(last).collect();
        self.push(Stmt::Expr(Expr::call(run, args)));
    }

    /// `parallel { … }` (spec §22.3, D-0118). Every argument of every call is evaluated
    /// here, in order, into the call's argument struct; then each call is a job, a thunk in
    /// `dz_glue.c` that makes the call from its struct, and the runtime runs the first on
    /// this thread and the others on its workers, returning once all have. What the
    /// arguments made is dropped after that, as the statement ends.
    ///
    /// A call with a result writes it, by value, into the local `results` names, declared
    /// here and dropped with this scope unless the `let` after the block moves it out
    /// (T-0267). A body in an out form is called through its by-value wrapper, so a fallible
    /// call's local holds its whole result, and the `or` that reads it there sees no call.
    pub(super) fn parallel(
        &mut self,
        calls: &[ExprId],
        results: &[Option<LocalId>],
        at_most: Option<LocalId>,
    ) {
        let mut jobs = Vec::new();
        for (i, &c) in calls.iter().enumerate() {
            if !matches!(self.body.expr(c).kind, ExprKind::Call { .. }) {
                continue;
            }
            // Through a function value, a system of §22.12's list (T-0546).
            if let ExprKind::Call { callee: hir::Callee::Value(f), args } = &self.body.expr(c).kind
            {
                let (f, args) = (*f, args.clone());
                let result = results.get(i).copied().flatten();
                if let Some(job) = self.parallel_value_job(c, f, &args, result) {
                    jobs.push(job);
                }
                continue;
            }
            self.want_arg_tys = true;
            self.call_arg_tys = None;
            let call = self.expr(c);
            self.want_arg_tys = false;
            let tys = self.call_arg_tys.take();
            let (f, vals, mut tys) = match (call, tys) {
                (Expr::Call(f, vals), Some(tys))
                    if tys.len() == vals.len() || tys.len() + 1 == vals.len() =>
                {
                    (f, vals, tys)
                }
                _ => {
                    self.at = self.body.expr(c).span;
                    self.unsupported("a call in a `parallel` block other than of a function");
                    continue;
                }
            };
            // The result placement a function that takes one is passed last: the heap,
            // since what a call in `parallel` makes is built on another thread (§22.6).
            if tys.len() < vals.len() {
                let placement = self.g.allocator_ptr();
                tys.push(self.g.c_ty(&placement));
            }
            let result = results.get(i).copied().flatten().map(|r| self.parallel_result(r));
            // Named after the function it is in, not numbered across the program, so that a
            // module's C does not depend on what was lowered before it (T-0348).
            let job = format!("{}__job{}", self.fn_c_name, self.lifted_count);
            self.lifted_count += 1;
            let mut fields: String =
                tys.iter().enumerate().map(|(i, t)| format!(" {t} a{i};")).collect();
            if let Some((c, _)) = &result {
                let _ = write!(fields, " {c}* out;");
            }
            let fields = if fields.is_empty() { " char unused;".to_owned() } else { fields };
            let passed: Vec<String> = (0..tys.len()).map(|i| format!("c->a{i}")).collect();
            // A type like any other, defined in each file that names it, after the types its
            // fields hold by value; what it points to need not be complete.
            let entry = self.g.types.entry(&job);
            entry.def = format!("typedef struct {job} {{{fields} }} {job};\n");
            entry.holds = tys.iter().map(|t| t.trim_end_matches('*').trim().to_owned()).collect();
            let called = format!("{f}({})", passed.join(", "));
            let called = match &result {
                Some((c, _)) => self.g.put_text(c, "*c->out", &called),
                None => called,
            };
            let _ = writeln!(self.g.helper_protos, "static void {job}_run(void* context);");
            let _ = write!(
                self.g.helper_defs,
                "static void {job}_run(void* context) {{\n    {job}* c = ({job}*)context;\n    (void)c;\n    {called};\n}}\n\n"
            );
            let ctx = self.fresh("job");
            self.push(Stmt::Decl { ty: job.clone(), name: ctx.clone(), init: None });
            for (i, v) in vals.into_iter().enumerate() {
                let place = Expr::raw(format!("{ctx}.a{i}"));
                let s = self.g.put(&tys[i], place, v);
                self.push(s);
            }
            if let Some((_, name)) = result {
                let place = Expr::raw(format!("{ctx}.out"));
                self.push(Stmt::Assign { place, op: "=", value: Expr::raw(name).addr() });
            }
            jobs.push(format!("{{{job}_run, &{ctx}}}"));
        }
        if jobs.is_empty() {
            return;
        }
        let all = self.fresh("jobs");
        let n = jobs.len();
        let list = Expr::raw(format!("{{{}}}", jobs.join(", ")));
        self.push(Stmt::Decl {
            ty: "dz_parallel_job".into(),
            name: format!("{all}[{n}]"),
            init: Some(list),
        });
        let at_most = self.parallel_at_most(at_most);
        let run = Expr::call(
            "dz_native_parallel_run",
            vec![Expr::raw(all), Expr::raw(n.to_string()), at_most],
        );
        self.push(Stmt::Expr(run));
    }

    /// The most threads a `parallel(n)` runs on, for the runtime: one where `n` is less, and 0,
    /// which is every worker there is, for a plain `parallel` (spec §22.3, D-0288).
    fn parallel_at_most(&mut self, n: Option<LocalId>) -> Expr {
        match n {
            Some(n) => {
                let n = &self.names[n.index()];
                Expr::raw(format!("({n} > 0 ? (uint64_t){n} : (uint64_t)1)"))
            }
            None => Expr::raw("0"),
        }
    }

    /// The local a `parallel` call's result is written to: declared here, and dropped with
    /// this scope unless the `let` after the block moves it out (T-0267). Its C type and name.
    fn parallel_result(&mut self, r: LocalId) -> (String, String) {
        let ty = self.body.local(r).ty.clone();
        let c = self.g.c_ty(&ty);
        let name = self.names[r.index()].clone();
        self.push(Stmt::Decl { ty: c.clone(), name: name.clone(), init: None });
        if let Some(glue) = self.g.drop_glue(&ty) {
            let place = Expr::raw(name.clone()).addr();
            self.scopes.last_mut().unwrap().drops.push((place, glue));
            self.parallel_results.push(r);
        }
        (c, name)
    }

    /// A `parallel` call through a function value (T-0546): the value is evaluated first, as
    /// a call's callee is, and goes into the job beside the arguments (§22.3); the job's
    /// thunk calls through it, and through a `view fn` with its captures, as `call` does.
    fn parallel_value_job(
        &mut self,
        call: ExprId,
        f: ExprId,
        args: &[ExprId],
        result: Option<LocalId>,
    ) -> Option<String> {
        let fty = self.ty(f).peeled().clone();
        let Ty::Fn { params, ret, view, .. } = &fty else {
            self.at = self.body.expr(call).span;
            self.unsupported("a call in a `parallel` block through a value that is not a function");
            return None;
        };
        if params.len() != args.len() {
            self.at = self.body.expr(call).span;
            self.unsupported(
                "a `parallel` call through a function value with a variadic parameter",
            );
            return None;
        }
        let fv = self.expr(f);
        let given = self.args_in_order(args);
        let mut vals = vec![fv];
        let mut tys = vec![self.g.c_ty(&fty)];
        for ((v, a), p) in given.into_iter().zip(args).zip(params.iter()) {
            let at = self.ty(*a).clone();
            vals.push(self.coerce(v, &at, p));
            tys.push(self.g.c_ty(p));
        }
        if self.g.passes_result(ret) {
            vals.push(self.call_placement(call));
            let placement = self.g.allocator_ptr();
            tys.push(self.g.c_ty(&placement));
        }
        let result = result.map(|r| self.parallel_result(r));
        let job = format!("{}__job{}", self.fn_c_name, self.lifted_count);
        self.lifted_count += 1;
        let mut fields: String =
            tys.iter().enumerate().map(|(i, t)| format!(" {t} a{i};")).collect();
        if let Some((c, _)) = &result {
            let _ = write!(fields, " {c}* out;");
        }
        let passed: Vec<Expr> = (1..tys.len()).map(|i| Expr::raw(format!("c->a{i}"))).collect();
        let through = Expr::raw("c->a0");
        let called = if *view {
            self.call_view_fn(through, params, ret, passed)
        } else {
            Expr::CallPtr(Box::new(through), passed)
        };
        let entry = self.g.types.entry(&job);
        entry.def = format!("typedef struct {job} {{{fields} }} {job};\n");
        entry.holds = tys.iter().map(|t| t.trim_end_matches('*').trim().to_owned()).collect();
        let called = match &result {
            Some((c, _)) => self.g.put_text(c, "*c->out", &called.text()),
            None => called.text(),
        };
        let _ = writeln!(self.g.helper_protos, "static void {job}_run(void* context);");
        let _ = write!(
            self.g.helper_defs,
            "static void {job}_run(void* context) {{\n    {job}* c = ({job}*)context;\n    {called};\n}}\n\n"
        );
        let ctx = self.fresh("job");
        self.push(Stmt::Decl { ty: job.clone(), name: ctx.clone(), init: None });
        for (i, v) in vals.into_iter().enumerate() {
            let place = Expr::raw(format!("{ctx}.a{i}"));
            let s = self.g.put(&tys[i], place, v);
            self.push(s);
        }
        if let Some((_, name)) = result {
            let place = Expr::raw(format!("{ctx}.out"));
            self.push(Stmt::Assign { place, op: "=", value: Expr::raw(name).addr() });
        }
        Some(format!("{{{job}_run, &{ctx}}}"))
    }
}

/// How many passes a loop over the range `r` has, a C name.
pub(super) fn range_passes(r: &str) -> String {
    format!(
        "({r}.end > {r}.start || ({r}.inclusive && {r}.end == {r}.start) ? ({r}.inclusive ? dz_passes_inclusive((uint64_t){r}.end - (uint64_t){r}.start) : (size_t)((uint64_t){r}.end - (uint64_t){r}.start)) : 0)"
    )
}
