//! Which `Rc` values each function may write, worked out over the whole program (spec §14.5,
//! §22.4, T-0544).
//!
//! Any two `Rc<T>`s may hold one value, so a body takes the value of every `Rc<T>` it reaches
//! as one place. A caller cannot tell from a signature whether a call writes that place: a
//! callee lent a handle only through `&` may still clone it and write through the clone, or
//! reach another handle through a `#[thread_local]` static. So, as D-0154 does for which
//! counts are atomic, the compiler finds it from the bodies: a function writes the value of
//! an `Rc<T>` when its body takes a writable reference to one, through any handle, or when
//! something it calls, drops, or is given to call does. Nothing is written in a signature.
//!
//! What a call writes is then a fact about the callee's body, not its signature, so a body's
//! findings depend on the bodies it calls: [`RcWrites::fingerprint`] goes into the cache key
//! of every body (`crate::cache`).
//!
//! `std`'s bodies write none: its generic code cannot open a caller's `T`, and `Rc`'s and
//! `Weak`'s own methods only count owners. A function value `std` is given to call is the
//! caller's to count, as any function value given to a call is.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use dz_check::TypeTable;
use dz_hir::ty::{assignable, Ty};
use dz_hir::{Body, BodyOwner, Callee, ExprId, ExprKind, Hir, LocalId};
use dz_resolve::{Resolution, SymbolId};

use crate::births::{BirthSet, Births};

/// The `Rc` values a function may write: each as the `Rc<T>` every handle of that value's
/// type stands for, with the birthplaces of the handles it writes through (T-0543), or
/// `every` when one of them cannot be named (a type parameter's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Writes {
    pub every: bool,
    pub rcs: Vec<(Ty, BirthSet)>,
}

impl Writes {
    pub fn is_empty(&self) -> bool {
        !self.every && self.rcs.is_empty()
    }

    /// Add `other`, saying whether anything was new.
    fn add(&mut self, other: &Writes) -> bool {
        let mut changed = false;
        if other.every && !self.every {
            self.every = true;
            changed = true;
        }
        for (rc, births) in &other.rcs {
            changed |= self.add_rc(rc, births);
        }
        changed
    }

    fn add_rc(&mut self, rc: &Ty, births: &BirthSet) -> bool {
        match self.rcs.iter_mut().find(|(t, _)| t == rc) {
            Some((_, had)) => had.union(births),
            None => {
                self.rcs.push((rc.clone(), births.clone()));
                true
            }
        }
    }
}

/// What one function or closure is made of, for the fixpoint.
#[derive(Default)]
struct Node {
    /// Written in the body itself.
    direct: Writes,
    /// The bodies it calls, or is given to call, by name.
    calls: Vec<BodyOwner>,
    /// The types of the function values it calls that no caller accounts for: any function
    /// made into a value of a type that fits may be the one called.
    values: Vec<Ty>,
    /// The types whose `drop` it may run.
    drops: Vec<SymbolId>,
}

/// Every function's [`Writes`], for the calls a body makes.
#[derive(Clone, Debug, Default)]
pub struct RcWrites {
    by_owner: HashMap<BodyOwner, Writes>,
    /// What each function made into a value, and each closure, writes, with the type it was
    /// made as: a call through a function value no caller accounts for may run any of them
    /// whose type fits the value's.
    made: Vec<(Ty, Writes)>,
    /// Every body's owner by method name, for a call that may run any method of that name.
    by_method: HashMap<String, Vec<BodyOwner>>,
    /// Every body of the program outside `std`.
    owners: HashSet<BodyOwner>,
    /// Where each handle may have been made (T-0543).
    pub births: Births,
}

impl RcWrites {
    pub fn of(hir: &Hir, table: &TypeTable, res: &Resolution) -> RcWrites {
        let prelude = crate::prelude_files(res);
        let rc_sym = res.lookup(res.prelude, "Rc");
        let births = Births::of(hir, table, res);
        let mut by_method: HashMap<String, Vec<BodyOwner>> = HashMap::new();
        let mut owners: HashSet<BodyOwner> = HashSet::new();
        let mut droppers: HashSet<SymbolId> = HashSet::new();
        let mut program: Vec<&Body> = Vec::new();
        for (_, top) in hir.bodies() {
            if prelude.contains(&top.file) {
                continue;
            }
            for body in top.with_closures() {
                owners.insert(body.owner.clone());
                match &body.owner {
                    BodyOwner::Method { name, .. } | BodyOwner::ImplMethod { name, .. } => {
                        by_method.entry(name.clone()).or_default().push(body.owner.clone());
                    }
                    BodyOwner::Drop(sym) => {
                        droppers.insert(*sym);
                    }
                    _ => {}
                }
                program.push(body);
            }
        }
        let names = Names { table, owners: &owners, by_method: &by_method };
        let mut nodes: Vec<(BodyOwner, Node)> = Vec::new();
        let mut made_values: Vec<(BodyOwner, Ty)> = Vec::new();
        for body in &program {
            let mut node = Node::default();
            for (guarded, rc) in guard_writes(body, table, rc_sym) {
                let ExprKind::Guarded { guard, .. } = body.expr(guarded).kind else { continue };
                match rc {
                    Some(rc) if !rc.has_params() => {
                        node.direct.add_rc(&rc, &births.local(body, guard));
                    }
                    _ => node.direct.every = true,
                }
            }
            let in_closure = matches!(body.owner, BodyOwner::Closure { .. });
            for e in &body.exprs {
                match &e.kind {
                    ExprKind::Call { callee, args } => {
                        match callee {
                            Callee::Value(f) => match value_called(body, *f, in_closure) {
                                Called::Body(o) => node.calls.push(o),
                                Called::Accounted => {}
                                Called::Any(ty) => node.values.push(ty),
                            },
                            c => node.calls.extend(names.callee(c)),
                        }
                        // A function value given to a call may be called there: the callee
                        // counts a call through its parameter as its caller's (T-0544).
                        for a in args {
                            match value_given(body, *a, in_closure) {
                                Some(Called::Body(o)) => node.calls.push(o),
                                Some(Called::Any(ty)) => node.values.push(ty),
                                _ => {}
                            }
                        }
                    }
                    ExprKind::FnItem { sym, .. } => {
                        made_values.push((BodyOwner::Fn(*sym), e.ty.clone()));
                    }
                    ExprKind::MethodItem { owner, name, .. } => {
                        for o in names.method(*owner, name) {
                            made_values.push((o, e.ty.clone()));
                        }
                    }
                    ExprKind::Closure { index, .. } => {
                        let parent = Box::new(body.owner.clone());
                        made_values
                            .push((BodyOwner::Closure { parent, index: *index }, e.ty.clone()));
                    }
                    _ => {}
                }
            }
            if !droppers.is_empty() {
                let mut seen = HashSet::new();
                let mut found = Vec::new();
                let tys = body.locals.iter().map(|l| &l.ty).chain(body.exprs.iter().map(|e| &e.ty));
                for ty in tys {
                    drops_in(table, ty, &droppers, &mut seen, &mut found);
                }
                node.drops = found;
            }
            nodes.push((body.owner.clone(), node));
        }
        // The fixpoint: each function writes what it writes itself and what everything it
        // may run writes. Every set only grows, and is bounded by the program's `Rc` types.
        let mut by_owner: HashMap<BodyOwner, Writes> =
            nodes.iter().map(|(o, n)| (o.clone(), n.direct.clone())).collect();
        loop {
            let mut changed = false;
            for (owner, node) in &nodes {
                let mut more = Writes::default();
                for c in &node.calls {
                    if let Some(w) = by_owner.get(c) {
                        more.add(w);
                    }
                }
                for d in &node.drops {
                    if let Some(w) = by_owner.get(&BodyOwner::Drop(*d)) {
                        more.add(w);
                    }
                }
                for ty in &node.values {
                    for (o, made) in &made_values {
                        if fits(ty, made) {
                            if let Some(w) = by_owner.get(o) {
                                more.add(w);
                            }
                        }
                    }
                }
                if let Some(w) = by_owner.get_mut(owner) {
                    changed |= w.add(&more);
                }
            }
            if !changed {
                break;
            }
        }
        by_owner.retain(|_, w| !w.is_empty());
        let made = made_values
            .into_iter()
            .filter_map(|(o, ty)| Some((ty, by_owner.get(&o)?.clone())))
            .collect();
        RcWrites { by_owner, made, by_method, owners, births }
    }

    /// What the call `callee(args)` in `body` may write, through the bodies it runs and the
    /// function values it is given. A call through `body`'s own parameter is its caller's to
    /// count, and writes nothing here.
    pub fn call(&self, table: &TypeTable, body: &Body, callee: &Callee, args: &[ExprId]) -> Writes {
        let mut out = Writes::default();
        if self.by_owner.is_empty() {
            return out;
        }
        let in_closure = matches!(body.owner, BodyOwner::Closure { .. });
        let names = Names { table, owners: &self.owners, by_method: &self.by_method };
        let mut add = |this: &Self, called: Called| match called {
            Called::Body(o) => {
                if let Some(w) = this.by_owner.get(&o) {
                    out.add(w);
                }
            }
            Called::Accounted => {}
            Called::Any(ty) => {
                for (made, w) in &this.made {
                    if fits(&ty, made) {
                        out.add(w);
                    }
                }
            }
        };
        match callee {
            Callee::Value(f) => add(self, value_called(body, *f, in_closure)),
            c => {
                for o in names.callee(c) {
                    add(self, Called::Body(o));
                }
            }
        }
        for a in args {
            if let Some(c) = value_given(body, *a, in_closure) {
                add(self, c);
            }
        }
        out
    }

    /// Whether any function writes an `Rc`'s value at all: nothing else need be asked then.
    pub fn is_empty(&self) -> bool {
        self.by_owner.is_empty()
    }

    /// What decides every answer, for a cache of body findings: two programs with the same
    /// fingerprint answer every call alike.
    pub fn fingerprint(&self) -> u64 {
        let mut lines: Vec<String> =
            self.by_owner.iter().map(|(o, w)| format!("{o:?}={w:?}")).collect();
        lines.sort();
        lines.push(format!("made={:?}", self.made));
        lines.push(format!("births={}", self.births.fingerprint()));
        let mut h = std::collections::hash_map::DefaultHasher::new();
        lines.hash(&mut h);
        h.finish()
    }
}

/// What a call through a function value may run.
enum Called {
    Body(BodyOwner),
    /// A parameter of the function the call is in: its callers count what they give it.
    Accounted,
    /// Any function made into a value whose type fits this one, the value's.
    Any(Ty),
}

/// The function a call through `f` runs, as far as `body` can tell.
fn value_called(body: &Body, f: ExprId, in_closure: bool) -> Called {
    let f = unwrap(body, f);
    match &body.expr(f).kind {
        ExprKind::FnItem { sym, .. } => Called::Body(BodyOwner::Fn(*sym)),
        ExprKind::Closure { index, .. } => {
            Called::Body(BodyOwner::Closure { parent: Box::new(body.owner.clone()), index: *index })
        }
        // A closure's first parameters are its captures, given by whoever made it, not by
        // whoever calls it: only a function's own parameters are its callers' to count.
        ExprKind::Local(l) if !in_closure && body.params.contains(l) => Called::Accounted,
        _ => Called::Any(body.ty(f).clone()),
    }
}

/// The function an argument hands a call, if it is a function value.
fn value_given(body: &Body, a: ExprId, in_closure: bool) -> Option<Called> {
    let a = unwrap(body, a);
    let e = body.expr(a);
    match &e.kind {
        ExprKind::FnItem { .. } | ExprKind::Closure { .. } => {
            Some(value_called(body, a, in_closure))
        }
        ExprKind::MethodItem { .. } => Some(Called::Any(e.ty.clone())),
        _ if holds_function(&e.ty) => Some(value_called(body, a, in_closure)),
        _ => None,
    }
}

/// Whether a function made into a value of type `made` may be the one a value of type
/// `called` holds. A function is stored only where its type fits (§8.1): its parameters the
/// same, and its result assignable. What the types promise besides, `kills`, `lends`,
/// `#[main_thread]` or `view`, is left out, since it can only widen what fits. A type the
/// check cannot read fits anything.
fn fits(called: &Ty, made: &Ty) -> bool {
    let called = match called {
        Ty::Ref { inner, .. } => &**inner,
        t => t,
    };
    match (called, made) {
        (Ty::Fn { params: p1, ret: r1, .. }, Ty::Fn { params: p2, ret: r2, .. }) => {
            if called.has_params() || made.has_params() {
                return true;
            }
            p1.len() == p2.len()
                && p1.iter().zip(p2).all(|(a, b)| assignable(a, b) && assignable(b, a))
                && assignable(r1, r2)
        }
        _ => true,
    }
}

/// Whether a value of `ty` is or holds a function to call: a `fn` or `view fn`, or a
/// reference to one. What a struct holding one does with it is a call through a value
/// elsewhere, which counts every function made into one.
fn holds_function(ty: &Ty) -> bool {
    match ty {
        Ty::Fn { .. } => true,
        Ty::Ref { inner, .. } => holds_function(inner),
        _ => false,
    }
}

fn unwrap(body: &Body, mut e: ExprId) -> ExprId {
    while let ExprKind::Move(inner) = body.expr(e).kind {
        e = inner;
    }
    e
}

/// The bodies a call by name may run: a free function's, a constructor's, a method's and
/// every override of it, or, where the method is a trait's or not found, every method of
/// that name.
struct Names<'a> {
    table: &'a TypeTable,
    owners: &'a HashSet<BodyOwner>,
    by_method: &'a HashMap<String, Vec<BodyOwner>>,
}

impl Names<'_> {
    fn callee(&self, callee: &Callee) -> Vec<BodyOwner> {
        match callee {
            Callee::Fn { sym, .. } => vec![BodyOwner::Fn(*sym)],
            Callee::Ctor { owner, index } => vec![BodyOwner::Ctor { owner: *owner, index: *index }],
            Callee::Method { owner, name, .. } | Callee::BaseMethod { owner, name, .. } => {
                self.method(*owner, name)
            }
            Callee::Assoc { owner, name, .. } => self.method(*owner, name),
            Callee::TraitFn { name, .. } => self.by_method.get(name).cloned().unwrap_or_default(),
            Callee::Value(_) => Vec::new(),
        }
    }

    fn method(&self, owner: SymbolId, name: &str) -> Vec<BodyOwner> {
        let own = BodyOwner::Method { owner, name: name.to_owned() };
        // A trait's method, or one this program did not write: every method of the name
        // stands in for it, whichever implementation runs.
        if !self.owners.contains(&own) {
            return self.by_method.get(name).cloned().unwrap_or_default();
        }
        let mut out = vec![own];
        for (d, _) in self.table.derived_from(owner) {
            out.push(BodyOwner::Method { owner: d, name: name.to_owned() });
        }
        out
    }
}

/// The types among `ty`'s parts whose `drop` is one of `droppers`: what dropping a value of
/// `ty` may run. A type argument counts as a part, since a container drops its elements.
fn drops_in(
    table: &TypeTable,
    ty: &Ty,
    droppers: &HashSet<SymbolId>,
    seen: &mut HashSet<SymbolId>,
    found: &mut Vec<SymbolId>,
) {
    match ty {
        Ty::OwnPtr { inner, .. } | Ty::Optional(inner) | Ty::Fallible(inner) => {
            drops_in(table, inner, droppers, seen, found)
        }
        Ty::Array { elem, .. } => drops_in(table, elem, droppers, seen, found),
        Ty::Tuple(parts) => {
            for p in parts {
                drops_in(table, p, droppers, seen, found);
            }
        }
        Ty::Named { sym, args } => {
            for a in args {
                drops_in(table, a, droppers, seen, found);
            }
            if !seen.insert(*sym) {
                return;
            }
            let mut syms = vec![*sym];
            syms.extend(table.derived_from(*sym).into_iter().map(|(d, _)| d));
            for s in syms {
                if droppers.contains(&s) && !found.contains(&s) {
                    found.push(s);
                }
                if let Some(sig) = table.struct_sig(s) {
                    for f in &sig.fields {
                        drops_in(table, &f.ty, droppers, seen, found);
                    }
                }
            }
        }
        _ => {}
    }
}

/// The `Guarded` nodes of `body` through which it may write the value of an `Rc`, each with
/// the `Rc<T>` that value is of: `None` when the target's type cannot be read. An `if let`
/// whose binding is a copy or a `&`, and an `or` read as a value or through `&`, only read;
/// any other use of a writable target is taken to write.
pub fn guard_writes(
    body: &Body,
    table: &TypeTable,
    rc_sym: Option<SymbolId>,
) -> Vec<(ExprId, Option<Ty>)> {
    let Some(rc_sym) = rc_sym else { return Vec::new() };
    let mut reads: HashSet<ExprId> = HashSet::new();
    for e in &body.exprs {
        match &e.kind {
            ExprKind::IfLet { binding, operand, .. } if !writable(&body.local(*binding).ty) => {
                reads.insert(unwrap(body, *operand));
            }
            ExprKind::Or { operand, .. } if !writable(&e.ty) => {
                reads.insert(unwrap(body, *operand));
            }
            _ => {}
        }
    }
    // An `or` that gives a `&mut`, because its handle is in a writable place (§14.5), only
    // reads the value when nothing writes through what it gives: `(me.breed or
    // unreachable).erratic` (T-0561).
    let parent = parents(body);
    for (i, e) in body.exprs.iter().enumerate() {
        if let ExprKind::Or { operand, .. } = &e.kind {
            if writable(&e.ty) && only_read(body, table, &parent, ExprId(i as u32), 0) {
                reads.insert(unwrap(body, *operand));
            }
        }
    }
    let mut out = Vec::new();
    for (i, e) in body.exprs.iter().enumerate() {
        let id = ExprId(i as u32);
        let ExprKind::Guarded { guard, .. } = &e.kind else { continue };
        let Ty::Ptr { mutable: true, inner } = &e.ty else { continue };
        let is_rc = matches!(&body.local(*guard).ty, Ty::Named { sym, .. } if *sym == rc_sym);
        if !is_rc || reads.contains(&id) {
            continue;
        }
        let rc = match &**inner {
            Ty::Error => None,
            t => Some(Ty::Named { sym: rc_sym, args: vec![t.clone()] }),
        };
        out.push((id, rc));
    }
    out
}

/// What holds each expression of `body`.
fn parents(body: &Body) -> HashMap<ExprId, ExprId> {
    let mut parent = HashMap::new();
    for i in 0..body.exprs.len() as u32 {
        for c in crate::release::children(body, ExprId(i)) {
            parent.insert(c, ExprId(i));
        }
    }
    parent
}

/// Whether the reference `e` gives is only read through: each use, up through the fields,
/// parts, elements and dereferences of what it refers to, reads a value, compares or
/// computes with it, or borrows it `&`. A `&mut` taken, an assignment, a method called
/// on it, a call it is passed to by reference, or anything else is taken as a write, as
/// every such `or` was before.
fn only_read(
    body: &Body,
    table: &TypeTable,
    parent: &HashMap<ExprId, ExprId>,
    e: ExprId,
    depth: u32,
) -> bool {
    let mut cur = e;
    loop {
        let Some(&p) = parent.get(&cur) else {
            return body.stmts.iter().any(|s| match &s.kind {
                // `let b = me.breed or unreachable`: a `&mut` local, only read where each of
                // its uses is.
                dz_hir::StmtKind::Let { init: Some(init), local } if *init == cur => match local {
                    Some(l) if writable(&body.local(*l).ty) => {
                        depth < 4 && local_only_read(body, table, parent, *l, depth + 1)
                    }
                    _ => true,
                },
                dz_hir::StmtKind::Assign { value, .. } if *value == cur => !writable(body.ty(cur)),
                dz_hir::StmtKind::Expr(x) => *x == cur,
                _ => false,
            });
        };
        match &body.expr(p).kind {
            ExprKind::Field { base, .. }
            | ExprKind::TupleIndex { base, .. }
            | ExprKind::Index { base, .. }
                if *base == cur =>
            {
                cur = p;
            }
            ExprKind::Deref(_) => cur = p,
            // The index, not the base: a number.
            ExprKind::Index { .. } => return true,
            ExprKind::Ref { mutable, .. } => return !mutable,
            ExprKind::Unary { .. } | ExprKind::Binary { .. } | ExprKind::Formatted { .. } => {
                return !writable(body.ty(cur));
            }
            // Bound by value, or as `&`: `if let (from, to) = (b or unreachable).arrows`.
            ExprKind::IfLet { binding, operand, .. } if *operand == cur => {
                return !writable(&body.local(*binding).ty);
            }
            // An argument a `&` parameter takes, or a value that refers to nothing.
            ExprKind::Call { callee, args } => {
                let recv = matches!(callee, Callee::Method { recv, .. } if *recv == cur);
                let Some(i) = args.iter().position(|a| *a == cur).filter(|_| !recv) else {
                    return false;
                };
                let lent_to_read = param_ty(table, callee, i)
                    .is_some_and(|t| matches!(t, Ty::Ref { mutable: false, .. }));
                return lent_to_read || !writable(body.ty(cur));
            }
            _ => return false,
        }
    }
}

/// The type of the parameter a call's argument `i` is given to, when the callee is one the
/// table knows.
fn param_ty<'t>(table: &'t TypeTable, callee: &Callee, i: usize) -> Option<&'t Ty> {
    let sig = match callee {
        Callee::Fn { sym, .. } => match table.get(*sym)? {
            dz_check::ItemSig::Fn(sig) => sig,
            _ => return None,
        },
        Callee::Method { owner, name, .. }
        | Callee::BaseMethod { owner, name, .. }
        | Callee::Assoc { owner, name, .. } => table.methods_sig(*owner)?.methods.get(name)?,
        _ => return None,
    };
    sig.params.get(i).map(|p| &p.ty)
}

/// Whether every use of the local `l` only reads through it; assigning it again counts as a
/// write, as any use the walk does not know does.
fn local_only_read(
    body: &Body,
    table: &TypeTable,
    parent: &HashMap<ExprId, ExprId>,
    l: LocalId,
    depth: u32,
) -> bool {
    body.exprs.iter().enumerate().all(|(i, e)| {
        !matches!(e.kind, ExprKind::Local(x) if x == l)
            || only_read(body, table, parent, ExprId(i as u32), depth)
    })
}

/// Whether a binding or a value of `ty` can write what it was read from.
fn writable(ty: &Ty) -> bool {
    matches!(ty, Ty::Ref { mutable: true, .. } | Ty::Ptr { mutable: true, .. })
}
