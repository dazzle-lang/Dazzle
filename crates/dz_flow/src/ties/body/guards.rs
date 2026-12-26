//! What a view struct with a `drop` lends ends with it (spec §6.7, D-0226).
//!
//! A `view struct` with no `drop` is only what it views, so what is got from it outlives it. One
//! with a `drop` gives something back when it ends, the lock of a texture's memory say, and what
//! was got from it may be used no more, although the memory it points into is still there. So a
//! value got from one carries, beside where it points, the view struct it was got from: an
//! [`Origin`] that is a `lender`, at that struct's place. It goes wherever the value's views go,
//! and ends when the struct is dropped, moved or written over.

use super::*;

/// The type parameters whose values a function takes by value and hands on what it got from,
/// `fn last<view T: Iterate>(it: T) -> T::Item in it@*`. Its `in` says the result outlives `it`,
/// which nothing got from a view struct with a `drop` does: so none is given for `T`, and the body
/// may take it that none was. One whose result holds the `T` itself may give it back.
pub(super) fn handed_on(sig: &FnSig) -> Vec<u32> {
    let taken = sig.params.iter().filter(|p| sig.ret_ties.iter().any(|t| t.root.name == p.name));
    taken
        .filter_map(|p| match &p.ty {
            Ty::Param(t) if t.view && !holds(&sig.ret, t.id) => Some(t.id),
            _ => None,
        })
        .collect()
}

/// Whether `ty` is the type parameter `id` or holds one, as a `T::Item` does not.
fn holds(ty: &Ty, id: u32) -> bool {
    let h = |t: &Ty| holds(t, id);
    match ty {
        Ty::Assoc(_) => false,
        Ty::Optional(t) | Ty::Fallible(t) => h(t),
        Ty::Tuple(parts) => parts.iter().any(h),
        Ty::Named { args, .. } => args.iter().any(h),
        t => t.mentions_param(id),
    }
}

/// [`handed_on`], as what `map` gives each.
pub(super) fn handed_as(sig: &FnSig, map: &HashMap<u32, Ty>) -> Vec<Ty> {
    handed_on(sig).iter().filter_map(|id| map.get(id).cloned()).collect()
}

/// [`handed_as`] of an implementation's method, whose own type parameters the call gives.
pub(super) fn handed_with(sig: &FnSig, imp: &HashMap<u32, Ty>, own: &[Ty]) -> Vec<Ty> {
    let own = sig.generics.iter().map(|p| p.param.id).zip(own.iter().cloned());
    handed_as(sig, &imp.iter().map(|(k, v)| (*k, v.clone())).chain(own).collect())
}

/// [`handed_on`] of the function `body` is.
pub(super) fn handed_on_by(body: &Body, table: &TypeTable) -> Vec<u32> {
    let sig = match &body.owner {
        BodyOwner::Fn(sym) => match table.get(*sym) {
            Some(ItemSig::Fn(sig)) => Some(sig),
            _ => None,
        },
        BodyOwner::Method { owner, name } | BodyOwner::TraitDefaults { owner, name } => {
            table.methods_sig(*owner).and_then(|s| s.methods.get(name))
        }
        BodyOwner::ImplMethod { imp, name } => table.impls()[*imp as usize].methods.get(name),
        _ => None,
    };
    sig.map(handed_on).unwrap_or_default()
}

/// [`handed_as`] of a function named as a value, `let f: fn(Lock) -> &u8 = last`.
pub(super) fn handed_by_item(item: &hir::ExprKind, table: &TypeTable) -> Vec<Ty> {
    let generics = |sig: &FnSig, given: &[Ty]| -> Vec<(u32, Ty)> {
        sig.generics.iter().map(|p| p.param.id).zip(given.iter().cloned()).collect()
    };
    match item {
        hir::ExprKind::FnItem { sym, type_args } => match table.get(*sym) {
            Some(ItemSig::Fn(sig)) => {
                handed_as(sig, &generics(sig, type_args).into_iter().collect())
            }
            _ => Vec::new(),
        },
        hir::ExprKind::MethodItem { owner, owner_args, name, method_args } => {
            let Some(sig) = table.methods_sig(*owner).and_then(|s| s.methods.get(name)) else {
                return Vec::new();
            };
            let of_owner = table.type_params(*owner).iter().map(|p| p.param.id);
            let mut map: HashMap<u32, Ty> = of_owner.zip(owner_args.iter().cloned()).collect();
            map.extend(generics(sig, method_args));
            handed_as(sig, &map)
        }
        _ => Vec::new(),
    }
}

impl Value {
    /// The view structs with a `drop` this was got from, its parts' included.
    pub(super) fn lenders(&self) -> Vec<Origin> {
        let mut out: Vec<Origin> = Vec::new();
        for o in self.views.iter().filter(|o| o.lender) {
            out.push(o.clone());
        }
        for o in self.parts.iter().flat_map(Value::lenders) {
            if !out.contains(&o) {
                out.push(o);
            }
        }
        out
    }

    pub(super) fn has_lender(&self) -> bool {
        self.views.iter().any(|o| o.lender) || self.parts.iter().any(Value::has_lender)
    }

    /// Where the value and each part of a tuple point, without what they were got from: what an
    /// argument taken by value reaches (T-1343).
    pub(super) fn reaches(&self) -> Vec<Origin> {
        let mut out = self.pointed();
        for o in self.parts.iter().flat_map(Value::reaches) {
            if !out.contains(&o) {
                out.push(o);
            }
        }
        out
    }

    /// Where the value points, without what it was got from.
    pub(super) fn pointed(&self) -> Vec<Origin> {
        self.views.iter().filter(|o| !o.lender).cloned().collect()
    }

    /// Whether the value lists nowhere it points. What it was got from says nothing of that, so
    /// a value that lists only that is as lost as an empty one.
    pub(super) fn points_nowhere(&self) -> bool {
        self.views.iter().all(|o| o.lender)
    }

    pub(super) fn without_lenders(mut self) -> Value {
        self.views.retain(|o| !o.lender);
        self.parts = self.parts.into_iter().map(Value::without_lenders).collect();
        self
    }

    /// The value, got through `lenders` too.
    pub(super) fn lent(mut self, lenders: &[Origin]) -> Value {
        if !lenders.is_empty() {
            for o in lenders {
                if !self.views.contains(o) {
                    self.views.push(o.clone());
                }
            }
            self.parts = self.parts.into_iter().map(|p| p.lent(lenders)).collect();
        }
        self
    }
}

impl Analysis<'_> {
    /// Whether ending a `ty` may give back what was got from it: a view struct with a `drop`, its
    /// own or a base's, and whatever may be one: a `view T`, a trait's value, a view struct
    /// something may inherit. The rest hands out what it views, which outlives it.
    pub(super) fn gives_back(&self, ty: &Ty) -> bool {
        match ty.peeled_refs() {
            Ty::Named { sym, .. } => match self.table.get(*sym) {
                Some(ItemSig::Trait(_)) => true,
                Some(ItemSig::Struct(s)) => {
                    self.table.is_view_struct(*sym)
                        && (s.drop.is_some() || s.polymorphic || self.table.base_has_drop(*sym))
                }
                _ => false,
            },
            Ty::Param(p) => p.view && !self.plain.contains(&p.id),
            t @ Ty::Assoc(_) => self.table.placed_as_view(t),
            _ => false,
        }
    }

    /// Whether a value of `ty` is one, or holds one by value: a list, a tuple or an optional of
    /// them, a view struct with one in a field.
    pub(super) fn reaches_guard(&self, ty: &Ty) -> bool {
        let mut found = Vec::new();
        self.guards_in(ty, &mut found, 0);
        !found.is_empty()
    }

    fn guards_in(&self, ty: &Ty, out: &mut Vec<Ty>, depth: usize) {
        if depth > 8 {
            return;
        }
        match ty {
            Ty::Tuple(parts) => parts.iter().for_each(|p| self.guards_in(p, out, depth + 1)),
            Ty::Each(e) => self.guards_in(&e.ty, out, depth + 1),
            Ty::Optional(t)
            | Ty::Fallible(t)
            | Ty::Array { elem: t, .. }
            | Ty::Slice { elem: t, .. } => self.guards_in(t, out, depth + 1),
            Ty::Named { sym, args } => {
                if self.gives_back(ty) {
                    out.push(ty.clone());
                }
                if self.table.view_by_args(*sym, args) {
                    args.iter().for_each(|a| self.guards_in(a, out, depth + 1));
                }
                // Only a view struct may have a field that is one.
                if let Some(s) = self.table.struct_sig(*sym) {
                    if self.table.is_view_struct(*sym) {
                        for t in self.table.field_types(*sym, args, &s.fields) {
                            self.guards_in(&t, out, depth + 1);
                        }
                    }
                }
            }
            Ty::Param(_) | Ty::Assoc(_) if self.gives_back(ty) => out.push(ty.clone()),
            _ => {}
        }
    }

    /// Reports each of `given`, what a function hands on what it got from, that may be a view
    /// struct with a `drop`.
    pub(super) fn guards_handed(&mut self, given: &[Ty], span: Span) {
        for ty in given {
            let found = (span, ty.clone());
            if self.reaches_guard(ty) && !self.result.guards_handed.contains(&found) {
                self.result.guards_handed.push(found);
            }
        }
    }

    /// Whether a value of `ty` may hold a reference to one, as a view struct with a `&Lock` does.
    fn refers_to_guard(&self, ty: &Ty, depth: usize) -> bool {
        let inside = |t: &Ty| self.refers_to_guard(t, depth + 1);
        depth <= 8
            && match ty {
                Ty::Ref { inner, .. } => self.reaches_guard(inner) || inside(inner),
                Ty::Slice { elem, .. } => self.reaches_guard(elem) || inside(elem),
                Ty::Optional(t) | Ty::Fallible(t) | Ty::Array { elem: t, .. } => inside(t),
                Ty::Tuple(parts) => parts.iter().any(inside),
                Ty::Each(e) => inside(&e.ty),
                Ty::Named { sym, args } => {
                    args.iter().any(inside)
                        || self.table.is_view_struct(*sym)
                            && self.table.struct_sig(*sym).is_some_and(|s| {
                                self.table.field_types(*sym, args, &s.fields).iter().any(inside)
                            })
                }
                _ => false,
            }
    }

    /// Whether something of type `got`, got out of a `from`, may be lent by a view struct in it.
    /// Not a reference to such a struct itself, an element of a list of them, where every other
    /// in there lends none: it ends with its place, and what is got from it is lent by it.
    fn may_lend(&self, from: &Ty, got: &Ty) -> bool {
        let mut found = Vec::new();
        self.guards_in(from, &mut found, 0);
        let one = match got {
            Ty::Optional(t) => t.peeled_refs(),
            t => t.peeled_refs(),
        };
        let holds_another = |t: &Ty| match t {
            Ty::Named { sym, args } => self.table.struct_sig(*sym).is_some_and(|s| {
                self.table.field_types(*sym, args, &s.fields).iter().any(|f| {
                    crate::ties::points(f) && {
                        let mut behind = Vec::new();
                        let inner = pointee(f).unwrap_or(f);
                        self.guards_in(inner.peeled_refs(), &mut behind, 0);
                        behind.contains(one)
                    }
                })
            }),
            _ => false,
        };
        found.iter().any(|g| g != one || holds_another(g))
    }

    /// The view struct at `o` as what something was got from. One in a list is the list: which
    /// element it is may change with no kill, by a `swap`.
    pub(super) fn lender(&self, o: &Origin, broad: bool) -> Origin {
        let mut place = self.canonical(o.clone()).target;
        let cut = place.steps.iter().position(|s| !matches!(s, Step::Field(_)));
        if let Some(at) = cut {
            place.steps.truncate(at);
        }
        let broad = broad || cut.is_some() || o.anywhere();
        Origin { broad, lender: true, ..Origin::at(place) }
    }

    /// The type of the value at `place`, where fields alone lead to it.
    pub(super) fn place_ty(&self, place: &Place) -> Option<Ty> {
        let mut ty = crate::ties::root_ty(self.body, self.table, place.local);
        for step in &place.steps {
            while let Ty::Optional(inner) = ty.peeled_refs() {
                ty = (**inner).clone();
            }
            let Step::Field(name) = step else { return None };
            ty = crate::ties::part_of(self.table, &ty, name)?;
        }
        Some(ty)
    }

    /// Whether `o`, somewhere of type `ty`, is a view struct that gives back what it lends. A
    /// `&Base` may be of a struct with a `drop` the base has not, which the place tells.
    fn is_lender(&self, ty: &Ty, o: &Origin) -> bool {
        self.gives_back(ty)
            || matches!(ty.peeled_refs(), Ty::Named { sym, .. } if self.table.is_view_struct(*sym))
                && self.place_ty(&o.target).is_some_and(|t| self.gives_back(&t))
    }

    /// What the field `field_ty` of `base` is got from.
    pub(super) fn lenders_of_field(
        &self,
        base: ExprId,
        value: &Value,
        field_ty: &Ty,
    ) -> Vec<Origin> {
        let mut out = value.lenders();
        // A field that holds no view is the struct's own, and ends with it as any place does.
        if crate::ties::points(field_ty) || self.holds_views(field_ty) {
            let ty = self.body.ty(base);
            for o in self.targets(base, value) {
                if self.is_lender(ty, &o) {
                    let lender = self.lender(&o, false);
                    if !out.contains(&lender) {
                        out.push(lender);
                    }
                }
            }
        }
        out
    }

    /// What an element `got` of `base` is got from: what `base` was, and the view structs in it.
    pub(super) fn lenders_of_elements(
        &self,
        base: ExprId,
        value: &Value,
        got: Option<&Ty>,
    ) -> Vec<Origin> {
        let mut out = value.lenders();
        let ty = self.body.ty(base).peeled_refs();
        let lends = match got {
            Some(got) => self.may_lend(ty, got),
            None => self.reaches_guard(ty),
        };
        if lends {
            for o in self.targets(base, value) {
                let lender = self.lender(&o, true);
                if !out.contains(&lender) {
                    out.push(lender);
                }
            }
        }
        out
    }

    /// What a call's result was got from: what the inputs it is `in` were, and each view struct
    /// with a `drop` on the way from one to where the result is.
    pub(super) fn lenders_of_result(
        &self,
        signature: &Signature,
        scope: &dz_check::ties::Scope<'_>,
        (recv, receiver): (Option<&Value>, &[Origin]),
        (args, params): (&[Value], &[Vec<Origin>]),
    ) -> Vec<Origin> {
        use dz_check::ties::Root;
        let sig = &signature.sig;
        let mut out: Vec<Origin> = Vec::new();
        if !crate::ties::points(view_result(&sig.ret)) && !self.holds_views(&sig.ret) {
            return out;
        }
        let filled = sig.params.iter().enumerate().filter(|(_, p)| p.into.is_some());
        let filled: Vec<(Root, Vec<Step>)> =
            filled.map(|(i, _)| (Root::Param(i), Vec::new())).collect();
        let roots = result_roots(signature, scope);
        let paths: Vec<(Root, Vec<Step>)> = if !filled.is_empty() {
            filled
        } else if !sig.ret_ties.is_empty() {
            let paths = sig.ret_ties.iter().filter_map(|p| signature.known.one(scope, p).ok());
            paths.map(|p| (p.root, p.steps.clone())).collect()
        } else if sig.ret_home.is_empty() && !roots.is_empty() {
            roots.into_iter().map(|r| (r, Vec::new())).collect()
        } else if sig.takes_self.is_none()
            && sig.has_body
            && self.table.placed_as_view(&sig.ret)
            && sig.ret_home.is_empty()
        {
            // A constructor that keeps nothing it was given.
            return out;
        } else {
            let own = sig.takes_self.is_some().then_some((Root::SelfValue, Vec::new()));
            own.into_iter()
                .chain((0..sig.params.len()).map(|i| (Root::Param(i), Vec::new())))
                .collect()
        };
        // What comes out of a container by value is no longer in it: a view struct taken out of
        // a list is lent by none in it.
        let taken = !sig.ret_home.is_empty() && self.reaches_guard(&sig.ret);
        for (root, steps) in paths {
            let (input, ty, at) = match root {
                Root::SelfValue => (recv, signature.self_ty.clone(), receiver),
                Root::Param(i) => (
                    args.get(i),
                    sig.params.get(i).map(|p| p.ty.clone()),
                    params.get(i).map_or(&[][..], Vec::as_slice),
                ),
                Root::Static(_) => continue,
            };
            let mut found = input.map(Value::lenders).unwrap_or_default();
            if let (Some(ty), false) = (ty, taken) {
                // One taken by value is the callee's, whose body may return nothing it lends.
                let by_value = !matches!(root, Root::SelfValue) && !crate::ties::points(&ty);
                self.lenders_on_the_way(&ty, by_value, at, &steps, &sig.ret, &mut found);
                if by_value && self.refers_to_guard(&ty, 0) {
                    // What it refers to is the caller's, and lends what is got through it.
                    let lends = |o: &&Origin| match self.place_ty(&o.target) {
                        Some(t) => self.reaches_guard(t.peeled_refs()),
                        None => true,
                    };
                    found.extend(at.iter().filter(lends).map(|o| self.lender(o, false)));
                }
            }
            for o in found {
                let o = Origin { dead: None, ..o };
                if !out.contains(&o) {
                    out.push(o);
                }
            }
        }
        out
    }

    /// The view structs with a `drop` met going from `at`, of type `ty`, along `steps`, and those
    /// in what is there, where a `got` may come from.
    fn lenders_on_the_way(
        &self,
        ty: &Ty,
        mut by_value: bool,
        at: &[Origin],
        steps: &[Step],
        got: &Ty,
        out: &mut Vec<Origin>,
    ) {
        let mut ty = ty.clone();
        let mut at = at.to_vec();
        for step in steps {
            while let Ty::Optional(inner) = ty.peeled_refs() {
                ty = (**inner).clone();
            }
            if !by_value {
                out.extend(
                    at.iter().filter(|o| self.is_lender(&ty, o)).map(|o| self.lender(o, false)),
                );
            }
            let of = ty.peeled_refs().clone();
            let held = match &of {
                Ty::Named { sym, args } => self.table.view_by_args(*sym, args),
                _ => false,
            };
            let next = match step {
                Step::Field(name) if !held => crate::ties::part_of(self.table, &of, name),
                _ => None,
            };
            // Into a list's memory, or somewhere no field names: any it holds may be on the way.
            let Some(next) = next else {
                if !by_value && self.may_lend(&of, got) {
                    out.extend(at.iter().map(|o| self.lender(o, true)));
                }
                return;
            };
            let crosses = crate::ties::points(&next);
            at = match (by_value, crosses) {
                // Taken by value, a view struct stands for what it views already.
                (true, _) => at,
                (false, true) => at
                    .iter()
                    .flat_map(|o| match self.kept_in(o) {
                        Some(held) => held.into_iter().filter(|h| !h.lender).collect(),
                        None => vec![o.field(step.clone())],
                    })
                    .collect(),
                (false, false) => at.iter().map(|o| o.field(step.clone())).collect(),
            };
            by_value &= !crosses;
            ty = next;
        }
        if by_value {
            return;
        }
        for o in &at {
            if self.is_lender(&ty, o) {
                out.push(self.lender(o, false));
            } else if self.may_lend(ty.peeled_refs(), got) {
                out.push(self.lender(o, true));
            }
        }
    }

    /// Whether what is at `place` ends when this body does: a local of its own, or a parameter
    /// it was given by value. Not what one of them refers to.
    pub(super) fn dies_here(&self, place: &Place) -> bool {
        let local = place.local;
        if static_of(local).is_some() {
            return false;
        }
        if local.index() >= self.body.locals.len() {
            return true;
        }
        let decl = self.body.local(local);
        let refers = |t: &Ty| {
            matches!(t, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. } | Ty::OwnPtr { .. })
        };
        if self.body.params.contains(&local) && (decl.name == "self" || refers(&decl.ty)) {
            return false;
        }
        let mut ty = decl.ty.clone();
        for step in &place.steps {
            while let Ty::Optional(inner) = ty {
                ty = (*inner).clone();
            }
            let Step::Field(name) = step else { break };
            let Some(next) = crate::ties::part_of(self.table, &ty, name) else { return true };
            if refers(&next) {
                return false;
            }
            ty = next;
        }
        // A list of references to them holds none itself.
        self.reaches_guard(&ty) || !matches!(ty, Ty::Named { .. } | Ty::Array { .. })
    }

    /// `parts` evaluated one after another, each held while the next is, as a call's arguments
    /// are: a later one that ends what an earlier one points into, or was got from, is seen.
    pub(super) fn parts_in_turn(&mut self, parts: Vec<ExprId>) -> Vec<(ExprId, Value)> {
        let start = self.held.len();
        for e in &parts {
            let value = self.expr(*e);
            self.held.push(value);
        }
        parts.into_iter().zip(self.held.split_off(start)).collect()
    }

    /// `value` of `e`, taken by value: a number read out of what a view struct lent is only a
    /// number.
    pub(super) fn only_views_are_lent(&self, e: ExprId, value: Value) -> Value {
        let ty = self.body.ty(e);
        if value.has_lender() && !crate::ties::points(ty) && !self.holds_views(ty) {
            return value.without_lenders();
        }
        value
    }

    /// What the call of a `parallel` block is given was got from view structs, which it reads as
    /// long as it runs: no other call may end one then.
    pub(super) fn lenders_read_in_parallel(&mut self, values: &[(Span, Vec<Origin>)]) {
        let body = self.body;
        let unnamed = |l: LocalId| body.locals.get(l.index()).is_some_and(|l| l.name == "_guard");
        let Some((_, accesses)) = &mut self.parallel else { return };
        for (at, lenders) in values {
            // What an `if let` or an `or` took is held by the block around, and no call ends it.
            for o in lenders.iter().filter(|o| !unnamed(o.target.local)) {
                accesses.push(Access {
                    place: Some(o.target.clone()),
                    shared: None,
                    births: None,
                    write: false,
                    moves: false,
                    grows: false,
                    at: *at,
                });
            }
        }
    }
}
