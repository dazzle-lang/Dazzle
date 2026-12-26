//! What is behind the `&mut`s a view struct's fields hold, and which `kills` clause says it ends.
//!
//! `kills w`, of a view struct, says that `w` may be written over, which ends nothing its fields
//! refer to: a path through a field says that, `kills w.items` (spec §6.7, T-1308). A caller goes
//! by it, so a body is held to it, and both ask here.

use super::*;

/// Where a path into a value goes, as far as its types say.
struct Walk {
    /// What the path ends at, or what the memory of its own that the path names belongs to.
    ty: Ty,
    /// The type at each step on the way, from the root's.
    types: Vec<Ty>,
    /// Whether it goes through a field of a view struct that is a view or holds some.
    field: bool,
    /// Whether it goes on, past such a field, into what a `&mut` there refers to.
    through: bool,
    /// Whether it ends in an optional, or in an element of a container: a place that has the same
    /// name as what the `&mut` kept there refers to.
    kept: bool,
    /// Where it goes into a container's own memory, `@items`, of what holds views by its arguments.
    own: Option<usize>,
    /// How many of its steps a clause may write, where not all: none goes into an optional.
    slot: Option<usize>,
}

/// Whether a value of type `ty` is a container that holds the views it is given, a `List<&T>`.
fn holder(table: &TypeTable, ty: &Ty) -> bool {
    matches!(ty, Ty::Named { sym, args } if table.view_by_args(*sym, args))
}

/// What an element of `ty` is, a reference where it keeps one.
pub(super) fn element_of(table: &TypeTable, ty: &Ty) -> Option<Ty> {
    match ty {
        Ty::Array { elem, .. } | Ty::Slice { elem, .. } => Some((**elem).clone()),
        t => dz_check::ties::path_element(table, t).map(|e| match t {
            // What a list's index gives is said without the reference an element is.
            Ty::Named { args, .. } => {
                args.iter().find(|a| *a.peeled_refs() == e).unwrap_or(&e).clone()
            }
            _ => e,
        }),
    }
}

/// The type of the place `steps` name in a value of type `root`, through fields and elements. `None` for a
/// container's own memory, which is of no type.
pub(super) fn type_at(table: &TypeTable, root: &Ty, steps: &[Step]) -> Option<Ty> {
    let mut ty = root.peeled_refs().clone();
    for step in steps {
        while let Ty::Optional(inner) = ty.peeled_refs() {
            ty = (**inner).clone();
        }
        ty = match step {
            Step::Field(name) => crate::ties::part_of(table, &ty, name)?,
            Step::Elements | Step::Element(_) => element_of(table, ty.peeled_refs())?,
            _ => return None,
        };
    }
    Some(ty)
}

fn walk(table: &TypeTable, root: &Ty, steps: &[Step]) -> Walk {
    let ty = root.peeled_refs().clone();
    let mut at = Walk {
        types: vec![ty.clone()],
        ty,
        field: false,
        through: false,
        kept: false,
        own: None,
        slot: None,
    };
    for (i, step) in steps.iter().enumerate() {
        // An optional's payload has no step of its own, nor has what a reference refers to.
        loop {
            at.ty = match &at.ty {
                Ty::Optional(inner) => {
                    at.slot = at.slot.or(Some(i));
                    (**inner).clone()
                }
                Ty::Ref { mutable: true, .. } | Ty::Slice { mutable: true, .. } if at.field => {
                    at.through = true;
                    return at;
                }
                Ty::Ref { inner, .. } => (**inner).clone(),
                _ => break,
            };
        }
        let contains = holder(table, &at.ty);
        let next = match step {
            Step::Field(_) if contains && matches!(steps[i + 1..], [Step::Storage]) => {
                at.own = Some(i);
                return at;
            }
            Step::Storage if contains => {
                at.own = Some(i);
                return at;
            }
            // The place made up for what is behind a `&mut` that has the name of its slot.
            Step::Storage => {
                at.slot = at.slot.or(Some(i));
                at.through = at.field;
                return at;
            }
            Step::Part(_) => continue,
            Step::Field(name) => {
                let Some(next) = crate::ties::part_of(table, &at.ty, name) else { return at };
                at.field |= matches!(&at.ty, Ty::Named { sym, .. } if table.is_view_struct(*sym))
                    && dz_check::ties::holds_view(table, &next, true);
                next
            }
            Step::Elements | Step::Element(_) => {
                let next = element_of(table, &at.ty);
                let Some(next) = next else { return at };
                next
            }
        };
        at.kept = contains;
        at.types.push(next.clone());
        at.ty = next;
    }
    while let Ty::Optional(inner) = &at.ty {
        at.kept = true;
        at.ty = (**inner).clone();
    }
    at
}

/// The types a path goes through, the root's first.
pub(super) fn types_on_the_way(table: &TypeTable, root: &Ty, steps: &[Step]) -> Vec<Ty> {
    walk(table, root, steps).types
}

/// Whether ending `steps` of a value of type `root` ends what a `&mut` in a view struct's field
/// refers to. One `called` ends all that the `&mut` the path stops at does.
pub(in crate::ties) fn is_behind_a_field(
    table: &TypeTable,
    root: &Ty,
    steps: &[Step],
    called: bool,
) -> bool {
    let at = walk(table, root, steps);
    let whole = matches!(at.ty, Ty::Ref { mutable: true, .. } | Ty::Slice { mutable: true, .. });
    at.through || called && at.field && whole && !at.kept
}

/// As much of `place`, in a value of type `root`, as a clause may write.
pub(in crate::ties) fn as_a_clause_says(table: &TypeTable, root: &Ty, place: &Place) -> Place {
    let slot = walk(table, root, &place.steps).slot.unwrap_or(place.steps.len());
    Place { local: place.local, steps: place.steps[..slot].to_vec() }
}

/// Whether a clause that names `steps` of a parameter of type `root` goes through a view struct's
/// field, whose memory it then tells from what is behind it: `w.ps@items` and `w.ps[*]@items`.
pub(super) fn names_a_field(table: &TypeTable, root: &Ty, steps: &[Step]) -> bool {
    walk(table, root, steps).field
}

/// Whether a caller takes a clause that names `steps` of a value of type `root` to end what the
/// `&mut`s under it refer to ([`Analysis::ended_in_elements`], [`Analysis::viewed_through`]). Not one
/// that stops at a view struct, nor one that names a container's own memory.
pub(in crate::ties) fn says_what_is_behind(table: &TypeTable, root: &Ty, steps: &[Step]) -> bool {
    // A slice owns nothing, so `kills xs` of one names no memory: `kills xs[*]` does (T-1342).
    if steps.is_empty() && matches!(root.peeled_refs(), Ty::Slice { .. }) {
        return false;
    }
    let at = walk(table, root, steps);
    if at.through || at.field {
        return at.own.is_none();
    }
    // A view struct behind a `&mut`, `x[*]` of a `&mut [1]&mut W`, is one the clause stops at too (T-1361).
    let lent = matches!(&at.ty, Ty::Ref { inner, .. }
        if matches!(&**inner, Ty::Named { sym, .. } if table.is_view_struct(*sym)));
    let named = matches!(at.ty, Ty::Named { .. }) && !holder(table, &at.ty);
    let whole = (lent || named) && !at.kept;
    holder(table, &at.types[0]) || !whole && dz_check::ties::holds_mutable_view(table, &at.ty)
}

impl Analysis<'_> {
    /// The places a call that ends `killed` may end besides, behind the `&mut`s of a view struct's
    /// fields, where the place alone does not say so: an optional's slot and what the `&mut` in it
    /// refers to have one name, `w.p`, and so has a list's own memory. `widened` is a callee that
    /// does not see the view struct ([`Self::is_widened`]), whose clause says less than its body, and
    /// `named` one whose clause goes through such a field itself ([`names_a_field`]).
    pub(super) fn behind_fields(
        &self,
        killed: &Place,
        widened: bool,
        named: bool,
        out: &mut Vec<Place>,
    ) {
        let at = walk(
            self.table,
            &crate::ties::root_ty(self.body, self.table, killed.local),
            &killed.steps,
        );
        if at.through {
            return;
        }
        let place = |n: usize| Place { local: killed.local, steps: killed.steps[..n].to_vec() };
        if let Some(n) = at.own {
            if at.field && !named && dz_check::ties::holds_mutable_view(self.table, &at.ty) {
                out.push(place(n).followed_by(&[Step::Elements, Step::Storage]));
            }
            return;
        }
        let whole = place(killed.steps.len());
        self.behind(whole, &at.ty, (at.kept, at.field, widened), 0, out);
    }

    /// [`Self::behind_fields`] of `place`, of type `ty`: whether it is `kept` in an optional or a
    /// container, is in a `field` of a view struct, and is of a callee that was `widened`.
    fn behind(
        &self,
        place: Place,
        ty: &Ty,
        (mut kept, field, widened): (bool, bool, bool),
        depth: usize,
        out: &mut Vec<Place>,
    ) {
        let mut ty = ty;
        while let Ty::Optional(inner) = ty {
            kept = true;
            ty = inner;
        }
        if !dz_check::ties::holds_mutable_view(self.table, ty) {
            return;
        }
        match ty {
            _ if holder(self.table, ty) => {
                if field {
                    out.push(place.followed_by(&[Step::Elements, Step::Storage]));
                }
            }
            Ty::Named { sym, args } if !kept => {
                let Some(s) = self.table.struct_sig(*sym).filter(|_| widened && depth < 6) else {
                    return;
                };
                for (f, t) in s.fields.iter().zip(self.table.field_types(*sym, args, &s.fields)) {
                    let at = place.followed_by(&[Step::Field(f.name.clone())]);
                    self.behind(at, &t, (false, true, true), depth + 1, out);
                }
            }
            // The place is the reference, and a kill of it is one of what it refers to.
            Ty::Ref { .. } | Ty::Slice { .. } if !kept => {
                if depth > 0 {
                    out.push(place);
                }
            }
            _ if field => out.push(place.followed_by(&[Step::Storage])),
            _ => {}
        }
    }

    /// The places a call that ends `killed` ends through the `&mut`s on the way there and under it, at any
    /// depth: `kills x[*]`, `x` a `&mut List<&mut []List<i32>>`, ends the lists that the slices kept in
    /// `x` are of, and what those own. A body may end all that its clause covers, so a caller takes all of
    /// it to be ended; but not what the fields of a view struct the clause stops at refer to, which it
    /// has to go through (T-1308), nor what a list in a field holds where the clause has `named` the
    /// list's memory by that field, `w.all@items` ([`names_a_field`]). False where the types do not
    /// say how the path goes on.
    pub(super) fn ended_through(&self, killed: &Place, named: bool, out: &mut Vec<Place>) -> bool {
        let mut ty = self.body.local(killed.local).ty.peeled_refs().clone();
        let mut at = vec![Origin::at(Place::local(killed.local))];
        let mut moved = false;
        // As `says_what_is_behind` has it: a view struct in a container is covered with what it holds.
        let within = holder(self.table, &ty);
        let mut kept = false;
        let steps = &killed.steps;
        for (i, step) in steps.iter().enumerate() {
            if !self.follow(&mut at, &mut ty, &mut moved) {
                return false;
            }
            let next = match step {
                Step::Field(_) if matches!(steps[i + 1..], [Step::Storage]) => None,
                Step::Storage => None,
                Step::Part(_) => continue,
                Step::Field(name) => {
                    let Some(next) = crate::ties::part_of(self.table, &ty, name) else {
                        return false;
                    };
                    Some(next)
                }
                Step::Elements | Step::Element(_) => {
                    let Some(next) = element_of(self.table, &ty) else { return false };
                    Some(next)
                }
            };
            match next {
                Some(next) => {
                    at = self.steps_on(&at, step);
                    kept = holder(self.table, &ty);
                    ty = next;
                }
                // Its own memory, and not the rest of it, where a field names it. Elsewhere a list of
                // `&mut List`s has one name for its memory and its elements', so one that a reference led
                // to is ended whole: `kills x[*]@items`, `x` a `&mut List<&mut List<List<i32>>>`. What the
                // elements refer to goes with them, as with `clear`.
                None => {
                    let own = walk(self.table, &self.body.local(killed.local).ty, steps);
                    let rest = if own.field { &steps[i..] } else { &[] };
                    if moved {
                        at.iter().filter(|o| !o.lender).for_each(|o| {
                            self.end_at(killed.local, o.target.followed_by(rest), out);
                        });
                    }
                    moved = false;
                    if named && own.field && own.own.is_some() {
                        return true;
                    }
                    break;
                }
            }
        }
        kept |= within || matches!(ty, Ty::Optional(_));
        self.all_under(killed.local, at, ty, (moved, !kept), 0, out);
        true
    }

    /// `at`, places of type `ty`, as where the value there is: past an optional, and past each `&mut`
    /// to what it refers to, which has `moved` it. False where only a `&` leads on.
    fn follow(&self, at: &mut Vec<Origin>, ty: &mut Ty, moved: &mut bool) -> bool {
        loop {
            match &*ty {
                Ty::Optional(inner) => *ty = (**inner).clone(),
                Ty::Ref { mutable, inner } => {
                    if !mutable {
                        return false;
                    }
                    *at = self.led_to_a(at, inner);
                    *moved = true;
                    *ty = (**inner).clone();
                }
                Ty::Slice { mutable, elem } => {
                    *at = self.led_to_a(at, elem);
                    *moved = true;
                    return *mutable;
                }
                _ => return true,
            }
        }
    }

    /// Where a `&mut` to a `wanted` kept at the places `at` leads. A view struct's fields are not told
    /// apart by what they view, so what can hold no `wanted` is left out: a `&mut List<&str>` does not
    /// lead into a `String` that another field is a view of.
    fn led_to_a(&self, at: &[Origin], wanted: &Ty) -> Vec<Origin> {
        let mut led = self.load(at);
        led.retain(|o| !self.never_in(wanted, o));
        led
    }

    fn steps_on(&self, at: &[Origin], step: &Step) -> Vec<Origin> {
        at.iter()
            .filter(|o| !o.lender)
            .map(|o| self.canonical(Origin::at(o.target.followed_by(std::slice::from_ref(step)))))
            .collect()
    }

    /// Puts `place` in `out`, unless it is the parameter `of`, or in it: the clause names that, and
    /// whoever gave it takes the same walk.
    fn end_at(&self, of: LocalId, place: Place, out: &mut Vec<Place>) {
        let place = self.canonical(Origin::at(place)).target;
        let own = place.local == of && (self.is_param(of) || place.steps.is_empty());
        if !own && !out.contains(&place) {
            out.push(place);
        }
    }

    /// Everything at the places `at`, of type `ty`, and behind the `&mut`s kept there: the places
    /// themselves where a reference has `moved` them, and with `stops`, not into a view struct here.
    fn all_under(
        &self,
        of: LocalId,
        mut at: Vec<Origin>,
        mut ty: Ty,
        (mut moved, stops): (bool, bool),
        depth: usize,
        out: &mut Vec<Place>,
    ) {
        if depth > 8 || !self.follow(&mut at, &mut ty, &mut moved) {
            return;
        }
        if moved {
            at.iter().filter(|o| !o.lender).for_each(|o| self.end_at(of, o.target.clone(), out));
        }
        if let Ty::Tuple(parts) = &ty {
            for (i, part) in parts.iter().enumerate() {
                let at = self.steps_on(&at, &Step::Field(i.to_string()));
                self.all_under(of, at, part.clone(), (moved, false), depth + 1, out);
            }
            return;
        }
        if let Ty::Named { sym, args } = &ty {
            let fields = self.table.struct_sig(*sym).filter(|_| self.table.is_view_struct(*sym));
            if let Some(s) = fields.filter(|_| !stops) {
                let types = self.table.field_types(*sym, args, &s.fields);
                for (f, t) in s.fields.iter().zip(types) {
                    if dz_check::ties::holds_mutable_view(self.table, &t) {
                        let at = self.steps_on(&at, &Step::Field(f.name.clone()));
                        self.all_under(of, at, t, (moved, false), depth + 1, out);
                    }
                }
                return;
            }
        }
        let contains = matches!(ty, Ty::Array { .. } | Ty::Slice { .. }) || holder(self.table, &ty);
        let goes_on =
            matches!(ty, Ty::Slice { .. }) || dz_check::ties::holds_mutable_view(self.table, &ty);
        if let Some(elem) = element_of(self.table, &ty).filter(|_| contains && goes_on) {
            let at = self.steps_on(&at, &Step::Elements);
            self.all_under(of, at, elem, (moved, false), depth + 1, out);
        }
    }

    /// Whether the callee takes the input at `root` as less than the view struct it is: a trait
    /// object, a type parameter whose bound may change it, a base, or by a function type. Its
    /// clause can name no field then, and `kills self` may be of what one refers to.
    pub(super) fn is_widened(&self, signature: &Signature, root: dz_check::ties::Root) -> bool {
        let imp = match signature.which {
            Which::Impl(at) => Some(&self.table.impls()[at as usize]),
            _ => None,
        };
        let owner = signature.owner;
        if owner.is_none() && imp.is_none() {
            return true;
        }
        let item = owner.and_then(|o| self.table.get(o));
        match root {
            dz_check::ties::Root::SelfValue if imp.is_some() => {
                imp.is_some_and(|i| self.sees_less(&i.self_ty))
            }
            dz_check::ties::Root::SelfValue => {
                signature.sig.dispatch != dz_ast::Dispatch::Static
                    || matches!(item, Some(ItemSig::Trait(_)))
            }
            dz_check::ties::Root::Param(i) => {
                let methods = |m: &HashMap<String, FnSig>| {
                    m.get(&signature.name).and_then(|m| m.params.get(i)).map(|p| p.ty.clone())
                };
                let declared = match (imp, item) {
                    (Some(imp), _) => methods(&imp.methods),
                    (_, Some(ItemSig::Fn(f))) => f.params.get(i).map(|p| p.ty.clone()),
                    (_, Some(ItemSig::Struct(s) | ItemSig::Trait(s))) => methods(&s.methods),
                    _ => None,
                };
                let given = || signature.sig.params.get(i).map(|p| p.ty.clone());
                declared.or_else(given).is_some_and(|t| self.sees_less(&t))
            }
            dz_check::ties::Root::Static(_) => false,
        }
    }

    /// Whether what is declared to take a `ty` may be given another type, whose methods it runs.
    fn sees_less(&self, ty: &Ty) -> bool {
        match ty.peeled_refs() {
            Ty::Param(p) => self.may_be_changed(p),
            Ty::Assoc(_) => true,
            Ty::Named { sym, .. } => {
                matches!(self.table.get(*sym), Some(ItemSig::Trait(_)))
                    || self.table.struct_sig(*sym).is_some_and(|s| s.polymorphic)
            }
            _ => false,
        }
    }

    /// Whether a bound of `p` has a method that says it ends something, which is then all that a
    /// function of a `T` knows how to end in one.
    pub(super) fn may_be_changed(&self, p: &ty::Param) -> bool {
        self.ends_by_a_bound(self.table.bounds_of(p), &Ty::Param(p.clone()))
    }

    /// [`Self::may_be_changed`] of the `bounds` of a type `of`.
    pub(super) fn ends_by_a_bound(&self, bounds: &[ty::TraitRef], of: &Ty) -> bool {
        self.table.trait_closure(bounds, of).iter().any(|r| match self.table.get(r.trait_sym) {
            Some(ItemSig::Trait(t)) => t.methods.values().any(|m| !m.kills.is_empty()),
            _ => false,
        })
    }

    /// Whether what is written at `place`, a value of type `written`, goes behind a `&mut` that has
    /// the name of its slot: `p = List<i32>()`, `p` the `&mut` in the optional `w.p`.
    pub(super) fn is_written_behind(&self, place: &Place, written: &Ty) -> bool {
        let at = walk(
            self.table,
            &crate::ties::root_ty(self.body, self.table, place.local),
            &place.steps,
        );
        at.field
            && at.kept
            && matches!(at.ty, Ty::Ref { mutable: true, .. } | Ty::Slice { mutable: true, .. })
            && at.ty != *written
            && !matches!(written, Ty::Optional(t) if **t == at.ty)
            && at.types.last() != Some(written)
    }
}
