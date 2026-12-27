//! What a value views, through its fields and what holds it.

use super::*;

impl Analysis<'_> {
    /// What an origin denoting a view struct itself stands for, as a result's input (D-0093,
    /// option A of r95): what the struct views. `None` for an origin that is not a view
    /// struct local, or whose views are not known; it stands for itself then. `ty` is the type of
    /// what the origin denotes: a view struct that is an element or a field, `ps[0]`, `q.p`, views
    /// some of what the local it is in does (T-1352).
    pub(super) fn what_it_views(&self, origin: &Origin, ty: &Ty) -> Option<Vec<Origin>> {
        if origin.lender {
            return None;
        }
        if !origin.target.steps.is_empty() {
            return self.table.placed_as_view(ty.peeled()).then(|| self.kept_in(origin)).flatten();
        }
        let local = origin.target.local;
        if !self.table.placed_as_view(crate::ties::local_ty(self.body, self.table, local).peeled())
        {
            return None;
        }
        let value = self.state.get(&local)?;
        (!value.unknown && !value.points_nowhere()).then(|| value.views.clone())
    }

    /// What a view read out of the place `origin` points into, where that is in a local that
    /// keeps views, however deep: `rows[0]`, `h.inner.text`. What its parts hold is not told
    /// apart. `None` for a parameter, whose views are the caller's, and for a local whose
    /// views are not known.
    pub(super) fn kept_in(&self, origin: &Origin) -> Option<Vec<Origin>> {
        if origin.lender {
            return None;
        }
        let local = origin.target.local;
        let value = self.state.get(&local)?;
        let held = self.held_at(&origin.target);
        // The type last: most locals hold no view, and a large struct is long to walk.
        let known =
            !value.unknown && held.iter().any(|o| !o.lender) && !self.body.params.contains(&local);
        (known && self.keeps_views(local)).then_some(held)
    }

    /// Those of `held`, what the view struct at `origin` views, that its field `name` does (T-1354).
    /// All of them where that is not known.
    pub(super) fn of_field(&self, origin: &Origin, name: &str, held: Vec<Origin>) -> Vec<Origin> {
        let local = origin.target.local;
        match self.state.get(&local) {
            Some(value) if origin.target.steps.is_empty() && self.stays_as_made(local) => {
                only_given(&value.given, name, held)
            }
            _ => held,
        }
    }

    /// Whether `local` is a view struct whose fields view what they did when it was made: none may
    /// be written since, nor a view one of them leads to.
    pub(super) fn stays_as_made(&self, local: LocalId) -> bool {
        let Some(local) = self.body.locals.get(local.0 as usize) else { return false };
        matches!(&local.ty, Ty::Named { sym, .. } if self.table.is_view_struct(*sym))
            && !local.mutable
            && !self.leads_to_views(&local.ty, true)
    }

    /// What each field of the view struct literal `id` is given to view, of the `parts` that fill
    /// its fields in turn ([`Value::given`]).
    pub(super) fn given_to_fields(
        &self,
        id: ExprId,
        parts: &[(ExprId, Value)],
    ) -> Vec<(String, Vec<Origin>)> {
        let hir::ExprKind::StructLit { ty, fields } = &self.body.expr(id).kind else {
            return Vec::new();
        };
        if !self.follows_views() || !self.table.is_view_struct(*ty) {
            return Vec::new();
        }
        let Some(s) = self.table.struct_sig(*ty) else { return Vec::new() };
        let written = s.fields.iter().zip(fields).filter(|(_, e)| e.is_some());
        written
            .zip(parts)
            .map(|((f, _), (_, value))| (f.name.clone(), value.held_views()))
            .filter(|(_, views)| !views.is_empty())
            .collect()
    }

    /// What each field of a view struct is given to view by its constructor, of `params`, each
    /// where an argument is: the body is held to keeping one in the tie its `into` names (D-0155).
    pub(super) fn given_by_ties(
        &self,
        signature: &Signature,
        params: &[Vec<Origin>],
    ) -> Vec<(String, Vec<Origin>)> {
        let Ty::Named { sym, .. } = &signature.sig.ret else { return Vec::new() };
        if !self.follows_views() || !self.table.is_view_struct(*sym) {
            return Vec::new();
        }
        let Some(s) = self.table.struct_sig(*sym) else { return Vec::new() };
        let mut out: Vec<(String, Vec<Origin>)> = Vec::new();
        for f in s.fields.iter().filter(|f| f.tie.is_some()) {
            let into = signature.sig.params.iter().zip(params);
            let into = into.filter(|(p, _)| p.into.as_ref().map(|i| &i.name) == f.tie.as_ref());
            let views: Vec<Origin> = into.flat_map(|(_, at)| at.iter().cloned()).collect();
            if !views.is_empty() {
                out.push((f.name.clone(), views));
            }
        }
        out
    }

    /// What a result `in` a path through a view struct's view field points into (spec
    /// §6.7, D-0093): `tie @items = m_slice` on a `view struct` and `-> &T in self@items`
    /// name what `m_slice` views, so the result is in what the receiver holds, and outlives
    /// the local holding it. What the path names past the field is followed from there, so
    /// `in self.m_list@items` is in the storage of the list `m_list` refers to, which a push
    /// through the field ends; `broad` is a result anywhere under that, as at a plain place.
    /// `None` where the path is not through such a field, or what the input holds is not
    /// known; the place then stands.
    pub(super) fn through_view_field(
        &self,
        signature: &Signature,
        scope: &dz_check::ties::Scope<'_>,
        path: &TiePath,
        recv: Option<&Value>,
        args: &[Value],
        broad: bool,
    ) -> Option<Vec<Origin>> {
        let normalized = signature.known.one(scope, path).ok()?;
        let (root_ty, input) = match normalized.root {
            dz_check::ties::Root::SelfValue => (signature.self_ty.clone()?, recv?),
            dz_check::ties::Root::Param(i) => {
                (signature.sig.params.get(i)?.ty.clone(), args.get(i)?)
            }
            // A static is no input: nothing the caller passed holds it.
            dz_check::ties::Root::Static(_) => return None,
        };
        let Ty::Named { sym, .. } = root_ty.peeled() else { return None };
        if !self.table.is_view_struct(*sym) {
            return None;
        }
        let Some(Step::Field(name)) = normalized.steps.first() else { return None };
        let field_ty = crate::ties::field_of(self.table, &root_ty, name)?;
        if !dz_check::ties::holds_view(self.table, &field_ty, true) {
            return None;
        }
        // A temporary has no place, only the views it holds; a local's are in the state.
        // What they are of each field is known where the struct was made here (D-0155, T-1354);
        // elsewhere they are kept whole.
        let held = if input.places.is_empty() {
            if input.points_nowhere() {
                return None;
            }
            only_given(&input.given, name, input.views.clone())
        } else {
            let mut held = Vec::new();
            for origin in &input.places {
                // An element or a field of a local, `ps[0].at()`, `q.p.at()`: what it views is among
                // what the local holds (T-1352).
                if !origin.target.steps.is_empty() {
                    held.extend(self.kept_in(origin)?);
                    continue;
                }
                let value = self.state.get(&origin.target.local)?;
                if value.unknown || value.points_nowhere() {
                    return None;
                }
                // A parameter views itself, standing for its caller's memory: what its field
                // views is not known here, so the path names it, `self.m`, as the body's own
                // `in self@s` does. Taken as the parameter whole, it was outside that `in`
                // (T-0728).
                if value.views.iter().any(|v| !v.lender && v.target == origin.target) {
                    return None;
                }
                held.extend(self.of_field(origin, name, value.views.clone()));
            }
            held
        };
        // What the field views stands for the field, so the rest of the path goes on from
        // there: since T-0460 a view at a place is its own bytes, and stopping at the list
        // would let a push through the field leave an element of it alive.
        let mut rest = &normalized.steps[1..];
        let field_ty_whole = field_ty.clone();
        let mut at = field_ty;
        // A view struct in the field, or one in a tuple, an optional or a container there: what is held is
        // what its own fields view, so the steps up to one of those name nothing in it. Kept, they made
        // `xs.items@items` of `self.cur.items@items`, a place that nothing ends (T-1363).
        loop {
            while let Ty::Optional(inner) = at {
                at = (*inner).clone();
            }
            if matches!(at, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. } | Ty::Str) {
                break;
            }
            let Some(step @ (Step::Field(_) | Step::Elements | Step::Element(_))) = rest.first()
            else {
                break;
            };
            match super::behind::type_at(self.table, &at, std::slice::from_ref(step)) {
                Some(next) if dz_check::ties::holds_view(self.table, &next, true) => at = next,
                _ => break,
            }
            rest = &rest[1..];
        }
        // A result that refers to a view may refer to the one the field keeps, `-> &mut &[]T in p.text`,
        // as one `in p` may to `p` ([`Self::in_what_it_views`], T-1140).
        let own = self.follows_views() && self.may_refer_into(&signature.sig.ret, &field_ty_whole);
        // What a raw pointer refers to is its storage, which is the place it was made from.
        if matches!(at, Ty::Ptr { .. }) && rest.first() == Some(&Step::Storage) {
            rest = &rest[1..];
        }
        let mut out: Vec<Origin> = Vec::new();
        for o in held {
            let o = rest.iter().fold(o, |o, step| o.field(step.clone()));
            // Through a reference to a view struct, the path goes on into what that one views.
            for target in self.viewed_through(&o.target, true, 0) {
                out.push(Origin { target, ..o.clone() });
            }
            // What is held may be tied to what it is in, `clubs[0].squad` to the memory of `clubs`, and the
            // memory the path goes on to is freed without that (T-1370).
            if !o.lender && o.tie != o.target {
                out.push(Origin { tie: o.target.clone(), ..o.clone() });
            }
            out.push(o);
        }
        if broad {
            out = out.iter().flat_map(Origin::anywhere_in).collect();
        }
        for origin in input.places.iter().filter(|_| own) {
            out.push(origin.field(Step::Field(name.clone())).broadened());
        }
        Some(out)
    }

    /// What a call that ends `killed` may end in what the `&mut`s there refer to, beyond the place
    /// itself (T-1306). In a `[1]&mut List<i32>`, `ps[*]@items` is of the list an element refers to,
    /// and `ps[*]` all of it. In a `List<&mut List<i32>>`, `t@items` is the list's own memory and
    /// `t[0]`'s, `t[0].push(1)` and `grow_all(&mut t)`, since both have that name. Not where the
    /// callee sees each `&mut` as a `T` ([`Self::sees_a_type_parameter`]), and can end nothing in it.
    ///
    /// So of a view struct's field that holds some, and of the struct whole where the callee is
    /// `widened`, one that does not see it as what it is (T-1308). One whose clause has `named` such a
    /// field has said which it ends.
    pub(super) fn ended_in_elements(
        &self,
        signature: &Signature,
        killed: &Place,
        widened: bool,
        named: bool,
    ) -> Vec<Place> {
        let root = killed.local;
        let mutable = |a: &Ty| dz_check::ties::holds_mutable_view(self.table, a);
        // A static or a loop's iterator stands under a made-up local, and holds none.
        if root.index() >= self.body.locals.len() {
            return Vec::new();
        }
        let root_ty = &self.body.local(root).ty;
        let mut out: Vec<Place> = Vec::new();
        // A `T` that may be a view, changed by a bound's method: what it views is what `T` does.
        let unknown = matches!(root_ty.peeled_refs(), Ty::Param(p) if p.view) && widened;
        if unknown && killed.steps.is_empty() {
            let held = self.state.get(&root).map(Value::held_views).unwrap_or_default();
            let held = held.into_iter().filter(|o| !o.lender && o.target.local != root);
            out.extend(held.map(|o| o.target));
            return out;
        }
        let held = behind::types_on_the_way(self.table, root_ty, &killed.steps);
        if !mutable(root_ty.peeled_refs()) || self.sees_a_type_parameter(signature, &held) {
            return Vec::new();
        }
        self.behind_fields(killed, widened, named, &mut out);
        let followed = self.ended_through(killed, named, &mut out);
        if self.is_view_holder(root) {
            // What a parameter was given is the caller's, by whatever name it goes on: `let u = t`.
            // One lent as a `&mut` says so by `t@items`.
            if self.is_param(root) && !crate::ties::points(root_ty) {
                out.push(Place::local(root).followed_by(&[Step::Elements, Step::Storage]));
            }
            // A path that goes on into what it holds ends what is there, and not all that is viewed:
            // `kills x[*][*]@items` moves no item of the list a slice in `x` is of (T-1362).
            if followed
                && killed.steps.iter().any(|s| matches!(s, Step::Elements | Step::Element(_)))
            {
                return out;
            }
            let views = self.state.get(&root).map_or(&[][..], |v| &v.views[..]);
            for origin in views.iter().filter(|o| !o.lender && o.target.local != root) {
                if !out.contains(&origin.target) {
                    out.push(origin.target.clone());
                }
            }
            return out;
        }
        let Some(held) = self.state.get(&root) else { return out };
        // The `&mut` the path ends at or goes on through, in an array's elements or an optional.
        let mut ty = root_ty.peeled_refs().clone();
        let mut at = 0;
        let mut optional = false;
        loop {
            while let Ty::Optional(inner) = &ty {
                optional = true;
                ty = (**inner).clone();
            }
            if matches!(ty, Ty::Ref { .. } | Ty::Slice { .. } | Ty::Tuple(_)) {
                break;
            }
            let Some(step) = killed.steps.get(at) else { break };
            let Ty::Array { elem, .. } = &ty else { return out };
            if !matches!(step, Step::Elements | Step::Element(_)) {
                return out;
            }
            ty = (**elem).clone();
            at += 1;
        }
        // A view struct replaced whole, `kills l`, ends nothing its fields refer to: the clause says
        // that by a path through them, which `viewed_through` follows. No path goes into an optional,
        // so there it may be either.
        if !mutable(&ty) || matches!(ty, Ty::Named { .. }) && !optional && !widened {
            return out;
        }
        let followed = matches!(ty, Ty::Ref { .. } | Ty::Slice { .. });
        let rest = if followed { &killed.steps[at..] } else { &[] };
        for origin in held.held_views() {
            let viewed = self.canonical(Origin::at(origin.target.followed_by(rest))).target;
            if !origin.lender && origin.target.local != root && !out.contains(&viewed) {
                out.push(viewed);
            }
        }
        out
    }

    /// Whether the callee sees each view held in what it is given, of one of the types `held`, as a
    /// `T`: a function of a `List<T>` or a `&mut []T`, or a method of a generic type or of `std` called on
    /// it, `t.push(x)`. A method the program gives to `List<&mut List<i32>>` itself does not.
    /// Nor one whose bound has a method that changes it (T-1308).
    fn sees_a_type_parameter(&self, signature: &Signature, held: &[Ty]) -> bool {
        fn unseen(cx: &Analysis, t: &Ty) -> bool {
            match t.peeled_refs() {
                Ty::Param(p) => !cx.may_be_changed(p),
                Ty::Slice { elem: t, .. } | Ty::Array { elem: t, .. } | Ty::Optional(t) => {
                    unseen(cx, t)
                }
                Ty::Named { args, .. } => !args.is_empty() && args.iter().all(|t| unseen(cx, t)),
                _ => false,
            }
        }
        let mutable = |a: &Ty| dz_check::ties::holds_mutable_view(self.table, a);
        if let Some(of) = &signature.self_ty {
            let own = held.iter().any(|held| match (of.peeled_refs(), held.peeled_refs()) {
                (Ty::Slice { elem, .. }, Ty::Array { elem: e, .. }) => elem == e,
                (of, held) => of == held,
            });
            // As the implementation says it is of: `List<T>`, and not `List<&mut List<i32>>`.
            if let Which::Impl(at) = signature.which {
                return own && unseen(self, &self.table.impls()[at as usize].self_ty);
            }
            return own
                && signature.owner.is_some_and(|o| {
                    let ours = self.res.symbol(o).module == self.res.prelude;
                    let params = self.table.type_params(o);
                    (ours || self.table.struct_sig(o).is_some() && !params.is_empty())
                        && params
                            .iter()
                            .all(|p| !self.ends_by_a_bound(&p.bounds, &Ty::Param(p.param.clone())))
                });
        }
        let Some(dz_check::ItemSig::Fn(declared)) = signature.owner.and_then(|f| self.table.get(f))
        else {
            return false;
        };
        let given = signature.sig.params.iter().zip(&declared.params);
        let mut holding = given.filter(|(p, _)| mutable(p.ty.peeled_refs())).peekable();
        holding.peek().is_some() && holding.all(|(_, d)| unseen(self, &d.ty))
    }

    /// Whether `rest`, a path into a value of type `ty` that holds views, names memory the value
    /// itself owns, as a `List<&str>`'s `@items` is: ending it ends none of what the views in it
    /// point into, which a `push` to a list that a view struct keeps leaves as it was (T-1358).
    fn is_own_memory(&self, ty: &Ty, rest: &[Step]) -> bool {
        let Ty::Named { sym, args } = ty else { return false };
        if !self.table.view_by_args(*sym, args) {
            return false;
        }
        // Nothing is freed through a view that is no `&mut`, whatever of the container ends.
        if !lends_mutably(self.table, ty, &mut Vec::new()) {
            return true;
        }
        match rest {
            [Step::Storage] => true,
            [Step::Field(name), Step::Storage] => crate::ties::part_of(self.table, ty, name)
                .is_some_and(|f| {
                    !matches!(f, Ty::Ref { .. })
                        && !self.table.placed_as_view(&f)
                        && !matches!(f, Ty::Param(_) | Ty::Assoc(_))
                }),
            _ => false,
        }
    }

    /// Where a call ends memory when what it names goes through a view's field: a clause
    /// says `w.items`, and the memory is the list `w` was given, which is what the caller's
    /// other views point into (spec §6.7). Through a `&` or `&mut` field the rest of the
    /// path follows into it; through a slice or a view held as a value, the whole variable
    /// it views ends, where what the rest would name in it is not known. With `exact`, what the
    /// rest names there all the same: the element of the list the slice is of.
    pub(super) fn viewed_through(&self, place: &Place, exact: bool, depth: usize) -> Vec<Place> {
        let Some(held) = self.state.get(&place.local) else { return Vec::new() };
        let mut ty = crate::ties::root_ty(self.body, self.table, place.local);
        for (i, step) in place.steps.iter().enumerate() {
            // A path into an optional's payload is filed straight under the optional.
            while let Ty::Optional(inner) = ty.peeled_refs() {
                ty = (**inner).clone();
            }
            ty = match step {
                Step::Field(name) => {
                    let view = match ty.peeled_refs() {
                        Ty::Named { sym, .. } => self.table.is_view_struct(*sym),
                        _ => false,
                    };
                    let Some(field) = crate::ties::part_of(self.table, &ty, name) else { break };
                    let points = matches!(field, Ty::Ref { .. } | Ty::Ptr { .. })
                        || matches!(field, Ty::Slice { .. } | Ty::Str)
                        || self.table.placed_as_view(&field)
                        || self.holds_views(&field);
                    if points && self.is_own_memory(&field, &place.steps[i + 1..]) {
                        return Vec::new();
                    }
                    // A field of a view struct kept in another is followed as one of its own.
                    let inner = matches!(&field, Ty::Named { sym, .. } if self.table.is_view_struct(*sym))
                        && matches!(place.steps.get(i + 1), Some(Step::Field(_)));
                    if view && points && !inner {
                        let rest = &place.steps[i + 1..];
                        // What a reference field refers to; a slice is filed under its
                        // list's storage and its elements elsewhere, so has no one type.
                        let referent = match &field {
                            Ty::Ref { inner, .. } => Some(inner.peeled_refs().clone()),
                            _ => None,
                        };
                        let mut out = Vec::new();
                        for origin in &held.held_views() {
                            if origin.lender || origin.target.local == place.local {
                                continue;
                            }
                            // The text that another field views: no `List` is in a `String`.
                            if referent.as_ref().is_some_and(|to| self.never_in(to, origin)) {
                                continue;
                            }
                            let local = origin.target.local;
                            let from = crate::ties::root_ty(self.body, self.table, local);
                            let whole = origin.target.steps.is_empty();
                            // `let x = w`, or `w` held in an optional or a tuple: `x` holds
                            // what `w` views, so what ends through `x.items` ends through
                            // `w.items`.
                            let holds = whole && self.table.placed_as_view(from.peeled_refs());
                            let mut found = Vec::new();
                            if holds {
                                found.push(Place { local, steps: place.steps.clone() });
                            }
                            // The memory itself, which the rest of the path goes on into.
                            if !holds || referent.as_ref() == Some(from.peeled_refs()) {
                                let mut viewed = origin.target.clone();
                                match referent {
                                    Some(_) => viewed = viewed.followed_by(rest),
                                    None if exact => {
                                        let at = Origin::at(viewed.followed_by(rest));
                                        viewed = self.canonical(at).target;
                                    }
                                    None => {
                                        viewed = self
                                            .in_what_a_slice_is_of(&field, rest, origin)
                                            .unwrap_or_else(|| Place::local(local));
                                    }
                                }
                                found.push(viewed);
                            }
                            for viewed in found {
                                if depth < 8 {
                                    out.extend(self.viewed_through(&viewed, exact, depth + 1));
                                }
                                out.push(viewed);
                            }
                        }
                        return out;
                    }
                    field
                }
                Step::Elements | Step::Element(_) => match ty.peeled_refs() {
                    Ty::Array { elem, .. } => (**elem).clone(),
                    // A list of view structs holds what each of them views (T-1136).
                    t if self.table.placed_as_view(t) => {
                        let Some(elem) = dz_check::ties::path_element(self.table, t) else { break };
                        elem
                    }
                    _ => break,
                },
                // Whichever field it is, what it views is some of what the struct does.
                Step::Part(crate::ties::Index::Walked) => {
                    if !self.table.placed_as_view(ty.peeled_refs()) {
                        break;
                    }
                    let mut out = Vec::new();
                    for origin in &held.pointed() {
                        let viewed = Place::local(origin.target.local);
                        if viewed.local != place.local && depth < 8 {
                            out.extend(self.viewed_through(&viewed, exact, depth + 1));
                            out.push(viewed);
                        }
                    }
                    return out;
                }
                Step::Storage | Step::Part(_) => continue,
            };
        }
        Vec::new()
    }

    /// Where `rest`, a path into a value of type `field`, goes in what `origin` is a view of, where the value is
    /// a slice, or slices kept in containers: `rows[*]@items`, `rows` a slice of `l`, is `l[*]@items`, and
    /// moves no row of `l` (T-1362). `None` where the elements there are not of the slice's type, as
    /// what a program's own type keeps under one tie may not be.
    fn in_what_a_slice_is_of(&self, field: &Ty, rest: &[Step], origin: &Origin) -> Option<Place> {
        let element = |s: &Step| matches!(s, Step::Elements | Step::Element(_));
        let mut ty = field.clone();
        let mut rest = rest;
        loop {
            ty = match ty {
                Ty::Optional(inner) => (*inner).clone(),
                Ty::Slice { elem, .. } => {
                    let first = rest.first().filter(|s| element(s))?;
                    let at = |steps: &[Step]| {
                        self.canonical(Origin::at(origin.target.followed_by(steps))).target
                    };
                    let one = at(std::slice::from_ref(first));
                    let root = crate::ties::root_ty(self.body, self.table, one.local);
                    let there = behind::type_at(self.table, &root, &one.steps)?;
                    return (there == *elem).then(|| at(rest));
                }
                t => {
                    rest.first().filter(|s| element(s))?;
                    rest = &rest[1..];
                    behind::element_of(self.table, &t)?
                }
            };
        }
    }

    /// Whether `origin` is in a `String` or a `List`, whose memory holds its elements and nothing
    /// else, and none of that is a `to` or a part of one. An arena, say, holds anything.
    pub(super) fn never_in(&self, to: &Ty, origin: &Origin) -> bool {
        let known = |t: &Ty, names: &[&str]| match t {
            Ty::Named { sym, .. } => {
                names.iter().any(|n| self.res.lookup(self.res.prelude, n) == Some(*sym))
            }
            _ => false,
        };
        let value =
            |sym| matches!(self.table.get(sym), Some(ItemSig::Struct(_) | ItemSig::Union { .. }));
        if !matches!(to, Ty::Named { sym, .. } if value(*sym)) {
            return false;
        }
        let Place { local, steps } = &origin.target;
        (0..=steps.len()).any(|n| {
            let at = Place { local: *local, steps: steps[..n].to_vec() };
            self.place_ty(&at).is_some_and(|there| {
                let there = there.peeled_refs();
                known(there, &["String", "List"])
                    && !may_hold(self.table, there, to)
                    && !may_hold(self.table, to, there)
            })
        })
    }

    /// Whether `local` is a struct that is a view only through its arguments, a
    /// `List<&str>`, which holds the views it is given (T-0313).
    pub(super) fn is_view_holder(&self, local: LocalId) -> bool {
        // A static or a loop's iterator stands under a made-up local, which is no holder.
        if local.index() >= self.body.locals.len() {
            return false;
        }
        match self.body.local(local).ty.peeled_refs() {
            Ty::Named { sym, args } => self.table.view_by_args(*sym, args),
            _ => false,
        }
    }

    /// Whether `local` keeps in itself, or in what it refers to, the views written into it: a
    /// view struct, an array of views, a `&mut &str` (spec §6.7, T-0911).
    pub(super) fn keeps_views(&self, local: LocalId) -> bool {
        if local.index() >= self.body.locals.len() {
            return false;
        }
        match &self.body.local(local).ty {
            Ty::Ref { inner, .. } => self.is_view(inner),
            ty => self.is_view(ty),
        }
    }

    /// Whether a value of `ty` is a view, or holds one.
    pub(super) fn is_view(&self, ty: &Ty) -> bool {
        let raw = matches!(ty, Ty::Ptr { .. } | Ty::OwnPtr { .. });
        !raw && (crate::ties::points(ty) || self.table.placed_as_view(ty) || self.holds_views(ty))
    }

    /// The locals a receiver or a `&mut` argument is, or is a part of, that keep the views
    /// handed to it.
    pub(super) fn kept_by(&self, value: &Value) -> Vec<LocalId> {
        let mut out = Vec::new();
        let pointed = value.pointed();
        let at = if value.places.is_empty() { &pointed } else { &value.places };
        for origin in at {
            let l = origin.target.local;
            if self.keeps_views(l) && !out.contains(&l) {
                out.push(l);
            }
        }
        // And in what those refer to, through a `&mut` field: `h.set(v)` may write `h.r = v`, which
        // is kept in what `r` refers to (T-1136).
        let mut seen: Vec<Place> = Vec::new();
        let mut next: Vec<Place> = at.iter().map(|o| o.target.clone()).collect();
        while let Some(place) = next.pop() {
            if seen.contains(&place) || !self.writes_through(place.local) {
                continue;
            }
            for origin in self.led_one(&place).into_iter().filter(|o| !o.lender) {
                let l = origin.target.local;
                if self.keeps_views(l) && !out.contains(&l) {
                    out.push(l);
                }
                next.push(origin.target);
            }
            seen.push(place);
        }
        for origin in value.places.iter().chain(&pointed) {
            let l = origin.target.local;
            if self.is_view_holder(l) && !out.contains(&l) {
                out.push(l);
            }
        }
        out
    }

    /// The view holders a receiver's value is, by the locals its places start at.
    pub(super) fn view_holders(&self, value: &Value) -> Vec<LocalId> {
        let mut out = Vec::new();
        for origin in value.places.iter().chain(&value.pointed()) {
            let l = origin.target.local;
            if self.is_view_holder(l) && !out.contains(&l) {
                out.push(l);
            }
        }
        out
    }

    /// `value`, a view or something holding some, is stored in a part of a local, `h.text = s`,
    /// `row[0] = s` or `r.text = s` through a `&mut`: the local holds what it views from now on
    /// (T-0911). Beside what its other parts hold, which are not told apart, unless `whole` is that
    /// local, the one all of whose views are replaced ([`Self::replaced_whole`]).
    pub(super) fn stored_in_part(
        &mut self,
        target: ExprId,
        places: &[Origin],
        whole: Option<LocalId>,
        through: bool,
        value: &Value,
        span: Span,
    ) {
        // A constructor's fields are its struct's to say (`kept_in_field`).
        if matches!(self.body.owner, BodyOwner::Ctor { .. })
            && crate::placement::self_field(self.body, target)
            && places.iter().all(|o| Some(o.target.local) == self.self_local())
        {
            return;
        }
        if let Some(held) = whole.and_then(|l| self.state.get_mut(&l)) {
            held.views.clear();
            held.parts.clear();
            held.unknown = false;
            held.exact = true;
        }
        let mut holders: Vec<LocalId> = Vec::new();
        for origin in places {
            let l = origin.target.local;
            if self.keeps_views(l) && !holders.contains(&l) {
                holders.push(l);
            }
        }
        for h in holders {
            if value.unknown || !value.exact {
                self.not_exact(h);
            }
            let at = places.iter().filter(|o| o.target.local == h);
            let at: Vec<Lent> = at.map(|o| self.lent_at(&o.target, !through)).collect();
            self.hold(h, &at, &value.held_views(), span);
        }
    }

    /// `holder` holds `views` from now on. Into a parameter's, from
    /// another parameter, that is the body's to say with `sends` (T-0313): a caller follows
    /// what its list holds by that clause alone. `at` is each place in `holder` they are put: what
    /// a view struct views itself goes to the caller's as much, behind a `&mut` it keeps (T-1321).
    pub(super) fn hold(&mut self, holder: LocalId, at: &[Lent], views: &[Origin], span: Span) {
        // A parameter's container is the caller's: what it holds is the caller's to follow,
        // by this body's `sends`, which is all that is recorded here. A view of the body's
        // own memory could not outlive the call, so it is refused at once.
        if self.body.params.contains(&holder) {
            for origin in views {
                // What the guard lent is a view into something of its own, which says the rest.
                if origin.lender && !self.dies_here(&origin.target) {
                    continue;
                }
                let from = origin.target.local;
                // Of a static, which any function whose `kills` names it may clear after (T-1366).
                if let Some(sym) = static_of(from) {
                    let ty = crate::ties::static_ty(self.table, sym);
                    if dz_check::ties::owns_memory(self.table, &ty)
                        && !self
                            .result
                            .view_sends
                            .iter()
                            .any(|(f, t, _)| *f == from && *t == holder)
                    {
                        self.result.view_sends.push((from, holder, span));
                    }
                    continue;
                }
                if from.index() >= self.body.locals.len() {
                    continue;
                }
                if from == holder {
                    let goes = at.iter().any(|l| match l {
                        Lent::Own => false,
                        Lent::Behind(place) => !place.covers(&origin.target),
                        Lent::Maybe => true,
                    });
                    if goes && !self.result.view_sends.iter().any(|s| s.0 == from && s.1 == from) {
                        self.result.view_sends.push((from, from, span));
                    }
                    continue;
                }
                // A parameter taken by value dies with the call as a local does, unless it is a
                // view, which stands for what it views.
                let ty = &self.body.local(from).ty;
                let own = !self.body.params.contains(&from)
                    || !crate::ties::points(ty)
                        && self.body.local(from).name != "self"
                        && !self.is_view(ty);
                if origin.lender || own {
                    if !self.result.view_escapes.iter().any(|(f, _, s)| *f == from && *s == span) {
                        self.result.view_escapes.push((from, holder, span));
                    }
                } else if !self.result.view_sends.iter().any(|(f, t, _)| *f == from && *t == holder)
                {
                    self.result.view_sends.push((from, holder, span));
                }
            }
            // What the body itself reads back out of it is followed here all the same.
            if self.follows_views() && !views.is_empty() {
                add(self.state.entry(Self::contents_of(holder)).or_default(), views);
            }
            return;
        }
        fn add(held: &mut Value, views: &[Origin]) {
            for origin in views {
                if !held.views.contains(origin) {
                    held.views.push(origin.clone());
                    held.exact = false;
                }
            }
            // Which part of a tuple took it is not followed here.
            held.parts.iter_mut().for_each(|p| add(p, views));
        }
        add(self.state.entry(holder).or_default(), views);
    }

    /// Whether `place` is an element read through a container's indexing, `xs[i]`: a
    /// reference to it points into the container, and what the element views is the
    /// container's to answer for, not the reference's (T-0313).
    pub(super) fn element_of_container(&self, place: ExprId) -> bool {
        match &self.body.expr(place).kind {
            hir::ExprKind::Deref(inner) => {
                matches!(self.body.expr(*inner).kind, hir::ExprKind::Call { .. })
            }
            _ => false,
        }
    }

    /// The containers of views whose elements `element` names, where a binding is a copy of one:
    /// `is_copy` says so of what the container was given, `&str` in a `List<&str>`, or of part
    /// `i` of it where the loop has `names` of them, `for &x, n in pairs`.
    pub(super) fn copied_from_holders(
        &self,
        element: &[Origin],
        i: usize,
        names: usize,
        is_copy: &dyn Fn(&Ty) -> bool,
    ) -> Vec<LocalId> {
        let given = |a: &Ty| {
            is_copy(a)
                || matches!(a, Ty::Tuple(parts) if names > 1 && parts.get(i).is_some_and(is_copy))
        };
        let mut out = Vec::new();
        for origin in element {
            let l = origin.target.local;
            if !self.is_view_holder(l) || out.contains(&l) {
                continue;
            }
            if let Ty::Named { args, .. } = self.body.local(l).ty.peeled_refs() {
                if args.iter().any(given) {
                    out.push(l);
                }
            }
        }
        out
    }

    /// Something whose views are not all known was put in `holder`, which then holds more than
    /// nothing that dies.
    pub(super) fn not_exact(&mut self, holder: LocalId) {
        if let Some(held) = self.state.get_mut(&holder) {
            held.exact = false;
        }
    }

    /// What `holders` hold: every view handed to them.
    pub(super) fn held_views(&self, holders: &[LocalId]) -> Vec<Origin> {
        let mut views: Vec<Origin> = Vec::new();
        for h in holders {
            for origin in self.state.get(h).map_or(&[][..], |v| &v.views[..]) {
                if !views.contains(origin) {
                    views.push(origin.clone());
                }
            }
        }
        views
    }

    pub(super) fn bind(&mut self, local: LocalId, value: Value) {
        self.forget_index(local);
        let owned = value.owned.clone();
        self.bind_views(local, value);
        if let Some(regions) = &mut self.regions {
            // A binding lives in the frame it is made in: a `let`'s block, or the one around
            // an `if let`, a `for` or a formatting macro.
            if !self.body.params.contains(&local) {
                let frame = self.scopes.len().saturating_sub(1);
                regions.frames.entry(local).or_insert(frame);
            }
        }
        if self.regions.is_some() || self.homes.is_some() {
            // Whatever its type: a `List<i32>` holds no view, but it may hold a region, or
            // be in an input's home.
            if !owned.is_empty() {
                self.state.entry(local).or_default().owned = owned;
            } else if let Some(v) = self.state.get_mut(&local) {
                v.owned.clear();
            }
        }
    }

    /// `local` is bound again, to what may be another value, so an element indexed by it
    /// (`xs[i + 1]`) is no longer known apart from one indexed by the new value: each index
    /// it named becomes any element, `[*]` (spec §6.7). Only a local that is not `mut` keys an
    /// index, so binding it is the one way it changes.
    fn forget_index(&mut self, local: LocalId) {
        let forget = |value: &mut Value| {
            for o in value.origins_mut() {
                o.target.forget_index(local);
                o.tie.forget_index(local);
                if let Some(p) = &mut o.payload {
                    p.whole.forget_index(local);
                }
                if let Some(d) = &mut o.dead {
                    d.place.forget_index(local);
                }
            }
        };
        self.state.values_mut().for_each(forget);
        self.held.iter_mut().for_each(forget);
        for frame in &mut self.loops {
            for (state, held) in frame.breaks.iter_mut().chain(frame.continues.iter_mut()) {
                state.values_mut().for_each(forget);
                held.iter_mut().for_each(forget);
            }
        }
    }

    fn bind_views(&mut self, local: LocalId, value: Value) {
        if crate::ties::points(&self.body.local(local).ty) {
            self.state.insert(local, Value { places: Vec::new(), ..value });
        } else if !value.parts.is_empty() {
            // A tuple, or an optional holding one, keeps each part's views apart.
            if value.unknown {
                self.unchecked(
                    self.body.local(local).span,
                    "aggregate view bindings are not modeled yet",
                );
            }
            self.state.insert(local, value.held());
        } else if !value.unknown
            && !value.points_nowhere()
            && self.holds_views(&self.body.local(local).ty)
        {
            // A struct holding a view a call returned (`xs.iter()`'s `SliceIter`) is in
            // that call's tie, so reading the local after a kill of it is a use (§6.7).
            self.state.insert(local, value.held());
        } else if value.exact && !value.unknown {
            // A literal, `none` or an aggregate of them: it holds exactly the views it lists,
            // none, and reading it later is as exact.
            self.state.insert(local, value.held());
        } else {
            if self.holds_views(&self.body.local(local).ty) {
                self.unchecked(
                    self.body.local(local).span,
                    "aggregate view bindings are not modeled yet",
                );
            }
            self.state.remove(&local);
        }
    }

    /// Whether a value of `ty` may hold a view, as the body is checked: a plain type
    /// parameter is never one, only a `view` one (D-0093), so `let acc = start` with `start:
    /// T` holds none.
    pub(super) fn holds_views(&self, ty: &Ty) -> bool {
        dz_check::ties::holds_view(self.table, ty, false)
    }

    /// Whether `value`, the value of `id`, holds every view it may: none is lost. It lists
    /// some, or is known to hold none, or its type cannot hold one, or it is a local whose
    /// binding was followed (a binding that was not is reported where it is made).
    pub(super) fn followed(&self, id: ExprId, value: &Value) -> bool {
        !value.unknown
            && (value.exact
                || value.held_views().iter().any(|o| !o.lender)
                || !self.holds_views(self.body.ty(id))
                || matches!(self.body.expr(id).kind, hir::ExprKind::Local(l)
                    if self.state.contains_key(&l) || self.body.params.contains(&l)))
    }

    /// Whether a value of `ty` may change what it refers to: a `&mut`, or something that may hold one.
    pub(super) fn may_write_through(&self, ty: &Ty) -> bool {
        crate::ties::mutable_input(ty)
            || !crate::ties::points(ty) && crate::ties::given_views(ty, self.table)
    }

    /// A struct, union payload or array built of `parts`, each with its value: it holds
    /// every view they hold, and is exact when each part was followed.
    pub(super) fn aggregate(&mut self, ty: &Ty, parts: Vec<(ExprId, Value)>, span: Span) -> Value {
        let mut owned = Vec::new();
        let mut views = Vec::new();
        let mut lost = false;
        let mut inputs = Vec::new();
        for (e, value) in parts {
            let value = self.passed(e, value);
            self.kept_way(e, &value);
            inputs.push((self.may_write_through(self.body.ty(e)), value.held_views()));
            lost |= !self.followed(e, &value);
            for site in value.all_owned() {
                if !owned.contains(&site) {
                    owned.push(site);
                }
            }
            let plain = !self.holds_views(self.body.ty(e));
            for o in value.held_views() {
                // A number read out of what a guard lent is a number.
                if !(o.lender && plain) && !views.contains(&o) {
                    views.push(o);
                }
            }
        }
        if !self.holds_views(ty) {
            // Nothing in it is a view: `[m_floor, m_cube]` of plain structs.
            return Value { owned, exact: true, ..Value::default() };
        }
        if lost {
            self.unchecked(span, "aggregate view provenance is not modeled yet");
        }
        mark_met(&mut views, &inputs);
        let exact = !lost && views.iter().all(|o: &Origin| o.lender);
        Value { owned, views, unknown: lost, exact, ..Value::default() }
    }
}

/// Whether something may be freed through what a value of `ty` holds: a `&mut` or a raw pointer in
/// it, a closure's captures, or what is not known. `inside` is what is being asked of already.
pub(super) fn lends_mutably(table: &TypeTable, ty: &Ty, inside: &mut Vec<Ty>) -> bool {
    match ty {
        Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Str | Ty::CStr => false,
        Ty::Ref { mutable, inner } => *mutable || lends_mutably(table, inner, inside),
        Ty::Slice { mutable, elem } => *mutable || lends_mutably(table, elem, inside),
        Ty::Array { elem, .. } | Ty::Optional(elem) => lends_mutably(table, elem, inside),
        Ty::Tuple(parts) => parts.iter().any(|t| lends_mutably(table, t, inside)),
        // A container keeps its elements behind pointers of its own, so its arguments say.
        Ty::Named { sym, args } if table.view_by_args(*sym, args) => {
            args.iter().any(|t| lends_mutably(table, t, inside))
        }
        Ty::Named { sym, args } if table.struct_sig(*sym).is_some() => {
            if inside.contains(ty) {
                return false;
            }
            inside.push(ty.clone());
            let fields = table.struct_sig(*sym).map(|s| table.field_types(*sym, args, &s.fields));
            let lends = fields.into_iter().flatten().any(|t| lends_mutably(table, &t, inside));
            inside.pop();
            lends
        }
        _ => true,
    }
}

/// Those of `held` that `given` does not say are another field's than `name`, and all of them where
/// that would leave none.
fn only_given(given: &[(String, Vec<Origin>)], name: &str, held: Vec<Origin>) -> Vec<Origin> {
    let same = |a: &Origin, b: &Origin| a.target == b.target && a.tie == b.tie;
    let in_field = |o: &Origin, mine: bool| {
        given.iter().any(|(f, of)| (f == name) == mine && of.iter().any(|g| same(g, o)))
    };
    let of: Vec<Origin> = held
        .iter()
        .filter(|o| o.lender || in_field(o, true) || !in_field(o, false))
        .cloned()
        .collect();
    if of.iter().any(|o| !o.lender) {
        of
    } else {
        held
    }
}

/// Marks each of `views`, what a value made from `inputs` views, that two of them refer to, one at
/// least by a `&mut` ([`Origin::twice`]). Each input says whether it may write what it refers to.
pub(super) fn mark_met(views: &mut [Origin], inputs: &[(bool, Vec<Origin>)]) {
    for (i, (writes, first)) in inputs.iter().enumerate() {
        for (also, second) in &inputs[i + 1..] {
            if !writes && !also {
                continue;
            }
            for o in first.iter().filter(|o| !o.lender) {
                if second.iter().any(|q| !q.lender && q.target == o.target) {
                    for v in views.iter_mut().filter(|v| !v.lender && v.target == o.target) {
                        v.twice = true;
                    }
                }
            }
        }
    }
}
