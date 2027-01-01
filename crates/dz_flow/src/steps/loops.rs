//! `while`, `for` over each kind of thing, and what runs at the same time (spec §10.4, §22.3).

use dz_hir::ty::{TraitRef, Ty};
use dz_hir::{BlockId as HirBlock, ExprId, ExprKind, ForShape, LocalId};

use super::lower::{Dest, Exit, Loop, Lower, Place};
use super::{BlockId, Callee, Element, Ending, Made, NameId, Op, Path, Step, Terminator, Why};

/// The view that a loop has of the memory it walks, which is no call of the program's.
pub(super) const WALKS: &str = "walks";

/// What each pass of a `for` reaches.
struct Pass {
    at: Place,
    ty: Ty,
    /// Whether the pass is given it, rather than shown where it is.
    owned: bool,
}

/// A `for`, as its statement has it.
pub(super) struct ForStmt<'a> {
    pub bindings: &'a [Option<LocalId>],
    pub subject: ExprId,
    pub body: HirBlock,
    pub shape: ForShape,
    pub label: Option<u32>,
    pub parallel: bool,
    /// It walks one range of its passes, the others being walked by other threads: it is in a loop
    /// of `parallel: true` whose passes are the ranges (spec §22.3, D-0289).
    pub one_of: bool,
}

impl ForStmt<'_> {
    /// Whether its passes run beside one another.
    fn together(&self) -> bool {
        self.parallel && !self.one_of
    }
}

impl Lower<'_> {
    pub fn while_loop(&mut self, cond: ExprId, body: HirBlock, label: Option<u32>) {
        let (head, inside, after) = (self.new_block(), self.new_block(), self.new_block());
        let again = self.new_block();
        let temps = self.temps.len();
        let around = self.stmt_scope.min(self.scopes.len().saturating_sub(1));
        let held = |l: &Self| l.scopes.get(around).map_or(&[][..], |s| &s.exits[..]).to_vec();
        let before = held(self).len();
        self.open(Some(Loop { id: label, after, next: again, temps }));
        self.go(head);
        self.start(head);
        let mark = self.temps.len();
        self.open(None);
        let kind = &self.body.expr(cond).kind;
        let test = match kind {
            // A `loop`: only a `break` leaves it.
            ExprKind::Bool(true) => Terminator::Jump(inside),
            // `#for`: any number of passes, one for each field there may be.
            ExprKind::Fields { .. } => Terminator::Branch { on: None, yes: inside, no: after },
            _ => {
                let c = self.value(cond);
                Terminator::Branch { on: Some(c), yes: inside, no: after }
            }
        };
        self.flush(mark);
        // What the condition lends, and the guards its `or`s take, are there until it runs again,
        // or the block around the loop ends (spec §6.5, r505).
        let guards = self.scopes.pop().map(|s| s.exits).unwrap_or_default();
        if let Some(around) = self.scopes.get_mut(around) {
            around.exits.extend(guards);
        }
        let lent = held(self).split_off(before);
        self.end(test);
        self.start(inside);
        self.block_into(body, &Dest::None);
        self.go(again);
        self.start(again);
        self.leave_exits(&lent);
        self.go(head);
        self.scopes.pop();
        self.start(after);
    }

    /// `for`: a scope around it drops what its subject made once it is over.
    pub fn for_loop(&mut self, f: &ForStmt<'_>) {
        let mark = self.temps.len();
        self.open(None);
        self.for_in(f, mark);
        self.close();
    }

    fn for_in(&mut self, f: &ForStmt<'_>, mark: usize) {
        let body = self.body;
        let ty = self.ty(f.subject).clone();
        let kind = &body.expr(f.subject).kind;
        // `for i in a..b` counts, with nothing built.
        if let (Ty::Range(elem), ExprKind::Range { start, end, .. }, ForShape::Single) =
            (ty.peeled_refs(), kind, f.shape)
        {
            for bound in [start, end].into_iter().flatten() {
                let v = self.value(*bound);
                self.used(v);
            }
            self.keep_temps(mark);
            let elem = (**elem).clone();
            self.passes(f, |l, f| l.count(f.bindings.first().copied().flatten(), &elem));
            return;
        }
        let behind = matches!(ty, Ty::Ref { .. } | Ty::Ptr { .. });
        let looked = match &ty {
            Ty::Ptr { inner, .. } => inner.peeled_refs().clone(),
            t => t.peeled_refs().clone(),
        };
        let consuming = f.shape == ForShape::Consuming;
        match &looked {
            Ty::Range(elem) => {
                let elem = (**elem).clone();
                let v = self.value_as(f.subject, &looked, None);
                self.used(v);
                self.keep_temps(mark);
                self.passes(f, |l, f| {
                    let n = l.bare(elem.clone());
                    l.make(n, Made::Count, &[]);
                    let pass = Pass { at: Place::of(n), ty: elem.clone(), owned: false };
                    l.bind_pass(f, pass);
                });
            }
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) | Ty::Array { elem, .. } => {
                let elem = (**elem).clone();
                let is_array = matches!(looked, Ty::Array { .. });
                let at = if !is_array {
                    // A copy of it, which is the loop's own, whatever the body puts there.
                    let v = self.view_value(f.subject, None);
                    self.memory(Place::of(v), &looked).0
                } else if consuming && !behind {
                    // The loop is given the array, and each pass takes its element.
                    let to = self.bare(looked.clone());
                    let v = self.value_to(f.subject, Some(to));
                    self.store(to, v);
                    if let Some(s) = self.scopes.last_mut() {
                        s.exits.push(Exit::Rest(to));
                    }
                    Place::of(to)
                } else {
                    let p = self.place(f.subject);
                    let p = self.through(p, &ty).0;
                    if p.path.steps.iter().any(|s| matches!(s, Step::Deref | Step::Raw)) {
                        // It goes over the array it found, whatever the body then gives what it
                        // was found through (spec §10.4, r504).
                        let gives = |l: &LocalId| {
                            matches!(body.local(*l).ty, Ty::Ref { mutable: true, .. })
                        };
                        let mutable = f.bindings.iter().flatten().any(gives);
                        let of = Ty::reference(mutable, looked.clone());
                        let found = self.borrow(None, of, p.path, mutable);
                        Place::of(found).then(Step::Deref)
                    } else {
                        p
                    }
                };
                self.keep_temps(mark);
                self.passes(f, |l, f| {
                    // The number of a pass that runs beside others is no other's.
                    let element = match f.parallel {
                        true => {
                            let n = l.bare(Ty::Int(dz_hir::ty::IntTy::Usize));
                            l.make(n, Made::Count, &[]);
                            Element::Name { name: n, plus: 0 }
                        }
                        false => Element::Any,
                    };
                    let at = at.clone().then(Step::Element(element));
                    let pass = Pass { at, ty: elem.clone(), owned: consuming };
                    l.bind_pass(f, pass);
                });
            }
            Ty::Named { .. } | Ty::Param(_) | Ty::Assoc(_) => {
                self.iterator(f, &ty, &looked, mark);
            }
            _ => self.unknown("a `for` over what nothing walks"),
        }
    }

    /// One pass after another, `bind` making each one's bindings.
    fn passes(&mut self, f: &ForStmt<'_>, mut bind: impl FnMut(&mut Self, &ForStmt<'_>)) {
        self.together(f.together(), true, true);
        let start = self.block.filter(|_| f.together());
        let start = start.map(|b| (b, self.out.blocks[b.index()].instrs.len()));
        let before = start.map(|at| (at, std::mem::take(&mut self.captures)));
        let (head, inside, after) = (self.new_block(), self.new_block(), self.new_block());
        self.go(head);
        self.start(head);
        self.end(Terminator::Branch { on: None, yes: inside, no: after });
        self.start(inside);
        self.pass(f, head, after, &mut bind);
        self.go(head);
        self.start(after);
        if let Some((start, before)) = before {
            let of_the_passes = std::mem::replace(&mut self.captures, before);
            for n in &of_the_passes {
                self.end_name(*n, Ending::Gone);
            }
            self.captures_from(start, &of_the_passes);
        }
        self.together(f.together(), false, true);
    }

    /// A pass: its bindings are a scope inside the loop's, so a jump ends them as it does the
    /// body's locals.
    fn pass(
        &mut self,
        f: &ForStmt<'_>,
        next: BlockId,
        after: BlockId,
        bind: &mut dyn FnMut(&mut Self, &ForStmt<'_>),
    ) {
        let temps = self.temps.len();
        self.open(Some(Loop { id: f.label, after, next, temps }));
        self.open(None);
        bind(self, f);
        self.flush(temps);
        self.block_into(f.body, &Dest::None);
        self.close();
        self.scopes.pop();
    }

    fn together(&mut self, parallel: bool, begins: bool, passes: bool) {
        if parallel {
            self.op(Op::Parallel { begins, passes });
        }
    }

    /// A number the loop counts.
    fn count(&mut self, to: Option<LocalId>, ty: &Ty) {
        let Some(l) = to else { return };
        let n = self.local(l);
        let of = self.name_ty(n).clone();
        if of == *ty || !matches!(of, Ty::Ref { .. }) {
            self.make(n, Made::Count, &[]);
            self.holds(n);
            return;
        }
        let c = self.bare(ty.clone());
        self.make(c, Made::Count, &[]);
        self.bind(l, Place::of(c), ty, false);
    }

    fn iterator(&mut self, f: &ForStmt<'_>, ty: &Ty, walked: &Ty, mark: usize) {
        let lent = matches!(ty, Ty::Ref { .. } | Ty::Ptr { .. });
        // The loop's own, since `advance` changes it.
        let it = self.bare(walked.clone());
        let v = self.value_as(f.subject, walked, Some(it));
        self.store(it, v);
        if lent {
            // A copy of what is another's, which that one drops.
            self.out.names[it.index()].owns = false;
        }
        // It ends before what it walks, where that was made for the loop.
        self.keep_temps(mark);
        self.holds(it);
        if f.parallel {
            let of = self.borrow(None, Ty::reference(false, walked.clone()), Path::of(it), false);
            let count = Ty::Int(dz_hir::ty::IntTy::Usize);
            let n = self.bare(count.clone());
            self.call(Some(n), Callee::Loop("passes"), vec![of], Why::Loop);
            self.used(n);
            self.together(f.together(), true, true);
            self.open(None);
            let of = self.borrow(None, Ty::reference(false, walked.clone()), Path::of(it), false);
            let bounds = [self.literal(&count, None), self.literal(&count, None)];
            let part = self.bare(walked.clone());
            let args = vec![of, bounds[0], bounds[1]];
            self.call(Some(part), Callee::Loop("part"), args, Why::Loop);
            self.holds(part);
            self.walk(f, part, walked);
            self.close();
            self.together(f.together(), false, true);
        } else {
            self.walk(f, it, walked);
        }
    }

    /// `valid`, `get` and `advance` of `it`, pass after pass.
    fn walk(&mut self, f: &ForStmt<'_>, it: NameId, walked: &Ty) {
        let item = self.item_of(f, walked);
        let (head, inside) = (self.new_block(), self.new_block());
        let (next, after) = (self.new_block(), self.new_block());
        let shared = Ty::reference(false, walked.clone());
        // An iterator that finds its place anew at each pass, by a number, still walks the memory
        // that its tie names, and a pass that moves it ends the loop (spec §6.7).
        let walks = self.walks_by_a_tie(walked).then(|| {
            let of = self.borrow(None, shared.clone(), Path::of(it), false);
            let to = self.bare(Ty::reference(false, Ty::Void));
            self.call(Some(to), Callee::Loop(WALKS), vec![of], Why::Loop);
            to
        });
        self.go(head);
        self.start(head);
        let of = self.borrow(None, shared.clone(), Path::of(it), false);
        let more = self.bare(Ty::Bool);
        self.call(Some(more), Callee::Loop("valid"), vec![of], Why::Loop);
        self.end(Terminator::Branch { on: Some(more), yes: inside, no: after });
        self.start(inside);
        self.pass(f, next, after, &mut |l, f| {
            let of = l.borrow(None, Ty::reference(true, walked.clone()), Path::of(it), true);
            let whole = match f.bindings {
                [Some(b)] if l.body.local(*b).ty == item && f.shape != ForShape::Tuple => Some(*b),
                _ => None,
            };
            if let Some(b) = whole {
                let n = l.local(b);
                l.call(Some(n), Callee::Loop("get"), vec![of], Why::Loop);
                l.holds(n);
                return;
            }
            let n = l.bare(item.clone());
            l.call(Some(n), Callee::Loop("get"), vec![of], Why::Loop);
            l.holds(n);
            // What `get` hands out by value is the pass's own.
            let owned = !matches!(item, Ty::Ref { .. });
            l.bind_pass(f, Pass { at: Place::of(n), ty: item.clone(), owned });
        });
        self.go(next);
        self.start(next);
        if let Some(walks) = walks {
            self.used(walks);
        }
        let of = self.borrow(None, Ty::reference(true, walked.clone()), Path::of(it), true);
        self.call(None, Callee::Loop("advance"), vec![of], Why::Loop);
        self.go(head);
        self.start(after);
    }

    /// Whether a tie of `t`, or of an iterator in it, names memory past the field it starts at:
    /// `tie @items = m_map@items`. Of any other the fields refer to that memory themselves.
    fn walks_by_a_tie(&self, t: &Ty) -> bool {
        self.ties_past_a_field(t, 0)
    }

    fn ties_past_a_field(&self, t: &Ty, depth: usize) -> bool {
        let Ty::Named { sym, args } = t else { return false };
        let Some(s) = self.table.struct_sig(*sym).filter(|_| depth < 8) else { return false };
        self.table.is_view_struct(*sym)
            && (dz_check::ties::tie_decls(self.table, *sym)
                .iter()
                .any(|t| t.paths.iter().any(|p| !p.steps.is_empty()))
                || (self.table.field_types(*sym, args, &s.fields).iter())
                    .any(|f| self.ties_past_a_field(f, depth + 1)))
    }

    /// What the iterator's `get` gives.
    fn item_of(&mut self, f: &ForStmt<'_>, walked: &Ty) -> Ty {
        let found = self.res.lookup(self.res.prelude, "Iterate").and_then(|trait_sym| {
            let of = TraitRef { trait_sym, args: Vec::new(), span: self.at.0 };
            self.table.trait_method(&of, walked, "get")
        });
        if let Some(sig) = found {
            return sig.ret;
        }
        let bound = f.bindings.last().copied().flatten();
        bound.map_or(Ty::Error, |b| self.body.local(b).ty.clone())
    }

    /// The top of a pass: the count `indexed()` keeps, then the element, whole or taken apart.
    fn bind_pass(&mut self, f: &ForStmt<'_>, pass: Pass) {
        let elements = match f.shape {
            ForShape::Indexed => {
                let usize = Ty::Int(dz_hir::ty::IntTy::Usize);
                self.count(f.bindings.first().copied().flatten(), &usize);
                &f.bindings[1.min(f.bindings.len())..]
            }
            ForShape::Single | ForShape::Tuple | ForShape::Consuming => f.bindings,
        };
        let apart =
            f.shape == ForShape::Tuple || (f.shape == ForShape::Consuming && f.bindings.len() > 1);
        if !apart {
            self.element_of_pass(elements.first().copied().flatten(), pass);
            return;
        }
        let through = matches!(pass.ty, Ty::Ref { .. });
        let (at, whole) = self.through(pass.at.clone(), &pass.ty);
        let Ty::Tuple(parts) = whole else {
            self.unknown("a `for` that takes apart what is no tuple");
            return;
        };
        for (i, ty) in parts.into_iter().enumerate() {
            let part =
                Pass { at: at.clone().then(Step::Part(i)), ty, owned: pass.owned && !through };
            self.element_of_pass(elements.get(i).copied().flatten(), part);
        }
    }

    fn element_of_pass(&mut self, to: Option<LocalId>, pass: Pass) {
        match to {
            Some(l) => self.bind(l, pass.at, &pass.ty, pass.owned),
            // One the pass is given, and no name takes, is dropped at once.
            None if pass.owned && self.owns(&pass.ty) => {
                self.op(Op::End { place: pass.at.path, how: Ending::Drop, maybe: false });
            }
            None => {}
        }
    }

    /// `parallel { … }`: every argument of every call first, in order; then the calls run at
    /// the same time.
    pub fn parallel(&mut self, calls: &[ExprId], results: &[Option<LocalId>]) {
        let mut ready = Vec::new();
        for (i, &e) in calls.iter().enumerate() {
            let result = results.get(i).copied().flatten();
            match &self.body.expr(e).kind {
                ExprKind::Call { callee, args } => {
                    let at = (self.body.expr(e).span, super::Origin::Expr(e));
                    let call = self.at(at.0, at.1, |l| l.prepared(e, callee, args));
                    ready.push((at, call, result));
                }
                _ => {
                    self.value(e);
                }
            }
        }
        self.together(true, true, false);
        for (at, call, result) in ready {
            self.at(at.0, at.1, |l| match result {
                Some(r) => {
                    let n = l.local(r);
                    let to = l.name_ty(n).clone();
                    let (v, ty) = l.run(call, Some(n));
                    let v = l.coerce(v, &ty, &to, Some(n));
                    l.store(n, v);
                    l.holds(n);
                }
                None => {
                    l.run(call, None);
                }
            });
        }
        self.together(true, false, false);
    }
}
