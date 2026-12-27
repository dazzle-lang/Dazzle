//! `for` over a range, a list or an iterator (spec §10).

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    pub(super) fn for_loop(
        &mut self,
        bindings: &[Option<LocalId>],
        subject: ExprId,
        body: BlockId,
        shape: hir::ForShape,
        id: Option<u32>,
    ) {
        let subject_ty = self.ty(subject).clone();
        let info = self.new_loop(id);

        // `for i in a..b` counts, with nothing built.
        if let (Ty::Range(elem), ExprKind::Range { start, end, inclusive }, hir::ForShape::Single) =
            (subject_ty.peeled_refs(), &self.body.expr(subject).kind, shape)
        {
            let elem = (**elem).clone();
            let (start, end, inclusive) = (*start, *end, *inclusive);
            let c = self.g.c_ty(&elem);
            let start = match start {
                Some(s) => self.expr(s),
                None => Expr::raw("0"),
            };
            let start = self.temp_of(&elem, start);
            // `for i in a..` counts up until the body leaves (spec §10.4): no condition, and
            // a step that panics at `MAX` (T-0051).
            let end = end.map(|e| {
                let e = self.expr(e);
                self.temp_of(&elem, e)
            });
            let at = self.body.expr(subject).span;
            let var = match bindings.first().copied().flatten() {
                Some(l) => self.names[l.index()].clone(),
                None => self.fresh("i"),
            };
            self.keep_subject_temps();
            let stmts = self.nested(|l| {
                l.open_scope(Some(info));
                l.block_into(body, Dest::None);
                let scope = l.scopes.pop().unwrap();
                l.out_loop_labels = Some(scope.lp.unwrap());
            });
            let info = self.out_loop_labels.take().unwrap();
            let (cond, step) = match end {
                Some(end) if inclusive => {
                    // `a..=MAX` (spec §10.4): stepping past the end would wrap, or overflow a
                    // signed type, so the step is taken only below the end and the last pass
                    // clears a flag instead (T-0387).
                    let go = self.fresh("go");
                    self.push(Stmt::Decl {
                        ty: "bool".into(),
                        name: go.clone(),
                        init: Some(Expr::raw("true")),
                    });
                    let e = end.text();
                    (
                        Expr::raw(format!("{go} && {var} <= {e}")),
                        Expr::raw(format!("{var} < {e} ? (void){var}++ : (void)({go} = false)")),
                    )
                }
                Some(end) => {
                    (Expr::binary("<", Expr::raw(var.clone()), end), Expr::raw(format!("{var}++")))
                }
                // There is no number after `MAX` to count to, so stepping past it panics
                // rather than wrapping to `MIN` or `0` (spec §10.4, the user's call of
                // 2026-12-07); below it, `i++` cannot overflow.
                None => {
                    let Ty::Int(int) = elem.peeled() else {
                        unreachable!("a range counts an integer type (spec §10.4)")
                    };
                    let max = crate::types::int_max(*int);
                    let loc = self.location(at).addr().text();
                    (
                        Expr::raw("true"),
                        Expr::raw(format!(
                            "{var} < {max} ? (void){var}++ : dz_panic_at(\"a range with no end \
                             counted past its type's largest value\", {loc})"
                        )),
                    )
                }
            };
            self.push(Stmt::For {
                init: Box::new(Stmt::Decl { ty: c, name: var.clone(), init: Some(start) }),
                cond,
                step,
                body: stmts,
                brk: info.brk_used.then_some(info.brk),
                cont: info.cont_used.then_some(info.cont),
            });
            return;
        }

        // Anything else is a loop head and the element each pass reaches; the bindings then
        // take it as the shape says (spec §10.4).
        let consuming = shape == hir::ForShape::Consuming;
        // Through a pointer as through a reference: `for x in xs` of an `^[4]i32`.
        let looked = match &subject_ty {
            Ty::Ptr { inner, .. } => inner.peeled_refs().clone(),
            t => t.peeled_refs().clone(),
        };
        let behind = matches!(subject_ty, Ty::Ref { .. } | Ty::Ptr { .. });
        // How many elements the passes have taken, of an array whose drop must know.
        let mut taken: Option<String> = None;
        let (init, cond, step, pass) = match &looked {
            Ty::Range(elem) => {
                // A range held in a variable, or counted with `indexed()`: its end is read on
                // every pass, from a copy where the body may write the variable.
                let elem = (**elem).clone();
                let c = self.g.c_ty(&elem);
                let v = self.expr(subject);
                let v = if matches!(subject_ty, Ty::Ref { .. }) { v.deref() } else { v };
                let r = if v.is_simple()
                    && !self.given_another(subject, &Runs::block(self.body, body))
                {
                    v
                } else {
                    self.temp_of(subject_ty.peeled_refs(), v)
                };
                let r = r.text();
                let n = self.fresh("n");
                let pass =
                    Pass { item: Expr::raw(n.clone()), ty: elem, owned: false, moved: false };
                // Stepped only below the end, as a literal range is, so an inclusive one
                // ending at its type's `MAX` neither wraps nor overflows (T-0387).
                let go = self.fresh("go");
                self.push(Stmt::Decl {
                    ty: "bool".into(),
                    name: go.clone(),
                    init: Some(Expr::raw("true")),
                });
                (
                    Stmt::Decl {
                        ty: c,
                        name: n.clone(),
                        init: Some(Expr::raw(format!("{r}.start"))),
                    },
                    Expr::raw(format!("{go} && ({r}.inclusive ? {n} <= {r}.end : {n} < {r}.end)")),
                    Expr::raw(format!("{n} < {r}.end ? (void){n}++ : (void)({go} = false)")),
                    pass,
                )
            }
            // Of a packed struct: each element is copied out, and nothing refers to one (§15.2).
            Ty::Array { elem, len }
                if !behind
                    && storage::without_address(self.g.table, self.body, subject).is_some() =>
            {
                let (elem, len) = ((**elem).clone(), *len);
                let array = self.without_address(subject, true);
                let array = if self.header_has(subject) { array } else { array.field("v") };
                let idx = self.fresh("i");
                let at = Expr::Index(Box::new(array), Box::new(Expr::raw(idx.clone())));
                let item = Expr::Read(Box::new(at));
                (
                    Stmt::Decl {
                        ty: "size_t".into(),
                        name: idx.clone(),
                        init: Some(Expr::raw("0")),
                    },
                    Expr::binary("<", Expr::raw(idx.clone()), Expr::raw(format!("{len}"))),
                    Expr::raw(format!("{idx}++")),
                    Pass { item, ty: elem, owned: consuming, moved: consuming },
                )
            }
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) | Ty::Array { elem, .. } => {
                let elem = (**elem).clone();
                let is_array = matches!(looked, Ty::Array { .. });
                let s = self.expr(subject);
                // The subject is evaluated once (spec §10.4): what each pass reads again is a copy
                // where the body may write it: the slice, or the pointer an array is found
                // through. The array itself is looped over where it is (T-1395).
                let simple = s.is_simple();
                let again = simple && {
                    let runs = Runs::block(self.body, body);
                    match is_array && !behind {
                        true => !self.found_elsewhere(subject, &runs),
                        false => !self.given_another(subject, &runs),
                    }
                };
                let s = match (behind, is_array) {
                    (true, true) if simple && !again => self.temp_of(&subject_ty, s).deref(),
                    (true, true) => s.deref(),
                    (true, false) => self.viewed(s, &subject_ty),
                    _ => s,
                };
                let mut in_place = false;
                let s = if s.is_simple() && (again || is_array && behind) {
                    s
                } else if is_array && is_lvalue(&s) {
                    in_place = true;
                    // C reads what a `^T` points at as `const`.
                    let p = if self.through_read_only(subject) {
                        let ptr = Ty::Ptr { mutable: false, inner: looked.clone().into() };
                        self.temp_of(&ptr, s.addr())
                    } else {
                        self.pointer_temp(&looked, s)
                    };
                    p.deref()
                } else {
                    self.temp_of(&looked, s)
                };
                // A consuming loop is given the array, moved out of its place, and so drops
                // it: each pass takes its element, and the drop at the end of the scope around
                // the loop is of what a `break` or a `return` left (spec §10.4, §6.5; T-0440),
                // the elements past the last pass's. A program's own `drop` never runs on one
                // a pass took (§6.4, T-0952); `std`'s find nothing in it, so there the whole
                // array is dropped, in one call.
                // A loop by reference over an array that is no place's, `[a, b]` or a call's,
                // owns it as well: nothing else will drop it (T-0642).
                let made = is_array && !behind && !names_place(self.body, subject);
                if consuming && !in_place && !self.g.drop_is_std_only(&elem) {
                    if let (Some(glue), Ty::Array { len, .. }) = (self.g.drop_glue(&elem), &looked)
                    {
                        let from = self.fresh("taken");
                        self.push(Stmt::Decl {
                            ty: "size_t".into(),
                            name: from.clone(),
                            init: Some(Expr::raw("0")),
                        });
                        let k = self.fresh("i");
                        let left = Expr::Index(
                            Box::new(s.clone().field("v")),
                            Box::new(Expr::raw(k.clone())),
                        );
                        self.part_drops.push(vec![Stmt::For {
                            init: Box::new(Stmt::Decl {
                                ty: "size_t".into(),
                                name: k.clone(),
                                init: Some(Expr::raw(format!("{len}"))),
                            }),
                            // Last first, as a whole array's are.
                            cond: Expr::raw(format!("{k}-- > {from}")),
                            step: Expr::raw("(void)0"),
                            body: vec![Stmt::Expr(Expr::call(glue, vec![left.addr()]))],
                            brk: None,
                            cont: None,
                        }]);
                        let entry = format!("{PARTS}{}", self.part_drops.len() - 1);
                        let at = s.clone().addr();
                        self.scopes.last_mut().expect("a scope").drops.push((at, entry));
                        taken = Some(from);
                    }
                } else if (consuming || made) && !in_place {
                    if let Some(glue) = self.g.drop_glue(&looked) {
                        let at = s.clone().addr();
                        self.scopes.last_mut().expect("a scope").drops.push((at, glue));
                    }
                }
                let (data, len) = match &looked {
                    Ty::Array { len, .. } => (s.clone().field("v"), Expr::raw(format!("{len}"))),
                    _ => (s.clone().field("ptr"), s.clone().field("len")),
                };
                let idx = self.fresh("i");
                let at = Expr::Index(Box::new(data), Box::new(Expr::raw(idx.clone())));
                let pass = Pass { item: at, ty: elem, owned: consuming, moved: consuming };
                (
                    Stmt::Decl {
                        ty: "size_t".into(),
                        name: idx.clone(),
                        init: Some(Expr::raw("0")),
                    },
                    Expr::binary("<", Expr::raw(idx.clone()), len),
                    Expr::raw(format!("{idx}++")),
                    pass,
                )
            }
            Ty::Named { .. } => {
                // An `Iterate`: the loop's own copy of the iterator, since `advance` changes
                // it (spec §10.4).
                let iterated = subject_ty.peeled_refs().clone();
                let Some((valid, get, advance, by)) = self.g.iterate_fns(&iterated) else {
                    self.unsupported(format!(
                        "a `for` over a type that is not an iterator ({})",
                        self.g.mangle(&iterated)
                    ));
                    return;
                };
                let Some(item_ty) = self.g.requested_body(&get).map(|b| b.ret.clone()) else {
                    self.unsupported(format!("a `for` over {}", self.g.mangle(&iterated)));
                    return;
                };
                let s = self.expr(subject);
                let s = if matches!(subject_ty, Ty::Ref { .. }) { s.deref() } else { s };
                let c = self.g.c_ty(&iterated);
                let it = self.fresh("it");
                let it_ptr = Expr::raw(it.clone()).addr();
                // What `get` hands out by value is the pass's own.
                let owned = !matches!(item_ty, Ty::Ref { .. });
                let walked = self.g.as_implementer(it_ptr.clone(), &iterated, &by);
                let item = Expr::call(get, vec![walked.clone()]);
                let pass = Pass { item, ty: item_ty, owned, moved: false };
                let made = Stmt::Decl { ty: c, name: it, init: Some(s) };
                // The loop took it, and drops it once over, however the loop is left (T-0992).
                let glue = self.g.drop_glue(&iterated);
                let init = match glue.filter(|_| !matches!(subject_ty, Ty::Ref { .. })) {
                    Some(glue) => {
                        self.push(made);
                        self.scopes.last_mut().unwrap().drops.push((it_ptr.clone(), glue));
                        Stmt::Expr(Expr::raw("(void)0"))
                    }
                    None => made,
                };
                let valid = Expr::call(valid, vec![walked.clone()]);
                (init, valid, Expr::call(advance, vec![walked]), pass)
            }
            t => {
                let t = format!("{t:?}");
                self.unsupported(format!(
                    "a `for` over {}",
                    t.split(['{', '(']).next().unwrap_or("").trim()
                ));
                return;
            }
        };

        let count = (shape == hir::ForShape::Indexed).then(|| self.fresh("count"));
        if let Some(n) = &count {
            self.push(Stmt::Decl {
                ty: "size_t".into(),
                name: n.clone(),
                init: Some(Expr::raw("0")),
            });
        }
        self.keep_subject_temps();
        let stmts = self.nested(|l| {
            l.open_scope(Some(info));
            // A pass's bindings are a scope inside the loop's, so a `break` or `continue`
            // drops them as it drops the body's locals.
            l.open_scope(None);
            if let Some(n) = taken {
                l.push(Stmt::Expr(Expr::raw(format!("{n}++"))));
            }
            l.bind_pass(bindings, shape, pass, count.as_deref());
            l.block_into(body, Dest::None);
            l.end_scope();
            let scope = l.scopes.pop().unwrap();
            l.out_loop_labels = Some(scope.lp.unwrap());
        });
        let info = self.out_loop_labels.take().unwrap();
        self.push(Stmt::For {
            init: Box::new(init),
            cond,
            step,
            body: stmts,
            brk: info.brk_used.then_some(info.brk),
            cont: info.cont_used.then_some(info.cont),
        });
    }

    /// The top of a pass: the count `indexed()` keeps, taken first so a `continue` cannot
    /// skip it, then the element bound as the loop's shape says, a tuple taken apart into one
    /// binding per part (spec §10.4).
    pub(super) fn bind_pass(
        &mut self,
        bindings: &[Option<LocalId>],
        shape: hir::ForShape,
        pass: Pass,
        count: Option<&str>,
    ) {
        let elements = match (shape, count) {
            (hir::ForShape::Indexed, Some(n)) => {
                let next = Expr::raw(format!("{n}++"));
                match bindings.first().copied().flatten() {
                    Some(b) => {
                        let name = self.names[b.index()].clone();
                        self.push(Stmt::Decl { ty: "size_t".into(), name, init: Some(next) });
                    }
                    None => self.push(Stmt::Expr(next)),
                }
                &bindings[1.min(bindings.len())..]
            }
            _ => bindings,
        };
        // Several names take a tuple apart, a consuming loop's too (T-0944).
        let apart = shape == hir::ForShape::Tuple
            || (shape == hir::ForShape::Consuming && bindings.len() > 1);
        if !apart {
            match elements.first().copied().flatten() {
                Some(b) => self.bind_element(b, pass),
                None => self.discard_element(pass),
            }
            return;
        }
        let (parts, through) = match &pass.ty {
            Ty::Tuple(ts) => (ts.clone(), false),
            Ty::Ref { inner, .. } => match &**inner {
                Ty::Tuple(ts) => (ts.clone(), true),
                _ => (Vec::new(), true),
            },
            _ => (Vec::new(), false),
        };
        // The tuple is held once; a part of one the pass owns is the pass's too.
        let held = if is_lvalue(&pass.item) {
            pass.item
        } else {
            let c = self.g.c_ty(&pass.ty);
            let t = self.fresh("t");
            self.push(Stmt::Decl { ty: c, name: t.clone(), init: Some(pass.item) });
            Expr::raw(t)
        };
        for (i, part_ty) in parts.into_iter().enumerate() {
            let item = if through {
                held.clone().arrow(format!("v{i}"))
            } else {
                held.clone().field(format!("v{i}"))
            };
            let part = Pass {
                item,
                ty: part_ty,
                owned: pass.owned && !through,
                moved: pass.moved && !through,
            };
            match elements.get(i).copied().flatten() {
                Some(b) => self.bind_element(b, part),
                None => self.discard_element(part),
            }
        }
    }

    /// One binding of a pass. Its type says how it holds the element: a `&T` or `&mut T`
    /// points at it, anything else is a copy, or, when the pass owns the element, takes it.
    fn bind_element(&mut self, b: LocalId, pass: Pass) {
        let bt = self.body.local(b).ty.clone();
        let c = self.g.c_ty(&bt);
        let name = self.names[b.index()].clone();
        let by_ref = matches!(bt, Ty::Ref { .. });
        let lent = matches!(pass.ty, Ty::Ref { .. });
        let init = match self.pointers(&bt).cmp(&self.pointers(&pass.ty)) {
            std::cmp::Ordering::Greater => pass.item.clone().addr(),
            std::cmp::Ordering::Less => pass.item.clone().deref(),
            std::cmp::Ordering::Equal => pass.item.clone(),
        };
        self.push(Stmt::Decl { ty: c.clone(), name: name.clone(), init: Some(init) });
        if by_ref || lent || !pass.owned {
            return;
        }
        let Some(glue) = self.g.drop_glue(&bt) else { return };
        if pass.moved && is_lvalue(&pass.item) {
            self.reset(pass.item.clone(), &bt, &c);
        }
        self.drop_local(b, Expr::raw(name).addr(), glue);
    }

    /// How many pointers C holds a `t` as: one for a `&T`, two for a `&mut &T`, which names
    /// the slot a `&T` is in (T-0916). A reference to a view or a trait object is that value
    /// in C, not a pointer to it.
    pub(super) fn pointers(&self, t: &Ty) -> usize {
        match t {
            Ty::Ref { .. } if self.g.trait_object(t).is_some() => 0,
            _ if lends_view(t) => 0,
            Ty::Ref { inner, .. } if self.g.ref_to_ref(t) => self.pointers(inner),
            Ty::Ref { inner, .. } => 1 + self.pointers(inner),
            _ => 0,
        }
    }

    /// An element no binding takes: `get` still runs, and what it hands out by value is
    /// dropped at once.
    fn discard_element(&mut self, pass: Pass) {
        if is_lvalue(&pass.item) && !pass.owned {
            return;
        }
        match (pass.owned, self.g.drop_glue(&pass.ty)) {
            // An array's, where it stands: the loop owns it, and no longer drops it.
            (true, Some(glue)) if pass.moved && is_lvalue(&pass.item) => {
                let c = self.g.c_ty(&pass.ty);
                self.push(Stmt::Expr(Expr::call(glue, vec![pass.item.clone().addr()])));
                self.reset(pass.item, &pass.ty, &c);
            }
            (true, Some(glue)) => {
                let t = self.temp_of(&pass.ty, pass.item);
                self.push(Stmt::Expr(Expr::call(glue, vec![t.addr()])));
            }
            // Cast to `void`: a range's item is a pure expression, `(int32_t)(st + k)`, which
            // compilers warn is a statement with no effect (invariant 7).
            _ if !is_lvalue(&pass.item) => self.push(Stmt::Expr(Expr::cast("void", pass.item))),
            _ => {}
        }
    }

    /// Moves the temporaries a loop's subject made into the scope around the loop, so they
    /// live until it ends rather than until its first statement.
    pub(super) fn keep_subject_temps(&mut self) {
        let temps = self.stmt_drops.split_off(self.stmt_mark.min(self.stmt_drops.len()));
        self.scopes.last_mut().expect("the loop's scope").drops.extend(temps);
    }
}
