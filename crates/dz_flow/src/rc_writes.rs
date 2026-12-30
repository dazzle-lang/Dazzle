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
//! `std`'s bodies write none of their own: its generic code cannot open a caller's `T`, and
//! `Rc`'s and `Weak`'s own methods only count owners. But it runs what the program wrote for
//! that `T`: `ds.clear()` its `drop`, `ks.contains(&k)` its `eq` ([`Ops`], T-0795, T-0796). What
//! runs with no call written, a `for`'s iterator and a default, is [`crate::implicit`]'s. A
//! function value `std` is given to call is the caller's to count, as any function value
//! given to a call is.
//!
//! **C is code with no body here.** A call into C or C++ may write any of the library's globals, and
//! may run any function it was given, then or by an earlier call, so what each function given to a
//! plain function type writes is written at every such call (T-1146).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};

use dz_check::{ItemSig, TypeTable};
use dz_hir::ty::{assignable, FnKills, Ty};
use dz_hir::{Body, BodyOwner, Callee, ExprId, ExprKind, Hir, LocalId, StmtId, StmtKind};
use dz_resolve::{Resolution, SymbolId, SymbolKind};
use dz_span::share::on_each;

use crate::births::{BirthSet, Births};
use crate::drop_points::DropPoints;
use crate::implicit::{self, Built, Defaults};
use crate::thread_reads::ThreadReads;
use crate::ties::Step;

/// The `Rc` values a function may write: each as the `Rc<T>` every handle of that value's
/// type stands for, with the birthplaces of the handles it writes through (T-0543), or
/// `every` when one of them cannot be named (a type parameter's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Writes {
    pub every: bool,
    pub rcs: Vec<(Ty, BirthSet)>,
    /// What it frees or moves of those values, by its path in the value: `names` for
    /// `w.names = List<String>()`, the empty path for a value replaced whole (D-0185).
    pub frees: Vec<(Ty, BirthSet, Vec<Step>)>,
    /// The `Rc` types whose values it opens, to read or to write: a function given a handle of
    /// any other can take no view through it (T-0817).
    opens: Vec<Ty>,
    /// It opens an `Rc` of a type parameter.
    opens_any: bool,
    /// It may call into C or C++, which may write the library's own globals (T-1146).
    pub into_c: bool,
    /// The `Rc` types of which it may replace a handle that is not in a local of its own, `t.next =
    /// null` or `self.texture = other`: no clause says it, since that is no kill. Worked out by
    /// [`RcWrites::of_handles`] alone, for the guards that are left out (T-1365).
    replaces: Vec<Ty>,
    /// It may replace one of a type it cannot name.
    replaces_any: bool,
}

/// How long a path in [`Writes::frees`] is kept, and how many for one type: a shorter path, and
/// the empty one, say more is freed.
const FREED_STEPS: usize = 6;
const FREED_PATHS: usize = 24;

impl Writes {
    /// Of which `Rc`s it ends what is in the value; none where it is not known.
    pub(crate) fn ends(&self) -> Option<impl Iterator<Item = &Ty>> {
        (!self.every).then(|| self.frees.iter().map(|(t, ..)| t))
    }

    /// Whether it writes no `Rc`'s value.
    pub fn is_empty(&self) -> bool {
        !self.every && self.rcs.is_empty()
    }

    /// Whether it may take a view into the value of an `Rc` that `held` may share one with.
    pub fn opens(&self, table: &TypeTable, held: &Ty) -> bool {
        self.opens_any || self.opens.iter().any(|t| table.handles_meet(t, held))
    }

    /// Whether it may replace a handle of the type `held`, one its caller lent or that it reaches
    /// some other way.
    pub fn replaces(&self, table: &TypeTable, held: &Ty) -> bool {
        self.replaces_any || self.replaces.iter().any(|t| table.handles_meet(t, held))
    }

    fn add_replaced(&mut self, rcs: &[Ty], any: bool) {
        self.replaces_any |= any;
        for t in rcs {
            if !self.replaces.contains(t) {
                self.replaces.push(t.clone());
            }
        }
    }

    fn add_opened(&mut self, rc: &Ty) -> bool {
        let new = !self.opens.contains(rc);
        if new {
            self.opens.push(rc.clone());
        }
        new
    }

    fn add_freed(&mut self, rc: &Ty, births: &BirthSet, path: &[Step]) -> bool {
        // One already there frees this too.
        let over = |p: &[Step]| p.len() <= path.len() && p.iter().zip(path).all(|(a, b)| a == b);
        for (t, had, p) in &mut self.frees {
            if t == rc && over(p) {
                return had.union(births);
            }
        }
        if self.frees.iter().filter(|(t, ..)| t == rc).count() < FREED_PATHS {
            self.frees.push((rc.clone(), births.clone(), path.to_vec()));
            return true;
        }
        let mut all = births.clone();
        self.frees.retain(|(t, had, _)| {
            if t == rc {
                all.union(had);
            }
            t != rc
        });
        self.frees.push((rc.clone(), all, Vec::new()));
        true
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
        for (rc, births, path) in &other.frees {
            changed |= self.add_freed(rc, births, path);
        }
        for rc in &other.opens {
            changed |= self.add_opened(rc);
        }
        changed |= other.opens_any && !self.opens_any;
        self.opens_any |= other.opens_any;
        changed |= other.into_c && !self.into_c;
        self.into_c |= other.into_c;
        let before = (self.replaces.len(), self.replaces_any);
        self.add_replaced(&other.replaces, other.replaces_any);
        changed || before != (self.replaces.len(), self.replaces_any)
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
}

/// The body of each method of an `impl`, by its name, with the type it is implemented for.
type Impls = HashMap<String, Vec<(Ty, BodyOwner)>>;

/// Those of `impls` that `name` called on a value of type `ty` may be. A type with no name of its
/// own, a slice or a reference to one, is told only by its kind.
fn of_type<'a>(impls: &'a Impls, name: &str, ty: &Ty) -> impl Iterator<Item = &'a BodyOwner> {
    let (named, kind) = (ty.named(), std::mem::discriminant(ty));
    impls.get(name).into_iter().flatten().filter_map(move |(of, o)| {
        let of = of.peeled();
        let fits = matches!(of, Ty::Param(_))
            || match of.named() {
                Some(sym) => Some(sym) == named,
                None => named.is_none() && std::mem::discriminant(of) == kind,
            };
        fits.then_some(o)
    })
}

/// What a body of `std` may run of the program's code: on the values of its type parameters,
/// their `drop` and the trait methods it calls on them by name; and through a trait object,
/// any implementation of a method.
#[derive(Clone, Debug, Default, PartialEq)]
struct Ops {
    drops: bool,
    /// It builds a value of one at its default: `ds.resize(2)`, `take`.
    builds: bool,
    names: BTreeSet<String>,
    dynamic: BTreeSet<String>,
}

impl Ops {
    /// Add `other`, saying whether anything was new.
    fn add(&mut self, other: &Ops) -> bool {
        let before = (self.drops, self.builds, self.names.len(), self.dynamic.len());
        self.drops |= other.drops;
        self.builds |= other.builds;
        self.names.extend(other.names.iter().cloned());
        self.dynamic.extend(other.dynamic.iter().cloned());
        before != (self.drops, self.builds, self.names.len(), self.dynamic.len())
    }
}

/// A method's name, for the key of one of its overloads, `add#1` (T-0017).
pub(crate) fn plain_name(key: &str) -> &str {
    key.split_once('#').map_or(key, |(name, _)| name)
}

/// `owner`'s method `name` and its overloads, of those `known`: which one a call reaches is not
/// asked here.
fn overloads(owner: SymbolId, name: &str, known: impl Fn(&BodyOwner) -> bool) -> Vec<BodyOwner> {
    let first = BodyOwner::Method { owner, name: name.to_owned() };
    let more = (1..).map(|i| BodyOwner::Method { owner, name: format!("{name}#{i}") });
    std::iter::once(first).chain(more).take_while(known).collect()
}

/// The parts of a type whose own code a drop, or a method called on it, may reach.
#[derive(Default)]
struct Parts {
    syms: Vec<SymbolId>,
    /// A type parameter, or a trait object: any type of the program's.
    any: bool,
}

/// Every function's [`Writes`], for the calls a body makes.
#[derive(Debug, Default)]
pub struct RcWrites {
    by_owner: HashMap<BodyOwner, Writes>,
    /// What each function made into a value, and each closure, writes, with the type it was
    /// made as: a call through a function value no caller accounts for may run any of them
    /// whose type fits the value's.
    made: Vec<(Ty, Writes)>,
    /// Every body's owner by method name, for a call that may run any method of that name.
    by_method: HashMap<String, Vec<BodyOwner>>,
    /// For each method of an `impl`, its body and the type it is implemented for, `None` for
    /// every type (`impl<T> Label for T`).
    by_impl: HashMap<String, Vec<(Option<SymbolId>, BodyOwner)>>,
    /// The same for `std`'s, by the type as it is written.
    std_impls: Impls,
    /// What each of `std`'s bodies may run of the program's.
    std_ops: HashMap<BodyOwner, Ops>,
    /// The program's types with a `drop`.
    droppers: HashSet<SymbolId>,
    /// Every body of the program outside `std`.
    owners: HashSet<BodyOwner>,
    /// Where each handle may have been made (T-0543).
    pub births: Births,
    /// Which parameters each function gives to another thread (T-0897).
    pub(crate) threads: ThreadReads,
    /// What a call into C may do: write its globals, and run the functions it was given.
    c_runs: Writes,
    /// The C globals a view into which may end when C writes them ([`ended_by_c`]).
    pub(crate) c_globals: Vec<SymbolId>,
    /// The C++ classes whose destructor is code, which a drop of one runs.
    destructors: HashSet<SymbolId>,
    /// Made by [`Self::of_handles`].
    handles: bool,
}

impl RcWrites {
    pub fn of(hir: &Hir, table: &TypeTable, res: &Resolution) -> RcWrites {
        let births = Births::of(hir, table, res);
        Self::worked_out(hir, table, res, RcWrites { births, ..RcWrites::default() })
    }

    /// Which functions may replace an `Rc` handle that is not their own, for the guards the C
    /// leaves out ([`crate::ties::unguarded`]): that alone is answered, and nothing is worked out
    /// where no body guards an `Rc` (T-1365).
    pub fn of_handles(hir: &Hir, table: &TypeTable, res: &Resolution) -> RcWrites {
        let none = RcWrites { handles: true, ..RcWrites::default() };
        match hir.bodies().any(|(_, b)| b.with_closures().iter().any(|b| guards_an_rc(b, res))) {
            true => Self::worked_out(hir, table, res, none),
            false => none,
        }
    }

    fn worked_out(hir: &Hir, table: &TypeTable, res: &Resolution, mut out: RcWrites) -> RcWrites {
        let prelude = crate::prelude_files(res);
        let rc_sym = res.lookup(res.prelude, "Rc");
        let mut program: Vec<&Body> = Vec::new();
        let mut std_bodies: Vec<&Body> = Vec::new();
        for (_, top) in hir.bodies() {
            if prelude.contains(&top.file) {
                std_bodies.push(top);
                continue;
            }
            for body in top.with_closures() {
                out.owners.insert(body.owner.clone());
                match &body.owner {
                    BodyOwner::Method { name, .. } => {
                        let name = plain_name(name).to_owned();
                        out.by_method.entry(name).or_default().push(body.owner.clone());
                    }
                    BodyOwner::ImplMethod { imp, name } => {
                        let name = plain_name(name);
                        out.by_method.entry(name.to_owned()).or_default().push(body.owner.clone());
                        let of = table.impls()[*imp as usize].self_ty.named();
                        out.by_impl
                            .entry(name.to_owned())
                            .or_default()
                            .push((of, body.owner.clone()));
                    }
                    BodyOwner::Copy(sym) => {
                        let name = "clone".to_owned();
                        out.by_method.entry(name.clone()).or_default().push(body.owner.clone());
                        out.by_impl.entry(name).or_default().push((Some(*sym), body.owner.clone()));
                    }
                    BodyOwner::Drop(sym) => {
                        out.droppers.insert(*sym);
                    }
                    _ => {}
                }
                program.push(body);
            }
        }
        if !out.handles {
            out.threads = ThreadReads::of(&program, table, res);
        }
        let size = |b: &&Body| b.exprs.len();
        // Nothing opens an `Rc` to write, so nothing writes one: most programs.
        let guards: Vec<_> = match out.handles {
            true => vec![Vec::new(); program.len()],
            false => on_each(&program, size, |b| guard_writes(b, table, rc_sym)),
        };
        let replaced: Vec<Held> = match out.handles {
            true => on_each(&program, size, |b| replaced_in(b, table, res)),
            false => vec![Held::default(); program.len()],
        };
        let globals = table.foreign_statics.iter().copied();
        out.c_globals = globals.filter(|g| ended_by_c(table, *g)).collect();
        let replaces = |r: &Held| r.any || !r.rcs.is_empty();
        let writes = match out.handles {
            true => replaced.iter().any(replaces),
            false => !guards.iter().all(Vec::is_empty) || !out.c_globals.is_empty(),
        };
        if !writes {
            let RcWrites { births, threads, handles, .. } = out;
            return RcWrites { births, threads, handles, ..RcWrites::default() };
        }
        out.destructors = table.foreign_objects.iter().copied().collect();
        out.std_impls = std_impls(&std_bodies, table);
        out.std_ops = std_ops(&std_bodies, table, res, &out.std_impls);
        // Each body's part is found from the body and what is known already, so on any thread.
        let bodies: Vec<_> = program.iter().copied().zip(guards).zip(&replaced).collect();
        let found = on_each(
            &bodies,
            |((b, _), _)| b.exprs.len(),
            |((body, guards), held)| {
                let mut made_values: Vec<(BodyOwner, Ty)> = Vec::new();
                let mut node = Node::default();
                node.direct.add_replaced(&held.rcs, held.any);
                for e in &body.exprs {
                    let ExprKind::Guarded { guard, .. } = &e.kind else { continue };
                    match &body.local(*guard).ty {
                        t if t.named() != rc_sym => {}
                        t if t.has_params() => node.direct.opens_any = true,
                        t => {
                            node.direct.add_opened(t);
                        }
                    }
                }
                let frees = match guards.is_empty() {
                    true => Vec::new(),
                    false => crate::ties::body::frees_through_rcs(body, table, res),
                };
                for (guarded, rc) in guards {
                    let ExprKind::Guarded { guard, .. } = body.expr(*guarded).kind else {
                        continue;
                    };
                    match rc {
                        Some(rc) if !rc.has_params() => {
                            node.direct.add_rc(rc, &out.births.local(body, guard));
                        }
                        _ => node.direct.every = true,
                    }
                }
                for (rc, path) in frees {
                    let path: Vec<Step> =
                        path.into_iter().map(Step::anywhere).take(FREED_STEPS).collect();
                    let births = node.direct.rcs.iter().find(|(t, _)| *t == rc);
                    match births.cloned() {
                        Some((_, births)) => {
                            node.direct.add_freed(&rc, &births, &path);
                        }
                        None => node.direct.every = true,
                    }
                }
                let in_closure = matches!(body.owner, BodyOwner::Closure { .. });
                if let BodyOwner::Ctor { owner, .. } = &body.owner {
                    node.calls.extend(out.defaulted(table, res, |d, b| d.at_ctor(*owner, b)));
                }
                for s in (0..body.stmts.len() as u32).map(StmtId) {
                    node.calls.extend(out.of_stmt(table, res, body, s));
                    node.values.extend(kept_by_loop(table, res, body, s));
                }
                for (i, e) in body.exprs.iter().enumerate() {
                    node.calls.extend(out.of_expr(table, res, body, ExprId(i as u32)));
                    match &e.kind {
                        ExprKind::Call { callee, args } => {
                            let at = ExprId(i as u32);
                            node.direct.into_c |= calls_c(table, res, body, callee, args, at);
                            match callee {
                                Callee::Value(f) => match value_called(body, *f, in_closure) {
                                    Called::Body(o) => node.calls.push(o),
                                    Called::Accounted => {}
                                    Called::Any(ty) => node.values.push(ty),
                                },
                                c => node.calls.extend(out.callee(table, res, body, c, args)),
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
                            node.values.extend(kept_by_call(table, res, body, callee, args));
                        }
                        ExprKind::FnItem { sym, .. } => {
                            made_values.push((BodyOwner::Fn(*sym), e.ty.clone()));
                        }
                        ExprKind::MethodItem { owner, name, .. } => {
                            for o in out.method(table, *owner, name) {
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
                if !out.droppers.is_empty() || !out.destructors.is_empty() {
                    for ty in DropPoints::of(body, table).types(body) {
                        node.calls.extend(out.dropped(table, ty));
                        node.direct.into_c |= out.destroyed_by_c(table, ty);
                    }
                }
                node.calls.sort_by_cached_key(|o| format!("{o:?}"));
                node.calls.dedup();
                ((body.owner.clone(), node), made_values)
            },
        );
        let (nodes, made_values): (Vec<_>, Vec<_>) = found.into_iter().unzip();
        let made_values: Vec<(BodyOwner, Ty)> = made_values.into_iter().flatten().collect();
        // The fixpoint: each function writes what it writes itself and what everything it
        // may run writes. Every set only grows, and is bounded by the program's `Rc` types.
        let mut by_owner: HashMap<BodyOwner, Writes> =
            nodes.iter().map(|(o, n)| (o.clone(), n.direct.clone())).collect();
        // A closure is no C function pointer (spec §7.8).
        let given_to_c = |ty: &Ty| matches!(ty, Ty::Fn { view: false, .. });
        loop {
            let mut changed = false;
            for (owner, node) in &nodes {
                let mut more = Writes::default();
                for c in &node.calls {
                    if let Some(w) = by_owner.get(c) {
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
                if node.direct.into_c {
                    for (o, _) in made_values.iter().filter(|(_, made)| given_to_c(made)) {
                        if let Some(w) = by_owner.get(o) {
                            more.add(w);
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
        by_owner.retain(|_, w| *w != Writes::default());
        out.c_runs.into_c = true;
        for (o, _) in made_values.iter().filter(|(_, made)| given_to_c(made)) {
            if let Some(w) = by_owner.get(o) {
                out.c_runs.add(w);
            }
        }
        out.made = made_values
            .into_iter()
            .filter_map(|(o, ty)| Some((ty, by_owner.get(&o)?.clone())))
            .collect();
        out.by_owner = by_owner;
        out
    }

    /// What the expression `e` runs with no call written: a copy's `clone`, the `eq` or `cmp` of
    /// a comparison element by element, the defaults of what it leaves out.
    fn of_expr(
        &self,
        table: &TypeTable,
        res: &Resolution,
        body: &Body,
        e: ExprId,
    ) -> Vec<BodyOwner> {
        let mut out = self.defaulted(table, res, |d, b| d.at_expr(body, e, b));
        if body.is_clone(e) {
            out.extend(self.on_type(table, body.ty(e), "clone"));
        }
        out
    }

    /// The same for the statement `s`: a `for`'s iterator and `let x: T`.
    fn of_stmt(
        &self,
        table: &TypeTable,
        res: &Resolution,
        body: &Body,
        s: StmtId,
    ) -> Vec<BodyOwner> {
        let mut out = self.defaulted(table, res, |d, b| d.at_stmt(body, s, b));
        if let Some((ty, names)) = implicit::loop_methods(body, s) {
            out.extend(names.iter().flat_map(|n| self.on_type(table, ty, n)));
        }
        out
    }

    /// The program's bodies among those `find` says a default runs. One of a type parameter is
    /// any type's.
    fn defaulted(
        &self,
        table: &TypeTable,
        res: &Resolution,
        find: impl FnOnce(&Defaults<'_>, &mut Built),
    ) -> Vec<BodyOwner> {
        let has = |o: &BodyOwner| self.owners.contains(o);
        let mut built = Built::default();
        find(&Defaults { table, res, has: &has }, &mut built);
        if !built.params.is_empty() {
            return self.every_default(|_| true);
        }
        built.bodies.retain(has);
        built.bodies
    }

    /// The defaults of the program's types `of` picks: their fields', and their constructors',
    /// which a default is where one takes no arguments.
    fn every_default(&self, of: impl Fn(SymbolId) -> bool) -> Vec<BodyOwner> {
        let mut out: Vec<BodyOwner> = self
            .owners
            .iter()
            .filter(|o| match o {
                BodyOwner::FieldDefault { owner, .. }
                | BodyOwner::PayloadDefault { owner, .. }
                | BodyOwner::Ctor { owner, .. } => of(*owner),
                _ => false,
            })
            .cloned()
            .collect();
        out.sort_by_cached_key(|o| format!("{o:?}"));
        out
    }

    /// The program's bodies a call by name may run: a free function's, a constructor's, a
    /// method's and every override of it; an implementation of a trait's method for the
    /// type it is called on, or every one where that type may be any; and what a function of
    /// `std` runs of the types it is given.
    fn callee(
        &self,
        table: &TypeTable,
        res: &Resolution,
        body: &Body,
        callee: &Callee,
        args: &[ExprId],
    ) -> Vec<BodyOwner> {
        let mut given: Vec<&Ty> = args.iter().map(|a| body.ty(*a)).collect();
        let std = |sym: SymbolId| res.symbol(sym).module == res.prelude;
        let owners = match callee {
            Callee::Fn { sym, type_args } => {
                given.extend(type_args);
                vec![BodyOwner::Fn(*sym)]
            }
            Callee::Ctor { owner, index } => vec![BodyOwner::Ctor { owner: *owner, index: *index }],
            Callee::Method { recv, owner, name, .. } | Callee::BaseMethod { recv, owner, name } => {
                if res.symbol(*owner).kind == SymbolKind::Trait
                    && !self
                        .owners
                        .contains(&BodyOwner::Method { owner: *owner, name: name.clone() })
                {
                    let mut out = self.on_type(table, body.ty(*recv), name);
                    // A default body of a trait of `std`'s, `xs.filter(f)`, runs what it calls of
                    // the type's own: its `iter`.
                    let default = BodyOwner::Method { owner: *owner, name: name.clone() };
                    if let Some(ops) = self.std_ops.get(&default) {
                        given.push(body.ty(*recv));
                        out.extend(self.run_on(table, ops, &given));
                    }
                    return out;
                }
                if !std(*owner) {
                    return self.method(table, *owner, name);
                }
                given.push(body.ty(*recv));
                overloads(*owner, name, |o| self.std_ops.contains_key(o))
            }
            Callee::Assoc { owner, name, type_args, method_args } => {
                if !std(*owner) {
                    return self.method(table, *owner, name);
                }
                given.extend(type_args);
                given.extend(method_args);
                overloads(*owner, name, |o| self.std_ops.contains_key(o))
            }
            Callee::TraitFn { self_ty, name, .. } => return self.on_type(table, self_ty, name),
            Callee::Value(_) => return Vec::new(),
        };
        let mut out = Vec::new();
        for o in owners {
            match self.std_ops.get(&o) {
                Some(ops) => out.extend(self.run_on(table, ops, &given)),
                None => out.push(o),
            }
        }
        out
    }

    /// The bodies `ops` runs, on any of the types `given`.
    fn run_on(&self, table: &TypeTable, ops: &Ops, given: &[&Ty]) -> Vec<BodyOwner> {
        let mut out = Vec::new();
        for ty in given {
            if ops.drops {
                out.extend(self.dropped(table, ty.peeled()));
            }
            if ops.builds {
                let parts = parts(table, ty.peeled());
                out.extend(self.every_default(|s| parts.any || parts.syms.contains(&s)));
            }
            for name in &ops.names {
                out.extend(self.in_parts(table, ty.peeled(), name));
            }
        }
        for name in &ops.dynamic {
            out.extend(self.by_method.get(name).into_iter().flatten().cloned());
        }
        out
    }

    /// The bodies the trait method `name` may run on a value of type `ty`.
    fn on_type(&self, table: &TypeTable, ty: &Ty, name: &str) -> Vec<BodyOwner> {
        let ty = ty.peeled();
        // Any type of the program's, whatever `std` says of every type.
        if matches!(ty, Ty::Param(_) | Ty::Each(_)) {
            return self.in_parts(table, ty, name);
        }
        let own: Vec<BodyOwner> = match ty {
            Ty::Named { sym, .. } => {
                let mut syms = table.with_bases(*sym);
                syms.extend(table.derived_from(*sym).into_iter().map(|(d, _)| d));
                self.impls_for(name, |s| syms.contains(&s))
            }
            _ => Vec::new(),
        };
        // None of the program's for the type itself: `std`'s, or one the compiler writes, runs
        // it on the parts.
        if !own.is_empty() {
            return own;
        }
        let mut out = Vec::new();
        let mut std = false;
        for o in of_type(&self.std_impls, name, ty) {
            std = true;
            if let Some(ops) = self.std_ops.get(o) {
                out.extend(self.run_on(table, ops, &[ty]));
            }
        }
        if std {
            return out;
        }
        self.in_parts(table, ty, name)
    }

    /// The bodies `name` may run on `ty` or anything it holds.
    fn in_parts(&self, table: &TypeTable, ty: &Ty, name: &str) -> Vec<BodyOwner> {
        if !self.by_method.contains_key(name) {
            return Vec::new();
        }
        let parts = parts(table, ty);
        if parts.any {
            return self.by_method.get(name).cloned().unwrap_or_default();
        }
        self.impls_for(name, |s| parts.syms.contains(&s))
    }

    fn impls_for(&self, name: &str, of: impl Fn(SymbolId) -> bool) -> Vec<BodyOwner> {
        let own = self
            .by_method
            .get(name)
            .into_iter()
            .flatten()
            .filter(|o| matches!(o, BodyOwner::Method { owner, .. } if of(*owner)));
        let impls = self.by_impl.get(name).into_iter().flatten();
        let impls = impls.filter(|(s, _)| s.is_none_or(&of)).map(|(_, o)| o);
        own.chain(impls).cloned().collect()
    }

    /// The `drop`s that run when a value of type `ty` dies, its parts' included.
    fn dropped(&self, table: &TypeTable, ty: &Ty) -> Vec<BodyOwner> {
        if self.droppers.is_empty() {
            return Vec::new();
        }
        let parts = parts(table, ty);
        let mut found: Vec<SymbolId> = match parts.any {
            true => self.droppers.iter().copied().collect(),
            false => parts.syms.into_iter().filter(|s| self.droppers.contains(s)).collect(),
        };
        found.sort_by_key(|s| s.0);
        found.into_iter().map(BodyOwner::Drop).collect()
    }

    /// What the body of `owner` writes, with all that it calls.
    pub(crate) fn of_body(&self, owner: &BodyOwner) -> Option<&Writes> {
        self.by_owner.get(owner)
    }

    /// Whether dropping a `ty` runs the destructor of a C++ class.
    fn destroyed_by_c(&self, table: &TypeTable, ty: &Ty) -> bool {
        !self.destructors.is_empty()
            && parts(table, ty).syms.iter().any(|s| self.destructors.contains(s))
    }

    /// Whether what a call into C may do ends any view a body may hold.
    fn c_ends_views(&self) -> bool {
        !self.c_globals.is_empty() || !self.c_runs.is_empty()
    }

    /// What dropping a value of type `ty` may write.
    pub fn drop_of(&self, table: &TypeTable, ty: &Ty) -> Writes {
        let mut out = Writes::default();
        if self.destroyed_by_c(table, ty) {
            out.add(&self.c_runs);
        }
        for o in self.dropped(table, ty) {
            if let Some(w) = self.by_owner.get(&o) {
                out.add(w);
            }
        }
        out
    }

    /// What the expression `e` may write by what it runs with no call written, but for the
    /// `drop`s: a `clone`, a default.
    pub fn expr_of(&self, table: &TypeTable, res: &Resolution, body: &Body, e: ExprId) -> Writes {
        self.all_of(|| self.of_expr(table, res, body, e))
    }

    /// The same for the statement `s`: each pass of a `for`, `let x: T`.
    pub fn stmt_of(&self, table: &TypeTable, res: &Resolution, body: &Body, s: StmtId) -> Writes {
        let mut out = self.all_of(|| self.of_stmt(table, res, body, s));
        for ty in kept_by_loop(table, res, body, s) {
            self.any_of(&ty, &mut out);
        }
        out
    }

    /// Add what any function made into a value of the type `called` writes.
    fn any_of(&self, called: &Ty, out: &mut Writes) {
        for (made, w) in &self.made {
            if fits(called, made) {
                out.add(w);
            }
        }
    }

    fn all_of(&self, bodies: impl FnOnce() -> Vec<BodyOwner>) -> Writes {
        let mut out = Writes::default();
        if self.by_owner.is_empty() {
            return out;
        }
        for o in bodies() {
            if let Some(w) = self.by_owner.get(&o) {
                out.add(w);
            }
        }
        out
    }

    /// Whether any type's `drop` writes an `Rc`'s value: where values die need not be looked
    /// at otherwise.
    pub fn drops_write(&self) -> bool {
        let writes = |s: &SymbolId| self.by_owner.get(&BodyOwner::Drop(*s));
        let c = |w: &Writes| w.into_c && !self.c_globals.is_empty();
        self.droppers.iter().filter_map(writes).any(|w| !w.is_empty() || c(w))
            || !self.destructors.is_empty() && self.c_ends_views()
    }

    /// A method of the program's by name, and every override of it; or, not one this program
    /// wrote, every method of the name, whichever implementation runs.
    fn method(&self, table: &TypeTable, owner: SymbolId, name: &str) -> Vec<BodyOwner> {
        let mut out = overloads(owner, name, |o| self.owners.contains(o));
        if out.is_empty() {
            return self.by_method.get(name).cloned().unwrap_or_default();
        }
        for (d, _) in table.derived_from(owner) {
            out.extend(overloads(d, name, |o| self.owners.contains(o)));
        }
        out
    }

    /// What the call `callee(args)` in `body` may write, through the bodies it runs and the
    /// function values it is given. One that is `body`'s own parameter may be any function made into
    /// a value of its type: its caller counts what it writes, and sees neither the view `body` gives
    /// it nor the guard `body` leaves out (T-1365, T-1368).
    pub fn call(
        &self,
        table: &TypeTable,
        res: &Resolution,
        body: &Body,
        callee: &Callee,
        args: &[ExprId],
        at: ExprId,
    ) -> Writes {
        let mut out = Writes::default();
        if self.by_owner.is_empty() {
            return out;
        }
        let given = |c: Called, f: ExprId| match c {
            Called::Accounted => Called::Any(body.ty(f).clone()),
            c => c,
        };
        if self.c_ends_views() && calls_c(table, res, body, callee, args, at) {
            out.add(&self.c_runs);
        }
        let in_closure = matches!(body.owner, BodyOwner::Closure { .. });
        let mut add = |this: &Self, called: Called| match called {
            Called::Body(o) => {
                if let Some(w) = this.by_owner.get(&o) {
                    out.add(w);
                }
            }
            Called::Accounted => {}
            Called::Any(ty) => this.any_of(&ty, &mut out),
        };
        match callee {
            Callee::Value(f) => add(self, given(value_called(body, *f, in_closure), *f)),
            c => {
                for o in self.callee(table, res, body, c, args) {
                    add(self, Called::Body(o));
                }
            }
        }
        for a in args {
            if let Some(c) = value_given(body, *a, in_closure) {
                add(self, given(c, *a));
            }
        }
        for ty in kept_by_call(table, res, body, callee, args) {
            self.any_of(&ty, &mut out);
        }
        out
    }

    /// What decides the guards of `body` beyond its own text and the signatures it reads: which
    /// handles each call in it, and each thing it runs with no call written, may replace. For a
    /// build that keeps the C of a module nothing changed in. Empty for most bodies.
    pub fn answers(&self, table: &TypeTable, res: &Resolution, body: &Body) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        for body in body.with_closures().iter().filter(|b| guards_an_rc(b, res)) {
            let mut say = |at: char, i: usize, w: Writes| {
                if w.replaces_any || !w.replaces.is_empty() {
                    let mut tys: Vec<String> =
                        w.replaces.iter().map(|t| format!("{t:?}")).collect();
                    tys.sort();
                    let _ = write!(out, "{at}{i} {} {tys:?};", w.replaces_any);
                }
            };
            for (i, e) in body.exprs.iter().enumerate() {
                let id = ExprId(i as u32);
                if let ExprKind::Call { callee, args } = &e.kind {
                    say('c', i, self.call(table, res, body, callee, args, id));
                }
                say('e', i, self.expr_of(table, res, body, id));
            }
            for i in 0..body.stmts.len() {
                say('s', i, self.stmt_of(table, res, body, StmtId(i as u32)));
            }
            say('d', 0, self.dropped_in(table, body));
        }
        out
    }

    /// What the `drop`s that run anywhere in `body` may write.
    pub(crate) fn dropped_in(&self, table: &TypeTable, body: &Body) -> Writes {
        let mut out = Writes::default();
        if self.by_owner.is_empty() || self.droppers.is_empty() && self.destructors.is_empty() {
            return out;
        }
        for ty in DropPoints::of(body, table).types(body) {
            out.add(&self.drop_of(table, ty));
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
        lines.push(format!("c={:?} {:?}", self.c_runs, self.c_globals));
        lines.push(format!("births={}", self.births.fingerprint()));
        lines.push(format!("threads={}", self.threads.fingerprint()));
        let mut h = std::collections::hash_map::DefaultHasher::new();
        lines.hash(&mut h);
        h.finish()
    }
}

/// Whether a view into the C global `sym` may end when C writes the global: its type has a tag,
/// so that a member may be there no longer, or it is a C++ object, whose methods give references
/// into memory it owns. A member of any other is where it was, whatever C wrote.
pub(crate) fn ended_by_c(table: &TypeTable, sym: SymbolId) -> bool {
    fn owns(table: &TypeTable, ty: &Ty) -> bool {
        match ty {
            Ty::Array { elem, .. } => owns(table, elem),
            Ty::Named { sym, .. } => {
                table.struct_sig(*sym).is_some_and(|s| s.cpp_owned || !s.methods.is_empty())
            }
            _ => false,
        }
    }
    let ty = crate::ties::static_ty(table, sym);
    table.holds_tag(&ty) || owns(table, &ty)
}

/// Whether the call `callee(args)`, the expression `at` of `body`, is of a C or C++ function, by
/// name or through a pointer to one.
fn calls_c(
    table: &TypeTable,
    res: &Resolution,
    body: &Body,
    callee: &Callee,
    args: &[ExprId],
    at: ExprId,
) -> bool {
    if let Callee::Value(f) = callee {
        let unsaid = |t: &Ty| matches!(t, Ty::Fn { kills: FnKills::Unknown, .. });
        return unsaid(body.ty(*f).peeled_refs());
    }
    crate::ties::body::call_signature(body, callee, args, at, table, res)
        .is_some_and(|s| s.sig.kills_unknown)
}

/// What a call through a function value may run.
pub(crate) enum Called {
    Body(BodyOwner),
    /// A parameter of the function the call is in: its callers count what they give it.
    Accounted,
    /// Any function made into a value whose type fits this one, the value's.
    Any(Ty),
}

/// The function a call through `f` runs, as far as `body` can tell.
pub(crate) fn value_called(body: &Body, f: ExprId, in_closure: bool) -> Called {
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
/// same, or a `T?` where a `T` is given (D-0227), and its result assignable. What the types promise besides, `kills`, `lends`,
/// `#[main_thread]` or `view`, is left out, since it can only widen what fits. A type the
/// check cannot read fits anything.
pub(crate) fn fits(called: &Ty, made: &Ty) -> bool {
    let called = match called {
        Ty::Ref { inner, .. } => &**inner,
        t => t,
    };
    match (called, made) {
        (Ty::Fn { params: p1, ret: r1, .. }, Ty::Fn { params: p2, ret: r2, .. }) => {
            if called.has_params() || made.has_params() {
                return true;
            }
            let same = |a: &Ty, b: &Ty| assignable(a, b) && assignable(b, a);
            p1.len() == p2.len()
                && p1
                    .iter()
                    .zip(p2)
                    .all(|(a, b)| same(a, b) || matches!(b, Ty::Optional(b) if same(a, b)))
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

/// The function values that one of `std`'s own types in a value of `ty` keeps, and calls from a
/// body where nothing says so: `xs.filter(f)`, whose every step runs `f`, long after the call that
/// was given it (T-1365). What a type of the program's keeps, its own methods call.
fn kept_functions(table: &TypeTable, res: &Resolution, ty: &Ty) -> Vec<Ty> {
    fn go(table: &TypeTable, res: &Resolution, ty: &Ty, out: &mut Vec<Ty>, depth: usize) {
        match ty {
            Ty::Ref { inner, .. } | Ty::Optional(inner) | Ty::Fallible(inner) => {
                go(table, res, inner, out, depth)
            }
            Ty::Tuple(parts) => parts.iter().for_each(|p| go(table, res, p, out, depth)),
            Ty::Array { elem, .. } => go(table, res, elem, out, depth),
            // An adaptor of an adaptor: the types nest no deeper than the program writes them.
            Ty::Named { sym, args } if res.symbol(*sym).module == res.prelude && depth < 64 => {
                let Some(s) = table.struct_sig(*sym) else { return };
                for (f, ty) in s.fields.iter().zip(table.field_types(*sym, args, &s.fields)) {
                    match (&f.ty, table.normalize(&ty)) {
                        (Ty::Fn { .. }, Ty::Fn { params, .. })
                            if params.iter().any(|p| matches!(p, Ty::Assoc(_))) =>
                        {
                            out.push(Ty::Error);
                        }
                        (Ty::Fn { .. }, ty) => out.push(ty),
                        (_, ty @ (Ty::Named { .. } | Ty::Ref { .. } | Ty::Optional(_))) => {
                            go(table, res, &ty, out, depth + 1)
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    go(table, res, ty, &mut out, 0);
    out
}

/// Whether a value of `ty` may be any iterator, one of `std`'s that keeps a function included.
fn any_iterator(table: &TypeTable, ty: &Ty) -> bool {
    match ty.peeled_refs() {
        Ty::Param(_) | Ty::Assoc(_) => true,
        Ty::Named { sym, .. } => matches!(table.get(*sym), Some(ItemSig::Trait(_))),
        _ => false,
    }
}

/// The types of the function values each pass of the loop `s` may call from the iterator it walks:
/// [`Ty::Error`], which any fits, where the iterator is not known.
fn kept_by_loop(table: &TypeTable, res: &Resolution, body: &Body, s: StmtId) -> Vec<Ty> {
    match implicit::loop_methods(body, s) {
        Some((ty, _)) if any_iterator(table, ty) => vec![Ty::Error],
        Some((ty, _)) => kept_functions(table, res, ty),
        None => Vec::new(),
    }
}

/// The same for the call `callee(args)`, by what its receiver and its arguments keep.
fn kept_by_call(
    table: &TypeTable,
    res: &Resolution,
    body: &Body,
    callee: &Callee,
    args: &[ExprId],
) -> Vec<Ty> {
    let mut out: Vec<Ty> =
        args.iter().flat_map(|a| kept_functions(table, res, body.ty(*a))).collect();
    if let Callee::Method { recv, owner, .. } | Callee::BaseMethod { recv, owner, .. } = callee {
        out.extend(kept_functions(table, res, body.ty(*recv)));
        // `it.advance()` of an `it: I`.
        let steps = Some(*owner) == res.lookup(res.prelude, "Iterate");
        if steps && any_iterator(table, body.ty(*recv)) {
            out.push(Ty::Error);
        }
    }
    out
}

fn unwrap(body: &Body, mut e: ExprId) -> ExprId {
    while let ExprKind::Move(inner) = body.expr(e).kind {
        e = inner;
    }
    e
}

/// The named types a value of `ty` is or holds: its fields', its payloads', its elements', its
/// type arguments', those of its bases, and of any type a pointer to it may really be. Not what
/// it only refers to.
fn parts(table: &TypeTable, ty: &Ty) -> Parts {
    fn go(table: &TypeTable, ty: &Ty, inside: bool, out: &mut Parts) {
        match ty {
            Ty::OwnPtr { inner, .. } | Ty::Optional(inner) | Ty::Fallible(inner) => {
                go(table, inner, inside, out)
            }
            Ty::Array { elem, .. } => go(table, elem, inside, out),
            Ty::Tuple(parts) => parts.iter().for_each(|p| go(table, p, inside, out)),
            Ty::Named { sym, args } => {
                // What a declaration's own parameters stand for is in its arguments.
                for a in args {
                    go(table, a, inside, out);
                }
                if out.syms.contains(sym) {
                    return;
                }
                let mut syms = table.with_bases(*sym);
                syms.extend(table.derived_from(*sym).into_iter().map(|(d, _)| d));
                for s in syms {
                    if out.syms.contains(&s) {
                        continue;
                    }
                    out.syms.push(s);
                    match table.get(s) {
                        Some(ItemSig::Struct(sig)) => {
                            sig.fields.iter().for_each(|f| go(table, &f.ty, true, out))
                        }
                        Some(ItemSig::Union { variants, .. }) => {
                            for v in variants {
                                v.fields.iter().for_each(|f| go(table, &f.ty, true, out));
                                if let Some(c) = v.carries {
                                    go(table, &Ty::plain(c), true, out);
                                }
                            }
                        }
                        Some(ItemSig::Trait { .. }) => out.any = true,
                        _ => {}
                    }
                }
            }
            _ => out.any |= !inside && ty.has_params(),
        }
    }
    let mut out = Parts::default();
    go(table, ty, false, &mut out);
    out
}

/// Whether a `T` reached from a value of `ty` may be in what a handle several may hold keeps, as
/// a `Bin` is from a struct with an `Rc<Bin>`: by the types alone.
pub(crate) fn behind_handle(table: &TypeTable, res: &Resolution, ty: &Ty, target: &Ty) -> bool {
    let holds = |ty: &Ty| {
        let parts = parts(table, ty);
        parts.any || ty == target || target.named().is_none_or(|s| parts.syms.contains(&s))
    };
    let mut seen: Vec<SymbolId> = Vec::new();
    let mut queue = vec![ty.clone()];
    while let Some(ty) = queue.pop() {
        match &ty {
            Ty::OwnPtr { inner, .. } | Ty::Optional(inner) | Ty::Fallible(inner) => {
                queue.push((**inner).clone())
            }
            Ty::Array { elem, .. } => queue.push((**elem).clone()),
            Ty::Tuple(ts) => queue.extend(ts.iter().cloned()),
            Ty::Named { args, .. } if crate::placement::is_shared_handle(res, &ty) => {
                if args.iter().any(holds) {
                    return true;
                }
            }
            Ty::Named { sym, args } => {
                queue.extend(args.iter().cloned());
                for s in table.with_bases(*sym) {
                    if seen.contains(&s) {
                        continue;
                    }
                    seen.push(s);
                    match table.get(s) {
                        Some(ItemSig::Struct(sig)) => {
                            queue.extend(sig.fields.iter().map(|f| f.ty.clone()))
                        }
                        Some(ItemSig::Union { variants, .. }) => {
                            for v in variants {
                                queue.extend(v.fields.iter().map(|f| f.ty.clone()));
                                queue.extend(v.carries.map(Ty::plain));
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    false
}

/// Whether a value of `ty` is, or holds, one of the types `syms`, or may: a type parameter's
/// value may be anything.
pub(crate) fn holds_any(
    table: &TypeTable,
    ty: &Ty,
    syms: &std::collections::BTreeSet<SymbolId>,
) -> bool {
    let parts = parts(table, ty);
    parts.any || parts.syms.iter().any(|s| syms.contains(s))
}

fn std_impls(bodies: &[&Body], table: &TypeTable) -> Impls {
    let mut impls = Impls::new();
    for b in bodies {
        let (name, of) = match &b.owner {
            BodyOwner::ImplMethod { imp, name } => {
                (plain_name(name), table.impls()[*imp as usize].self_ty.clone())
            }
            BodyOwner::Copy(sym) => ("clone", Ty::plain(*sym)),
            _ => continue,
        };
        impls.entry(name.to_owned()).or_default().push((of, b.owner.clone()));
    }
    impls
}

/// What each of `std`'s bodies may run of the program's, itself or through another of
/// `std`'s it calls.
fn std_ops(
    bodies: &[&Body],
    table: &TypeTable,
    res: &Resolution,
    impls: &Impls,
) -> HashMap<BodyOwner, Ops> {
    let own_bodies: HashSet<&BodyOwner> = bodies.iter().map(|b| &b.owner).collect();
    let mut nodes: Vec<(&BodyOwner, Vec<BodyOwner>)> = Vec::new();
    let mut ops: HashMap<BodyOwner, Ops> = HashMap::new();
    for top in bodies {
        let mut own = Ops::default();
        let mut calls: Vec<BodyOwner> = Vec::new();
        for body in top.with_closures() {
            // `name` called on a value of type `ty`, through a trait or as the operator or the
            // copy that stands for it.
            let mut on = |ty: &Ty, name: &str, own: &mut Ops| {
                let ty = ty.peeled();
                // `Self` in a trait's default body is spelt as the trait, and is the type the
                // method is called on.
                if matches!(&top.owner, BodyOwner::Method { owner, .. } if ty.named() == Some(*owner)
                    && res.symbol(*owner).kind == SymbolKind::Trait)
                {
                    own.names.insert(name.to_owned());
                    return;
                }
                if ty.named().is_some_and(|s| res.symbol(s).kind == SymbolKind::Trait) {
                    own.dynamic.insert(name.to_owned());
                    return;
                }
                let before = calls.len();
                if !matches!(ty, Ty::Param(_)) {
                    calls.extend(of_type(impls, name, ty).cloned());
                }
                if calls.len() == before && ty.has_params() {
                    own.names.insert(name.to_owned());
                }
            };
            for (i, e) in body.exprs.iter().enumerate() {
                let id = ExprId(i as u32);
                if body.is_clone(id) {
                    on(&e.ty, "clone", &mut own);
                }
                own.builds |= implicit::default_of(body, id).is_some_and(Ty::has_params);
                let ExprKind::Call { callee, .. } = &e.kind else { continue };
                match callee {
                    Callee::Method { recv, owner, name, .. }
                    | Callee::BaseMethod { recv, owner, name }
                        if res.symbol(*owner).kind == SymbolKind::Trait =>
                    {
                        on(body.ty(*recv), name, &mut own)
                    }
                    Callee::TraitFn { self_ty, name, .. } => on(self_ty, name, &mut own),
                    _ => {}
                }
            }
            for (i, s) in body.stmts.iter().enumerate() {
                if let Some((ty, names)) = implicit::loop_methods(body, StmtId(i as u32)) {
                    names.iter().for_each(|n| on(ty, n, &mut own));
                }
                if let StmtKind::Let { local: Some(l), init: None } = &s.kind {
                    own.builds |= body.local(*l).ty.has_params();
                }
            }
            for e in &body.exprs {
                // One given to a call to run there: `sort` gives `sort_in` the `cmp` of `T`.
                match &e.kind {
                    ExprKind::FnItem { sym, .. } => calls.push(BodyOwner::Fn(*sym)),
                    ExprKind::MethodItem { owner, name, .. } => {
                        calls.extend(overloads(*owner, name, |o| own_bodies.contains(o)))
                    }
                    _ => {}
                }
                let ExprKind::Call { callee, .. } = &e.kind else { continue };
                match callee {
                    Callee::Fn { sym, .. } => calls.push(BodyOwner::Fn(*sym)),
                    Callee::Ctor { owner, index } => {
                        calls.push(BodyOwner::Ctor { owner: *owner, index: *index })
                    }
                    Callee::Method { owner, name, .. }
                    | Callee::BaseMethod { owner, name, .. }
                    | Callee::Assoc { owner, name, .. } => {
                        calls.extend(overloads(*owner, name, |o| own_bodies.contains(o)))
                    }
                    _ => {}
                }
            }
            own.drops |= DropPoints::of(body, table).types(body).any(Ty::has_params);
        }
        nodes.push((&top.owner, calls));
        ops.insert(top.owner.clone(), own);
    }
    loop {
        let mut changed = false;
        for (owner, calls) in &nodes {
            let mut more = Ops::default();
            for c in calls {
                if let Some(o) = ops.get(c) {
                    more.add(o);
                }
            }
            if let Some(o) = ops.get_mut(owner) {
                changed |= o.add(&more);
            }
        }
        if !changed {
            break;
        }
    }
    ops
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

/// The `Rc` handles a value holds, which go when it is written over.
#[derive(Clone, Debug, Default)]
pub(crate) struct Held {
    pub rcs: Vec<Ty>,
    /// It may hold one whose type cannot be named: a type parameter's, a trait object's.
    pub any: bool,
}

impl Held {
    /// Whether one of them may be a handle of the type `held`.
    pub(crate) fn meets(&self, table: &TypeTable, held: &Ty) -> bool {
        self.any || self.rcs.iter().any(|t| table.handles_meet(t, held))
    }
}

/// The handles that go with a value of `ty`: itself, its fields', its elements'. Not those in the
/// value of an `Rc` in it, which a body reaches only through a guard of that one.
pub(crate) fn handles_held(table: &TypeTable, ty: &Ty) -> Held {
    fn go(table: &TypeTable, ty: &Ty, out: &mut Held, seen: &mut Vec<Ty>) {
        match ty {
            Ty::OwnPtr { inner, .. } | Ty::Optional(inner) | Ty::Fallible(inner) => {
                go(table, inner, out, seen)
            }
            Ty::Array { elem, .. } => go(table, elem, out, seen),
            Ty::Tuple(parts) => parts.iter().for_each(|p| go(table, p, out, seen)),
            Ty::Named { sym, .. } if table.is_handle(*sym) => {
                if ty.has_params() {
                    out.any = true;
                } else if !out.rcs.contains(ty) {
                    out.rcs.push(ty.clone());
                }
            }
            Ty::Named { sym, args } => {
                if seen.contains(ty) {
                    return;
                }
                // A type that holds itself with other arguments names more each time.
                if seen.len() > 256 {
                    out.any = true;
                    return;
                }
                seen.push(ty.clone());
                args.iter().for_each(|a| go(table, a, out, seen));
                // What a `Box` of a base holds may be a derived type's.
                for (sym, args) in table.derived_from(*sym) {
                    go(table, &Ty::Named { sym, args }, out, seen);
                }
                match table.get(*sym) {
                    Some(ItemSig::Union { variants, .. }) => {
                        for t in variants.iter().flat_map(|v| table.payload_types(*sym, args, v)) {
                            go(table, &t, out, seen);
                        }
                    }
                    Some(ItemSig::Trait(_)) => out.any = true,
                    _ => {
                        for owner in table.with_bases(*sym) {
                            let Some(s) = table.struct_sig(owner) else { continue };
                            let own = table.args_as(*sym, args, owner);
                            for t in table.field_types(owner, &own, &s.fields) {
                                go(table, &t, out, seen);
                            }
                        }
                    }
                }
            }
            Ty::Ref { .. } | Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Ptr { .. } => {}
            _ => out.any |= ty.has_params(),
        }
    }
    let mut out = Held::default();
    go(table, ty, &mut out, &mut Vec::new());
    out
}

/// Whether `body` holds an `Rc` for a block: an `if let` or an `or` on one.
pub fn guards_an_rc(body: &Body, res: &Resolution) -> bool {
    let rc = res.lookup(res.prelude, "Rc");
    body.exprs.iter().any(|e| match &e.kind {
        ExprKind::Guarded { init, .. } => match &body.expr(*init).kind {
            ExprKind::Call { callee: Callee::Method { recv, .. }, .. } => {
                let on = body.ty(*recv).peeled_refs();
                matches!(on, Ty::Named { sym, .. } if Some(*sym) == rc)
            }
            _ => false,
        },
        _ => false,
    })
}

/// The handles `body` itself may write over that are in no local of its own.
fn replaced_in(body: &Body, table: &TypeTable, res: &Resolution) -> Held {
    let mut out = Held::default();
    let mut add = |ty: &Ty| {
        let held = handles_held(table, ty);
        out.any |= held.any;
        for t in held.rcs {
            if !out.rcs.contains(&t) {
                out.rcs.push(t);
            }
        }
    };
    for s in &body.stmts {
        if let StmtKind::Assign { target, bind: false, .. } = &s.kind {
            if !in_own_local(body, table, res, *target) {
                add(body.ty(*target).peeled_refs());
            }
        }
    }
    for (i, e) in body.exprs.iter().enumerate() {
        let ExprKind::Call { callee, args } = &e.kind else { continue };
        for (e, ty) in lent_to_write(body, table, res, callee, args, ExprId(i as u32)) {
            if !in_own_local(body, table, res, e) {
                add(ty);
            }
        }
    }
    out
}

/// What a call of a function with no body in the program, `replace(&mut a, b)`, is lent to write,
/// each with its type: it may put anything there. Not where a `kills` clause says what it does,
/// which the ties hold its callers to, nor for `xs[i]`, which only finds the place.
pub(crate) fn lent_to_write<'b>(
    body: &'b Body,
    table: &TypeTable,
    res: &Resolution,
    callee: &Callee,
    args: &[ExprId],
    at: ExprId,
) -> Vec<(ExprId, &'b Ty)> {
    let std = |sym: SymbolId| res.symbol(sym).module == res.prelude;
    let (no_body, recv) = match callee {
        Callee::Fn { sym, .. } => (std(*sym) || calls_c(table, res, body, callee, args, at), None),
        Callee::Ctor { owner, .. } | Callee::Assoc { owner, .. } => (std(*owner), None),
        Callee::Method { recv, owner, name, .. } | Callee::BaseMethod { recv, owner, name } => {
            (std(*owner) && name != "index_mut", Some(*recv))
        }
        Callee::TraitFn { .. } => (false, None),
        Callee::Value(_) => (calls_c(table, res, body, callee, args, at), None),
    };
    if !no_body {
        return Vec::new();
    }
    let sig = crate::ties::body::call_signature(body, callee, args, at, table, res);
    if sig.as_ref().is_some_and(|s| !s.sig.kills.is_empty()) {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Some(r) = recv.filter(|_| sig.is_none_or(|s| s.sig.takes_self != Some(false))) {
        out.push((r, body.ty(r).peeled_refs()));
    }
    for a in args {
        if let Ty::Ref { mutable: true, inner }
        | Ty::Ptr { mutable: true, inner }
        | Ty::Slice { mutable: true, elem: inner } = body.ty(*a)
        {
            out.push((*a, inner.peeled_refs()));
        }
    }
    out
}

/// Whether the place `e` is in a local that nothing outside `body` reaches: one of its own, or a
/// parameter taken by value, down the fields and elements it owns.
fn in_own_local(body: &Body, table: &TypeTable, res: &Resolution, mut e: ExprId) -> bool {
    loop {
        e = match &body.expr(e).kind {
            ExprKind::Ref { place, .. } => *place,
            // Through a reference it is wherever that refers to.
            _ if crate::ties::points(body.ty(e)) => return false,
            ExprKind::Local(l) => return own_local(body, table, *l),
            ExprKind::Field { base, .. }
            | ExprKind::TupleIndex { base, .. }
            | ExprKind::Index { base, .. } => *base,
            // `xs[i]` of a list.
            ExprKind::Deref(inner) => match &body.expr(*inner).kind {
                ExprKind::Call { callee: Callee::Method { recv, owner, name, .. }, .. }
                    if name == "index_mut" && res.symbol(*owner).module == res.prelude =>
                {
                    *recv
                }
                _ => return false,
            },
            _ => return false,
        };
    }
}

/// Whether `l` is a value `body` owns, which nothing reaches but by a reference made in `body`.
pub(crate) fn own_local(body: &Body, table: &TypeTable, l: LocalId) -> bool {
    let local = body.local(l);
    !crate::ties::points(&local.ty)
        && !crate::ties::contains_views(&local.ty, table)
        && local.name != "self"
        && !body.params[..body.captures].contains(&l)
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
