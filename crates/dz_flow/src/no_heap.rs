//! `#[no_heap]` (spec §14.6, D-0144): a function or method so marked allocates nothing on
//! the heap, and nor does anything it calls. Placement already says where every allocation
//! goes and why; this reads its decisions and refuses each that would be the heap, in the
//! marked body and, through a summary of every body it reaches, in what it calls.
//!
//! A body's summary says whether it allocates on the heap itself (and where, for the error
//! to point at), and which of its parameters it allocates *through*: a container grows with
//! the allocator it keeps, so `xs.push(1)` allocates wherever `xs` was placed. At a call,
//! the callee's parameters map to the caller's arguments, and an argument that is a value of
//! the caller's own, placed off the heap, is fine; one the caller was lent may be on the
//! heap, as far as the marked function can tell, and is refused.
//!
//! What a summary counts: a site placement sent to the heap (its reason is the error's), a
//! copy built on the heap, an allocation through `Allocators::Global` or another allocator
//! this cannot follow, a call to C's `malloc` and its kin, a call through a function value,
//! and a `drop` that does any of these. What runs with no call written, a `for`'s iterator, a
//! default, a copy's `clone`, is [`crate::implicit`]'s list (T-0959). What it leaves out: a path that panics (the program
//! is ending), freeing, and what C and C++ code allocate inside themselves, which the
//! compiler cannot see; the attribute's documentation says so.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use dz_check::{ItemSig, TypeTable};
use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_hir::ty::Ty;
use dz_hir::{self as hir, BlockId, Body, BodyOwner, Callee, ExprId, Hir, LocalId, StmtId};
use dz_resolve::{Resolution, SymbolId};
use dz_span::{FileId, Span};

use crate::drop_points::DropPoints;
use crate::implicit::{self, default_of, Built, Defaults};
use crate::placement::{callee_owner, keeps_allocator, placed_copy, Decision, Placements};

/// The C library's allocating functions: a call to one is the heap.
const C_ALLOCATORS: &[&str] =
    &["malloc", "calloc", "realloc", "aligned_alloc", "posix_memalign", "strdup", "strndup"];

/// A heap allocation, where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Why {
    what: String,
    file: FileId,
    span: Span,
}

/// What a body does with the heap: allocates there itself or through a call, which of its
/// parameters (by position in `Body::params`, `self` first) it allocates through, and which
/// function-valued parameters it calls, which its caller's arguments then answer for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Summary {
    heap: Option<Why>,
    /// It allocates in the placement its caller gives it. A call placement decided gives it one
    /// that is judged there; a default built where nothing is placed, an array's element, gives
    /// it the heap.
    result: bool,
    through: BTreeSet<usize>,
    calls: BTreeSet<usize>,
    /// Its parameters whose default allocates on the heap, for a call that leaves one out.
    defaults: BTreeMap<usize, Why>,
}

/// The functions a function value may be: bodies known by name, and the body's own
/// function-valued parameters; or why it cannot be followed.
type FnTargets = Result<(Vec<BodyOwner>, BTreeSet<usize>), String>;

/// Where the memory of a value, or an allocator, comes from: parameters of the body, or
/// somewhere the heap may be. Neither is a value of the body's own, placed off the heap.
#[derive(Clone, Debug, Default)]
struct Root {
    params: BTreeSet<usize>,
    bad: Option<String>,
}

impl Root {
    fn param(i: usize) -> Root {
        Root { params: BTreeSet::from([i]), bad: None }
    }

    fn bad(what: impl Into<String>) -> Root {
        Root { params: BTreeSet::new(), bad: Some(what.into()) }
    }

    fn join(mut self, other: Root) -> Root {
        self.params.extend(other.params);
        if self.bad.is_none() {
            self.bad = other.bad;
        }
        self
    }
}

/// A call a body makes, for its callee's summary to be read through.
struct Edge {
    at: Span,
    name: String,
    /// The bodies it may run, or why it cannot be followed.
    targets: Result<Vec<BodyOwner>, String>,
    recv: Option<Root>,
    args: Vec<Option<Root>>,
    /// For each argument that is a function value, what it may be.
    fns: Vec<Option<FnTargets>>,
    /// The parameters left to their default from among the arguments given; so is every one
    /// past them.
    omitted: Vec<usize>,
    /// The call is a site placement decided, so an allocator it leaves out is the one
    /// placement passes, not the parameter's default.
    placed: bool,
    /// The site it is, is in the body's own result placement.
    in_result: bool,
}

/// What one body does, before its callees' summaries are read.
struct Facts {
    file: FileId,
    direct: Vec<Why>,
    /// It builds something but a call's value in its result placement.
    result: bool,
    through: Vec<(usize, Span)>,
    /// Its function-valued parameters it calls, and where.
    calls: Vec<(usize, Span)>,
    edges: Vec<Edge>,
    /// The same of each parameter's default, by the parameter.
    defaults: Vec<(usize, Facts)>,
}

/// Whether any function or method is `#[no_heap]`: only then does [`check`] need placing.
pub fn any_marked(hir: &Hir, table: &TypeTable) -> bool {
    hir.bodies().any(|(_, b)| sig_of(table, &b.owner).is_some_and(|s| s.no_heap.is_some()))
}

/// The bodies [`check`] reads the placement of: the `#[no_heap]` ones and every body they
/// may call. A command that places nothing otherwise, as the editor on each keystroke,
/// places only these (T-0653). Found without placing: what placement decided changes what
/// a body is said to allocate, never which calls it makes, so the walk follows the same
/// calls either way.
pub fn reached(hir: &Hir, table: &TypeTable, res: &Resolution) -> HashSet<BodyOwner> {
    let unplaced = Placements::default();
    let allocator = res.lookup(res.prelude, "Allocator");
    let cx = Cx { hir, table, res, placements: &unplaced, allocator, builds: Default::default() };
    let marked = hir
        .bodies()
        .filter(|(_, b)| sig_of(table, &b.owner).is_some_and(|s| s.no_heap.is_some()))
        .map(|(_, b)| b.owner.clone())
        .collect();
    cx.walk(marked).1.into_iter().collect()
}

/// Every `#[no_heap]` function's body checked: an error at each allocation that would be
/// the heap, its own or in something it calls. `regions` is the project's `[build]
/// regions`: with it off every value is the heap's. `placements` holds at least the
/// bodies [`reached`] names.
pub fn check(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    placements: &Placements,
    regions: bool,
) -> Diagnostics {
    let mut out = Diagnostics::new();
    let marked: Vec<(&Body, Span)> = hir
        .bodies()
        .filter_map(|(_, b)| sig_of(table, &b.owner).and_then(|s| s.no_heap).map(|at| (b, at)))
        .collect();
    if marked.is_empty() {
        return out;
    }
    let name_of = |b: &Body| match &b.owner {
        BodyOwner::Fn(sym) => res.symbol(*sym).name.clone(),
        BodyOwner::Method { name, .. } | BodyOwner::ImplMethod { name, .. } => name.clone(),
        _ => "…".to_owned(),
    };
    if !regions {
        for (b, at) in &marked {
            out.push(
                Diagnostic::error(
                    codes::NO_HEAP_ALLOCATES,
                    format!("`{}` is `#[no_heap]`, but this project has no regions", name_of(b)),
                )
                .at(b.file, *at, "every value is on the heap with `[build] regions = false`")
                .with_help(
                    "placement puts values off the heap only with regions on: remove \
                     `regions = false` from `dazzle.toml`, or `#[no_heap]` from the function",
                ),
            );
        }
        return out;
    }

    let allocator = res.lookup(res.prelude, "Allocator");
    let cx = Cx { hir, table, res, placements, allocator, builds: Default::default() };
    let (facts, order) = cx.walk(marked.iter().map(|(b, _)| b.owner.clone()).collect());

    // Summaries only grow, from nothing, so this ends.
    let mut sums: HashMap<BodyOwner, Summary> =
        order.iter().map(|o| (o.clone(), Summary::default())).collect();
    loop {
        let mut changed = false;
        for owner in &order {
            let next = summarise(&facts[owner], &sums, hir, table);
            if sums[owner] != next {
                sums.insert(owner.clone(), next);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    for (body, at) in &marked {
        let name = name_of(body);
        let f = &facts[&body.owner];
        let mut seen: HashSet<(FileId, Span)> = HashSet::new();
        let mut report = |span: Span, label: String, cause: Option<&Why>, help: &str| {
            if !seen.insert((body.file, span)) {
                return;
            }
            let mut d = Diagnostic::error(
                codes::NO_HEAP_ALLOCATES,
                format!("`{name}` is `#[no_heap]`, and this allocates on the heap"),
            )
            .at(body.file, span, label);
            if let Some(c) = cause {
                if (c.file, c.span) != (body.file, span) {
                    d = d.with_secondary(c.file, c.span, c.what.clone());
                }
            }
            out.push(d.with_secondary(body.file, *at, "marked here").with_help(help.to_owned()));
        };
        for w in &f.direct {
            report(
                w.span,
                w.what.clone(),
                None,
                "build the value where it stays in this function, so it gets a region, or \
                 remove `#[no_heap]`",
            );
        }
        for (i, span) in &f.through {
            report(
                *span,
                format!("allocates through `{}`, which its caller placed", param_name(body, *i)),
                None,
                "what a caller lends may be on the heap: build the value in this function",
            );
        }
        for (i, span) in &f.calls {
            report(
                *span,
                format!("calls `{}`, which its caller passes", param_name(body, *i)),
                None,
                "a function `#[no_heap]` code is handed may be any: call one known by name",
            );
        }
        for e in &f.edges {
            let Effect { heap, through, calls, .. } = edge_effect(e, &sums, hir, table, body.file);
            for i in calls {
                report(
                    e.at,
                    format!(
                        "{} calls `{}`, which its caller passes",
                        quoted(&e.name),
                        param_name(body, i)
                    ),
                    None,
                    "a function `#[no_heap]` code is handed may be any: call one known by name",
                );
            }
            if let Some(cause) = heap {
                report(
                    e.at,
                    format!("{} allocates on the heap", quoted(&e.name)),
                    Some(&cause),
                    "a function that `#[no_heap]` code calls must not allocate on the heap \
                     either, nor anything it calls",
                );
            }
            for i in through {
                report(
                    e.at,
                    format!(
                        "{} grows `{}`, which its caller placed, maybe on the heap",
                        quoted(&e.name),
                        param_name(body, i)
                    ),
                    None,
                    "what a caller lends grows wherever the caller put it: build the value in \
                     this function, or give it room before the call",
                );
            }
        }
    }
    out
}

/// What an edge is called in a message: a name in quotes, or a description as it is.
fn quoted(name: &str) -> String {
    if name.contains('`') {
        name.to_owned()
    } else {
        format!("`{name}`")
    }
}

/// A body's summary from its facts and its callees' summaries so far.
fn summarise(
    f: &Facts,
    sums: &HashMap<BodyOwner, Summary>,
    hir: &Hir,
    table: &TypeTable,
) -> Summary {
    let mut s = Summary {
        heap: f.direct.first().cloned(),
        result: f.result,
        through: f.through.iter().map(|(i, _)| *i).collect(),
        calls: f.calls.iter().map(|(i, _)| *i).collect(),
        defaults: BTreeMap::new(),
    };
    for (i, d) in &f.defaults {
        if let Some(why) = summarise(d, sums, hir, table).heap {
            s.defaults.insert(*i, why);
        }
    }
    for e in &f.edges {
        let effect = edge_effect(e, sums, hir, table, f.file);
        if s.heap.is_none() {
            s.heap = effect.heap;
        }
        s.result |= effect.result;
        s.through.extend(effect.through);
        s.calls.extend(effect.calls);
    }
    s
}

/// What a call does to its caller: a heap allocation, with where it is, one in the caller's own
/// result placement, the caller's parameters it allocates through, and the caller's
/// function-valued parameters it calls.
#[derive(Default)]
struct Effect {
    heap: Option<Why>,
    result: bool,
    through: BTreeSet<usize>,
    calls: BTreeSet<usize>,
}

/// See [`Effect`].
fn edge_effect(
    e: &Edge,
    sums: &HashMap<BodyOwner, Summary>,
    hir: &Hir,
    table: &TypeTable,
    file: FileId,
) -> Effect {
    let Effect { mut heap, mut result, mut through, mut calls } = Effect::default();
    let targets = match &e.targets {
        Ok(t) => t,
        Err(why) => {
            heap = Some(Why { what: why.clone(), file, span: e.at });
            return Effect { heap, result, through, calls };
        }
    };
    for t in targets {
        let Some(s) = sums.get(t) else { continue };
        if heap.is_none() {
            heap = s.heap.clone();
        }
        let left_out = |i: &usize| *i >= e.args.len() || e.omitted.contains(i);
        if heap.is_none() {
            heap = s.defaults.iter().find(|(i, _)| left_out(i)).map(|(_, why)| why.clone());
        }
        let Some(callee) = hir.find(t) else { continue };
        if s.result {
            result |= e.in_result;
            if !e.placed && heap.is_none() {
                let what = "built where nothing is placed, so on the heap".to_owned();
                heap = Some(Why { what, file: callee.file, span: callee.span });
            }
        }
        let offset = callee.params.len() - sig_of(table, t).map_or(0, |s| s.params.len());
        // A function the callee calls, which this call passes: what it may be.
        for &j in &s.calls {
            let passed = j.checked_sub(offset).and_then(|k| e.fns.get(k)).cloned().flatten();
            match passed {
                Some(Ok((bodies, params))) => {
                    calls.extend(params);
                    for b in &bodies {
                        let Some(f) = sums.get(b) else { continue };
                        let unfollowed = !f.through.is_empty() || !f.calls.is_empty();
                        if heap.is_none() {
                            heap = f.heap.clone().or_else(|| {
                                unfollowed.then(|| Why {
                                    what: format!(
                                        "`{}` is handed a function that allocates through \
                                         what it is given",
                                        e.name
                                    ),
                                    file,
                                    span: e.at,
                                })
                            });
                        }
                    }
                }
                Some(Err(why)) => {
                    if heap.is_none() {
                        heap = Some(Why { what: why, file, span: e.at });
                    }
                }
                None => {
                    if heap.is_none() {
                        heap = Some(Why {
                            what: format!("`{}` calls a function value this cannot follow", e.name),
                            file,
                            span: e.at,
                        });
                    }
                }
            }
        }
        for &j in &s.through {
            let root = if j < offset {
                e.recv.clone()
            } else {
                match e.args.get(j - offset) {
                    Some(r) => r.clone(),
                    // Left out: placement passes the allocator where the call is a site;
                    // elsewhere the parameter's default is `Allocators::Global`.
                    None if e.placed => {
                        result |= e.in_result;
                        continue;
                    }
                    None => Some(Root::bad("its default allocator, the heap")),
                }
            };
            // What a constructor allocates for the value it makes is where that value is.
            let Some(root) = root else {
                result |= e.in_result;
                continue;
            };
            if let (None, Some(bad)) = (&heap, &root.bad) {
                heap = Some(Why { what: format!("`{}` grows {bad}", e.name), file, span: e.at });
            }
            through.extend(root.params);
        }
    }
    Effect { heap, result, through, calls }
}

/// A parameter's name, `self` included.
fn param_name(body: &Body, i: usize) -> String {
    body.params.get(i).map_or_else(|| "…".to_owned(), |l| body.local(*l).name.clone())
}

/// A function's signature by its body's owner, `self` not among its parameters.
fn sig_of<'t>(table: &'t TypeTable, owner: &BodyOwner) -> Option<&'t dz_check::FnSig> {
    match owner {
        BodyOwner::Fn(sym) => match table.get(*sym)? {
            ItemSig::Fn(sig) => Some(sig),
            _ => None,
        },
        BodyOwner::Method { owner, name } | BodyOwner::TraitDefaults { owner, name } => {
            table.methods_sig(*owner)?.methods.get(name)
        }
        BodyOwner::ImplMethod { imp, name } => table.impls().get(*imp as usize)?.methods.get(name),
        BodyOwner::Ctor { owner, index } => table.struct_sig(*owner)?.ctors.get(*index),
        _ => None,
    }
}

struct Cx<'a> {
    hir: &'a Hir,
    table: &'a TypeTable,
    res: &'a Resolution,
    placements: &'a Placements,
    allocator: Option<SymbolId>,
    /// The type parameters each generic body builds at their default, itself or in what it
    /// calls: `List::resize`, `take`.
    builds: std::cell::RefCell<HashMap<BodyOwner, Vec<u32>>>,
}

/// One body being read: what each local is bound from, and which expressions are live.
struct Reader<'a, 'b> {
    cx: &'b Cx<'a>,
    body: &'b Body,
    /// The values each local of the body is given, by `let`, assignment or a pattern.
    sources: HashMap<LocalId, Vec<ExprId>>,
    roots: std::cell::RefCell<HashMap<LocalId, Root>>,
    sites: HashMap<ExprId, &'b Decision>,
    facts: Facts,
    /// Expressions taken by value: where a copy is built.
    by_value: Vec<ExprId>,
}

impl<'a> Cx<'a> {
    /// The bodies `from` reach, each read once, and the order they were read in.
    fn walk(&self, from: Vec<BodyOwner>) -> (HashMap<BodyOwner, Facts>, Vec<BodyOwner>) {
        let mut facts: HashMap<BodyOwner, Facts> = HashMap::new();
        let mut order: Vec<BodyOwner> = Vec::new();
        let mut todo = from;
        while let Some(owner) = todo.pop() {
            if facts.contains_key(&owner) {
                continue;
            }
            let Some(body) = self.hir.find(&owner) else { continue };
            let f = self.facts(body);
            for e in f.edges.iter().chain(f.defaults.iter().flat_map(|(_, d)| &d.edges)) {
                if let Ok(targets) = &e.targets {
                    todo.extend(targets.iter().filter(|t| !facts.contains_key(*t)).cloned());
                }
                for (bodies, _) in e.fns.iter().flatten().flatten() {
                    todo.extend(bodies.iter().filter(|t| !facts.contains_key(*t)).cloned());
                }
            }
            order.push(owner.clone());
            facts.insert(owner, f);
        }
        (facts, order)
    }

    /// What defaults `find` says are built.
    fn defaults(&self, find: impl FnOnce(&Defaults<'_>, &mut Built)) -> Built {
        let has = |o: &BodyOwner| self.hir.find(o).is_some();
        let mut out = Built::default();
        find(&Defaults { table: self.table, res: self.res, has: &has }, &mut out);
        out
    }

    /// The type parameters of `owner` it builds at their default.
    fn builds(&self, owner: &BodyOwner) -> Vec<u32> {
        if let Some(b) = self.builds.borrow().get(owner) {
            return b.clone();
        }
        // While it is being worked out, a call of itself adds nothing.
        self.builds.borrow_mut().insert(owner.clone(), Vec::new());
        let mut out = Built::default();
        if let Some(body) = self.hir.find(owner) {
            for i in 0..body.exprs.len() as u32 {
                if let Some(t) = default_of(body, ExprId(i)) {
                    out.params.extend(self.defaults(|d, b| d.built(t, b, 0)).params);
                }
                if let hir::ExprKind::Call { callee, .. } = &body.expr(ExprId(i)).kind {
                    for t in self.built_in_call(body, callee) {
                        out.params.extend(self.defaults(|d, b| d.built(&t, b, 0)).params);
                    }
                }
            }
        }
        out.params.sort_unstable();
        out.params.dedup();
        self.builds.borrow_mut().insert(owner.clone(), out.params.clone());
        out.params
    }

    /// The types, as `body` has them, that a call of a generic function builds at their default.
    fn built_in_call(&self, body: &Body, callee: &Callee) -> Vec<Ty> {
        let Some((_, owner)) = callee_owner(self.res, callee) else { return Vec::new() };
        let ids = self.builds(&owner);
        if ids.is_empty() {
            return Vec::new();
        }
        let map = self.type_args(body, callee, &owner);
        ids.iter()
            .filter_map(|id| map.iter().find(|(p, _)| p == id))
            .map(|(_, t)| t.clone())
            .collect()
    }

    /// Which type each type parameter of the function a call names stands for there.
    fn type_args(&self, body: &Body, callee: &Callee, owner: &BodyOwner) -> Vec<(u32, Ty)> {
        let mut out: Vec<(u32, Ty)> = Vec::new();
        let own = sig_of(self.table, owner).map_or(&[][..], |s| &s.generics);
        let (of, of_args, args): (Option<SymbolId>, Vec<Ty>, &[Ty]) = match callee {
            Callee::Fn { type_args, .. } => (None, Vec::new(), type_args),
            Callee::Method { recv, owner, method_args, .. } => {
                let of = match body.ty(*recv).peeled() {
                    Ty::Named { sym, args } => self.table.args_as(*sym, args, *owner),
                    _ => Vec::new(),
                };
                (Some(*owner), of, method_args)
            }
            Callee::Assoc { owner, type_args, method_args, .. } => {
                (Some(*owner), type_args.clone(), method_args)
            }
            _ => return out,
        };
        out.extend(own.iter().map(|g| g.param.id).zip(args.iter().cloned()));
        if let Some(of) = of {
            out.extend(self.table.type_params(of).iter().map(|g| g.param.id).zip(of_args));
        }
        out
    }

    fn facts(&self, body: &Body) -> Facts {
        let sites = self
            .placements
            .body(&body.owner)
            .map(|p| p.sites.iter().map(|s| (s.call, &s.decision)).collect())
            .unwrap_or_default();
        let reader = || Reader {
            cx: self,
            body,
            sources: HashMap::new(),
            roots: Default::default(),
            sites: HashMap::clone(&sites),
            facts: Facts {
                file: body.file,
                direct: Vec::new(),
                result: false,
                through: Vec::new(),
                calls: Vec::new(),
                edges: Vec::new(),
                defaults: Vec::new(),
            },
            by_value: Vec::new(),
        };
        // Bound throughout, the defaults' own locals too: [`Reader::drops`] asks of each.
        let bound = || {
            let mut r = reader();
            for root in body.roots() {
                match root {
                    hir::BodyRoot::Root(b) => r.bind(b),
                    hir::BodyRoot::BaseInit(e) | hir::BodyRoot::ParamDefault(_, e) => {
                        r.bind_expr(e)
                    }
                    hir::BodyRoot::Closure(_) | hir::BodyRoot::Lifted(_) => {}
                }
            }
            r
        };
        let mut r = bound();
        // The default of each field a constructor builds before its own statements.
        if let BodyOwner::Ctor { owner, .. } = &body.owner {
            let built = self.defaults(|d, b| d.at_ctor(*owner, b));
            let at = body.block(body.root).span;
            r.implicit(at, "the default of a field".to_owned(), built.bodies, Root::default());
            // Each is built where the value is, which its caller places.
            r.facts.edges.iter_mut().for_each(|e| e.in_result = true);
        }
        if let Some(init) = body.base_init {
            r.expr(init);
        }
        r.block(body.root, false);
        r.copies();
        r.drops();
        // A default is the caller's to run, where it leaves the argument out. One that only
        // names an allocator is what placement passes in its place.
        for (i, d) in body.param_defaults.iter().enumerate() {
            let Some(d) = *d else { continue };
            if self.allocator.is_some_and(|a| body.ty(d).peeled().named() == Some(a)) {
                continue;
            }
            let mut read = bound();
            read.by_value.push(d);
            read.expr(d);
            read.copies();
            r.facts.defaults.push((i, read.facts));
        }
        r.facts
    }
}

impl Reader<'_, '_> {
    fn heap(&mut self, span: Span, what: String) {
        self.facts.direct.push(Why { what, file: self.body.file, span });
    }

    /// The body builds `built` at `at`, in the placement of the site `e` where it is `placed`.
    fn build(&mut self, at: Span, name: String, built: Built, e: Option<ExprId>, placed: bool) {
        if built.bodies.is_empty() {
            return;
        }
        let site = e.and_then(|e| self.sites.get(&e)).filter(|_| placed);
        let recv = match site {
            Some(_) => Root::default(),
            None => Root::bad("a value built where nothing is placed, so on the heap"),
        };
        self.facts.edges.push(Edge {
            at,
            name,
            targets: Ok(built.bodies),
            recv: Some(recv),
            args: Vec::new(),
            fns: Vec::new(),
            omitted: Vec::new(),
            placed: site.is_some(),
            in_result: matches!(site, Some(Decision::Result { .. })),
        });
    }

    /// A literal's fields left out, each built at its default (spec §7.1).
    fn omitted(&mut self, e: ExprId, kind: &hir::ExprKind) {
        let node = self.body.expr(e);
        let Ty::Named { sym, args } = node.ty.peeled() else { return };
        let (sym, args, span) = (*sym, args.clone(), node.span);
        let (fields, variant) = match kind {
            hir::ExprKind::StructLit { fields, .. } => (fields, None),
            hir::ExprKind::UnionVariant { payload, index, whole: false, .. } => {
                (payload, Some(*index))
            }
            _ => return,
        };
        for (index, given) in fields.iter().enumerate() {
            if given.is_some() {
                continue;
            }
            let mut placed = false;
            let cx = self.cx;
            let built = cx.defaults(|d, b| {
                placed = match variant {
                    None => d.field(sym, &args, index, b, 0),
                    Some(v) => d.payload(sym, &args, v, index, b, 0),
                }
            });
            let field = match variant {
                None => cx.table.struct_sig(sym).and_then(|s| s.fields.get(index)),
                Some(v) => match cx.table.get(sym) {
                    Some(ItemSig::Union { variants, .. }) => {
                        variants.get(v).and_then(|v| v.fields.get(index))
                    }
                    _ => None,
                },
            };
            let name = field.map_or_else(|| "…".to_owned(), |f| f.name.clone());
            self.build(span, format!("the default of `{name}`"), built, Some(e), placed);
        }
    }

    // --- what each local is bound from -----------------------------------------------

    fn bind(&mut self, b: BlockId) {
        for s in self.body.block(b).stmts.clone() {
            self.bind_stmt(s);
        }
    }

    fn source(&mut self, l: LocalId, e: ExprId) {
        self.sources.entry(l).or_default().push(e);
    }

    fn bind_stmt(&mut self, s: StmtId) {
        match self.body.stmt(s).kind.clone() {
            hir::StmtKind::Let { local, init } => {
                if let (Some(l), Some(i)) = (local, init) {
                    self.source(l, i);
                }
                if let Some(i) = init {
                    self.bind_expr(i);
                }
            }
            hir::StmtKind::LetTuple { locals, init } => {
                for l in locals.into_iter().flatten() {
                    self.source(l, init);
                }
                self.bind_expr(init);
            }
            hir::StmtKind::Assign { target, value, op, .. } => {
                if let (hir::ExprKind::Local(l), hir::AssignOp::Assign) =
                    (&self.body.expr(target).kind, op)
                {
                    self.source(*l, value);
                }
                self.bind_expr(value);
                self.bind_expr(target);
            }
            hir::StmtKind::Expr(e) => self.bind_expr(e),
            hir::StmtKind::While { cond, body, .. } => {
                self.bind_expr(cond);
                self.bind(body);
            }
            hir::StmtKind::For { bindings, subject, body, .. } => {
                for l in bindings.into_iter().flatten() {
                    self.source(l, subject);
                }
                self.bind_expr(subject);
                self.bind(body);
            }
            hir::StmtKind::Defer(inner) => self.bind_stmt(inner),
            hir::StmtKind::Parallel { calls, .. } => {
                for c in calls {
                    self.bind_expr(c);
                }
            }
            hir::StmtKind::Item(_) | hir::StmtKind::Error => {}
        }
    }

    fn bind_expr(&mut self, e: ExprId) {
        match self.body.expr(e).kind.clone() {
            hir::ExprKind::IfLet { binding, operand, .. } => self.source(binding, operand),
            hir::ExprKind::Switch { subject, arms, .. } => {
                for a in &arms {
                    if let Some(l) = a.binding {
                        self.source(l, subject);
                    }
                }
            }
            hir::ExprKind::Guarded { guard, init, .. } => self.source(guard, init),
            hir::ExprKind::Formatted { args, params, .. } => {
                for (l, a) in params.iter().zip(&args) {
                    self.source(*l, *a);
                }
            }
            hir::ExprKind::Or {
                operand,
                clause: hir::OrClause::Block { binding: Some(l), .. },
            } => self.source(l, operand),
            _ => {}
        }
        for b in blocks_of(&self.body.expr(e).kind) {
            self.bind(b);
        }
        for c in children(&self.body.expr(e).kind) {
            self.bind_expr(c);
        }
    }

    // --- where memory comes from -------------------------------------------------------

    fn root(&self, e: ExprId) -> Root {
        let node = self.body.expr(e);
        match &node.kind {
            hir::ExprKind::Local(l) => match self.body.params.iter().position(|p| p == l) {
                Some(i) => Root::param(i),
                None => self.local_root(*l),
            },
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Index { base, .. }
            | hir::ExprKind::SliceRange { base, .. }
            | hir::ExprKind::Deref(base)
            | hir::ExprKind::Move(base)
            | hir::ExprKind::Ref { place: base, .. }
            | hir::ExprKind::Cast { operand: base, .. } => self.root(*base),
            // Arithmetic keeps where its operands came from, as a cast does: an allocator
            // read from a word in front of a container's memory, or from bits of a word it
            // keeps, comes from that container, not from somewhere off the heap.
            hir::ExprKind::Binary { lhs, rhs, .. } => self.root(*lhs).join(self.root(*rhs)),
            hir::ExprKind::Unary { operand, .. } => self.root(*operand),
            hir::ExprKind::Call { callee: Callee::Method { recv, name, .. }, .. }
                if name == "index" || name == "index_mut" =>
            {
                self.root(*recv)
            }
            hir::ExprKind::Or { operand, clause } => {
                let r = self.root(*operand);
                match clause {
                    hir::OrClause::Value(v) if !self.diverges(*v) => r.join(self.root(*v)),
                    hir::OrClause::Block { body, .. } => r.join(self.tail_root(*body)),
                    _ => r,
                }
            }
            hir::ExprKind::Block(b) => self.tail_root(*b),
            hir::ExprKind::If { then, else_branch, .. }
            | hir::ExprKind::IfLet { then, else_branch, .. } => {
                let r = self.tail_root(*then);
                match else_branch {
                    Some(o) => r.join(self.tail_root(*o)),
                    None => r,
                }
            }
            hir::ExprKind::Switch { arms, default, .. } => {
                let mut r = Root::default();
                for a in arms {
                    r = r.join(self.tail_root(a.body));
                }
                if let Some(d) = default {
                    r = r.join(self.tail_root(*d));
                }
                r
            }
            hir::ExprKind::Intrinsic { name, .. } if name == "placement" => Root::default(),
            hir::ExprKind::AssocConst { owner, name } => {
                if name == "Global" && self.cx.res.symbol(*owner).name == "Allocators" {
                    Root::bad("`Allocators::Global`, the heap")
                } else {
                    Root::default()
                }
            }
            hir::ExprKind::Static(sym) => {
                Root::bad(format!("the static `{}`", self.cx.res.symbol(*sym).name))
            }
            // A site is placed, and the heap's sites are errors of their own.
            hir::ExprKind::Call { .. } | hir::ExprKind::Formatted { .. }
                if self.sites.contains_key(&e) =>
            {
                Root::default()
            }
            _ if !self.holds_memory(&node.ty) => Root::default(),
            hir::ExprKind::StructLit { fields, .. }
            | hir::ExprKind::UnionVariant { payload: fields, .. } => {
                fields.iter().flatten().fold(Root::default(), |r, f| r.join(self.root(*f)))
            }
            hir::ExprKind::Tuple(parts)
            | hir::ExprKind::ArrayLit(parts)
            | hir::ExprKind::Closure { env: parts, .. } => {
                parts.iter().fold(Root::default(), |r, p| r.join(self.root(*p)))
            }
            _ => Root::bad("a value this cannot tell is off the heap"),
        }
    }

    /// The root of a block's value, its last statement.
    fn tail_root(&self, b: BlockId) -> Root {
        match self.body.block(b).stmts.last().map(|s| &self.body.stmt(*s).kind) {
            Some(hir::StmtKind::Expr(e)) if !self.diverges(*e) => self.root(*e),
            _ => Root::default(),
        }
    }

    fn local_root(&self, l: LocalId) -> Root {
        if let Some(r) = self.roots.borrow().get(&l) {
            return r.clone();
        }
        // Itself, while it is being worked out: a local given its own value adds nothing.
        self.roots.borrow_mut().insert(l, Root::default());
        let r = match self.sources.get(&l) {
            Some(values) => values.iter().fold(Root::default(), |r, v| r.join(self.root(*v))),
            None if !self.holds_memory(&self.body.local(l).ty) => Root::default(),
            None => {
                Root::bad(format!("`{}`, bound where this cannot follow", self.body.local(l).name))
            }
        };
        self.roots.borrow_mut().insert(l, r.clone());
        r
    }

    /// Whether a value of `ty` owns memory or is an allocator: what a root matters for.
    fn holds_memory(&self, ty: &Ty) -> bool {
        let t = ty.peeled_refs();
        let allocator = matches!(t, Ty::Named { sym, .. } if Some(*sym) == self.cx.allocator)
            || matches!(t, Ty::Ptr { inner, .. }
                if matches!(inner.peeled_refs(), Ty::Named { sym, .. } if Some(*sym) == self.cx.allocator));
        allocator || keeps_allocator(self.cx.table, self.cx.res, t)
    }

    /// Whether `e` never finishes: `panic!`, `unreachable`, a call returning `!`. What a
    /// panic builds is built on the way out of the program, and does not count.
    fn diverges(&self, e: ExprId) -> bool {
        let node = self.body.expr(e);
        matches!(node.ty, Ty::Never)
            && matches!(
                node.kind,
                hir::ExprKind::Builtin { .. }
                    | hir::ExprKind::Intrinsic { .. }
                    | hir::ExprKind::Call { .. }
            )
    }

    // --- the walk ------------------------------------------------------------------------

    fn block(&mut self, b: BlockId, valued: bool) {
        let stmts = self.body.block(b).stmts.clone();
        let last = stmts.last().copied();
        for s in stmts {
            self.stmt(s, valued && Some(s) == last);
        }
    }

    fn stmt(&mut self, s: StmtId, tail: bool) {
        match self.body.stmt(s).kind.clone() {
            hir::StmtKind::Let { local, init } => match (init, local) {
                (Some(i), _) => {
                    self.by_value.push(i);
                    self.expr(i);
                }
                (None, Some(l)) => {
                    let local = self.body.local(l);
                    let (at, name) = (local.span, format!("the default of `{}`", local.name));
                    let built = self.cx.defaults(|d, b| d.at_stmt(self.body, s, b));
                    self.build(at, name, built, None, false);
                }
                (None, None) => {}
            },
            hir::StmtKind::LetTuple { init, .. } => {
                self.by_value.push(init);
                self.expr(init);
            }
            hir::StmtKind::Assign { target, value, op, .. } => {
                if op == hir::AssignOp::Assign {
                    self.by_value.push(value);
                }
                self.expr(value);
                self.expr(target);
            }
            hir::StmtKind::Expr(e) => {
                if tail {
                    self.by_value.push(e);
                }
                self.expr(e);
            }
            hir::StmtKind::While { cond, body, .. } => {
                self.expr(cond);
                self.block(body, false);
            }
            hir::StmtKind::For { subject, body, .. } => {
                self.expr(subject);
                if let Some((ty, names)) = implicit::loop_methods(self.body, s) {
                    let ty = ty.clone();
                    let recv = self.root(subject);
                    let at = self.body.expr(subject).span;
                    for name in names {
                        self.method_of(at, &ty, name, recv.clone());
                    }
                }
                self.block(body, false);
            }
            hir::StmtKind::Defer(inner) => self.stmt(inner, false),
            hir::StmtKind::Parallel { calls, .. } => {
                for c in calls {
                    self.expr(c);
                }
            }
            hir::StmtKind::Item(_) | hir::StmtKind::Error => {}
        }
    }

    fn expr(&mut self, e: ExprId) {
        if self.diverges(e) {
            return;
        }
        let node = self.body.expr(e);
        let kind = node.kind.clone();
        if let Some(Decision::Heap { why, .. }) = self.sites.get(&e) {
            let what = format!("heap: {why}");
            self.heap(node.span, what);
        }
        // Two regions used in turn take their memory from the heap, as they grow (T-0398).
        if let Some(Decision::Turn { name, .. }) = self.sites.get(&e) {
            let what = format!("heap: assigned to `{name}` on every pass of a loop");
            self.heap(node.span, what);
        }
        let called = matches!(
            kind,
            hir::ExprKind::Call { .. } | hir::ExprKind::StructLit { .. } | hir::ExprKind::Defaults
        );
        if !called && matches!(self.sites.get(&e), Some(Decision::Result { .. })) {
            self.facts.result = true;
        }
        if let Some(t) = default_of(self.body, e) {
            let built = self.cx.defaults(|d, b| d.built(t, b, 0));
            self.build(node.span, "this default".to_owned(), built, Some(e), true);
        }
        self.omitted(e, &kind);
        if self.body.is_clone(e) {
            self.clones(e);
        }
        match &kind {
            hir::ExprKind::Call { callee, args } => self.call(e, callee, args),
            hir::ExprKind::Builtin { name, args } if name.starts_with("assert") => {
                // The message is built only when the assertion fails.
                if let Some(c) = args.first() {
                    self.expr(*c);
                }
                return;
            }
            hir::ExprKind::StructLit { fields, .. }
            | hir::ExprKind::UnionVariant { payload: fields, .. } => {
                self.by_value.extend(fields.iter().flatten().copied())
            }
            hir::ExprKind::Tuple(parts)
            | hir::ExprKind::ArrayLit(parts)
            | hir::ExprKind::Closure { env: parts, .. } => {
                self.by_value.extend(parts.iter().copied())
            }
            // A local returned is moved, never copied, as placement takes it
            // (`copied_by_value`): built in the result's placement, it is already where the
            // caller keeps it (T-0668).
            hir::ExprKind::Return(Some(v))
                if !matches!(self.body.expr(*v).kind, hir::ExprKind::Local(_)) =>
            {
                self.by_value.push(*v)
            }
            _ => {}
        }
        for c in children(&kind) {
            self.expr(c);
        }
        let valued = !matches!(node.ty, Ty::Void | Ty::Never | Ty::Error);
        for b in blocks_of(&kind) {
            // A formatting macro's body builds its text in place; its value is the text.
            self.block(b, valued && !matches!(kind, hir::ExprKind::Formatted { .. }));
        }
    }

    fn call(&mut self, e: ExprId, callee: &Callee, args: &[ExprId]) {
        let node = self.body.expr(e);
        let span = node.span;
        let recv = match callee {
            Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => Some(*recv),
            _ => None,
        };
        // An allocator asked for memory: where the allocator comes from decides.
        if let (Callee::Method { owner, name, recv, .. }, Some(alloc)) = (callee, self.cx.allocator)
        {
            if *owner == alloc && matches!(name.as_str(), "alloc" | "realloc") {
                let r = self.root(*recv);
                if let Some(bad) = r.bad {
                    self.heap(span, format!("allocates through {bad}"));
                }
                for i in r.params {
                    self.facts.through.push((i, span));
                }
                return;
            }
        }
        // Free, resize in place: nothing new.
        if let (Callee::Method { owner, .. }, Some(alloc)) = (callee, self.cx.allocator) {
            if *owner == alloc {
                return;
            }
        }
        self.by_value.extend(args.iter().copied());
        let name = match callee {
            Callee::Fn { sym, .. } => self.cx.res.symbol(*sym).name.clone(),
            Callee::Method { name, .. }
            | Callee::BaseMethod { name, .. }
            | Callee::Assoc { name, .. }
            | Callee::TraitFn { name, .. } => name.split('#').next().unwrap_or(name).to_owned(),
            Callee::Ctor { owner, .. } => self.cx.res.symbol(*owner).name.clone(),
            Callee::Value(_) => "a function value".to_owned(),
        };
        if let Callee::Fn { sym, .. } = callee {
            let owner = BodyOwner::Fn(*sym);
            if self.cx.hir.find(&owner).is_none() {
                // C and C++ are not looked into, but their allocators are the heap.
                if C_ALLOCATORS.contains(&name.as_str()) {
                    self.heap(span, format!("`{name}` allocates on the heap"));
                }
                return;
            }
        }
        let targets = match callee {
            // A function value known by name, or one the body was handed.
            Callee::Value(v) => match self.fn_targets(*v) {
                Ok((bodies, params)) => {
                    self.facts.calls.extend(params.into_iter().map(|i| (i, span)));
                    Ok(bodies)
                }
                Err(why) => Err(why),
            },
            _ => self.targets(callee),
        };
        let fns = args
            .iter()
            .map(|a| {
                matches!(self.body.ty(*a).peeled(), Ty::Fn { .. }).then(|| self.fn_targets(*a))
            })
            .collect();
        let edge = Edge {
            at: span,
            name: name.clone(),
            targets,
            recv: recv.map(|r| self.root(r)),
            args: args
                .iter()
                .map(|a| match self.body.expr(*a).kind {
                    hir::ExprKind::DefaultArg(_) => None,
                    _ => Some(self.root(*a)),
                })
                .collect(),
            fns,
            omitted: (0..args.len())
                .filter(|i| matches!(self.body.expr(args[*i]).kind, hir::ExprKind::DefaultArg(_)))
                .collect(),
            placed: self.sites.contains_key(&e),
            in_result: matches!(self.sites.get(&e), Some(Decision::Result { .. })),
        };
        self.facts.edges.push(edge);
        // What it builds at the types it is given, which its own body does not know.
        let types = self.cx.built_in_call(self.body, callee);
        let built = self.cx.defaults(|d, b| types.iter().for_each(|t| d.built(t, b, 0)));
        if !built.bodies.is_empty() {
            let name = format!("a default `{name}` builds");
            self.build(span, name, built, None, false);
        }
    }

    /// What a function value may be: a function or method named, a function-valued
    /// parameter of the body, or a local given one of those.
    fn fn_targets(&self, e: ExprId) -> FnTargets {
        self.fn_targets_seen(e, &mut Vec::new())
    }

    fn fn_targets_seen(&self, e: ExprId, seen: &mut Vec<LocalId>) -> FnTargets {
        match &self.body.expr(e).kind {
            hir::ExprKind::FnItem { sym, .. } => Ok((vec![BodyOwner::Fn(*sym)], BTreeSet::new())),
            hir::ExprKind::MethodItem { owner, name, .. } => {
                Ok((vec![BodyOwner::Method { owner: *owner, name: name.clone() }], BTreeSet::new()))
            }
            hir::ExprKind::Local(l) => {
                if let Some(i) = self.body.params.iter().position(|p| p == l) {
                    return Ok((Vec::new(), BTreeSet::from([i])));
                }
                if seen.contains(l) {
                    return Ok((Vec::new(), BTreeSet::new()));
                }
                seen.push(*l);
                let Some(values) = self.sources.get(l) else {
                    return Err("calls a function value, which this cannot see into".to_owned());
                };
                let mut out = (Vec::new(), BTreeSet::new());
                for v in values.clone() {
                    let (bodies, params) = self.fn_targets_seen(v, seen)?;
                    out.0.extend(bodies);
                    out.1.extend(params);
                }
                Ok(out)
            }
            hir::ExprKind::Cast { operand, .. } | hir::ExprKind::Deref(operand) => {
                self.fn_targets_seen(*operand, seen)
            }
            _ => Err("calls a function value, which this cannot see into".to_owned()),
        }
    }

    /// A call of `targets` the compiler makes at `at`, on a value from `recv`.
    fn implicit(&mut self, at: Span, name: String, targets: Vec<BodyOwner>, recv: Root) {
        if targets.is_empty() {
            return;
        }
        self.facts.edges.push(Edge {
            at,
            name,
            targets: Ok(targets),
            recv: Some(recv),
            args: Vec::new(),
            fns: Vec::new(),
            omitted: Vec::new(),
            placed: true,
            in_result: false,
        });
    }

    /// The same of a trait's method `name`, on a value of type `ty`.
    fn method_of(&mut self, at: Span, ty: &Ty, name: &str, recv: Root) {
        let Some(owner) = ["Iterate", "ParallelIterate"].iter().find_map(|t| {
            let t = self.cx.table.prelude_trait_named(t)?;
            matches!(self.cx.table.get(t), Some(ItemSig::Trait(sig))
                if sig.methods.contains_key(name))
            .then_some(t)
        }) else {
            return;
        };
        let targets = self.implementing(owner, name, Some(ty));
        self.implicit(at, format!("the loop's `{name}`"), targets, recv);
    }

    /// What `x.clone()` runs of the program's where no call says so: the `clone` of what an
    /// array, a tuple or a struct with none of its own holds.
    fn clones(&mut self, e: ExprId) {
        let node = self.body.expr(e);
        let mut found = Vec::new();
        self.held_with(&node.ty.clone(), "clone", &mut found, &mut Vec::new());
        self.implicit(
            node.span,
            "the `clone` of what this holds".to_owned(),
            found,
            Root::default(),
        );
    }

    /// The bodies `name` runs on a value of type `ty` and what it holds, down to each type that
    /// has one of its own.
    fn held_with(&self, ty: &Ty, name: &str, out: &mut Vec<BodyOwner>, seen: &mut Vec<Ty>) {
        let (sym, args) = match ty {
            Ty::Ref { inner, .. } | Ty::Optional(inner) | Ty::Fallible(inner) => {
                return self.held_with(inner, name, out, seen)
            }
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } => {
                return self.held_with(elem, name, out, seen)
            }
            Ty::Tuple(parts) => {
                return parts.iter().for_each(|p| self.held_with(p, name, out, seen))
            }
            Ty::Named { sym, args } => (sym, args),
            _ => return,
        };
        if seen.contains(ty) || seen.len() > 8 {
            return;
        }
        seen.push(ty.clone());
        let prelude = self.cx.res.symbol(*sym).module == self.cx.res.prelude;
        let copy = BodyOwner::Copy(*sym);
        if name == "clone" && self.cx.hir.find(&copy).is_some() {
            if !prelude {
                out.push(copy);
            }
            return;
        }
        let table = self.cx.table;
        let own = table.impls().iter().enumerate().find(|(_, imp)| {
            imp.methods.contains_key(name)
                && imp.self_ty.named() == Some(*sym)
                && table.impl_applies(imp, ty).is_some()
        });
        if let (Some((i, _)), false) = (own, prelude) {
            out.push(BodyOwner::ImplMethod { imp: i as u32, name: name.to_owned() });
            return;
        }
        if prelude {
            return args.iter().for_each(|a| self.held_with(a, name, out, seen));
        }
        if let Some(s) = table.struct_sig(*sym) {
            for f in table.field_types(*sym, args, &s.fields) {
                self.held_with(&f, name, out, seen);
            }
        }
        if let Some(ItemSig::Union { variants, .. }) = table.get(*sym) {
            for v in variants {
                for f in table.payload_types(*sym, args, v) {
                    self.held_with(&f, name, out, seen);
                }
            }
        }
    }

    /// The bodies a call may run: the callee's own, or for a trait's method, every
    /// implementation that may be the one, and for a `virtual` method every override.
    fn targets(&self, callee: &Callee) -> Result<Vec<BodyOwner>, String> {
        let table = self.cx.table;
        let res = self.cx.res;
        if let Callee::Value(_) = callee {
            return Err("calls a function value, which this cannot see into".to_owned());
        }
        let Some((_, owner)) = callee_owner(res, callee) else { return Ok(Vec::new()) };
        let (trait_sym, name, self_ty) = match (&owner, callee) {
            (BodyOwner::TraitDefaults { owner: t, name }, Callee::Method { recv, .. }) => {
                (*t, name.clone(), Some(self.body.ty(*recv).peeled_refs().clone()))
            }
            (BodyOwner::TraitDefaults { owner: t, name }, Callee::TraitFn { self_ty, .. }) => {
                (*t, name.clone(), Some(self_ty.clone()))
            }
            (BodyOwner::TraitDefaults { owner: t, name }, _) => (*t, name.clone(), None),
            (BodyOwner::Method { owner: o, name }, _) => {
                let dynamic = table
                    .methods_sig(*o)
                    .and_then(|s| s.methods.get(name))
                    .is_some_and(|s| s.dispatch != dz_ast::Dispatch::Static);
                if !dynamic {
                    return Ok(vec![owner.clone()]);
                }
                // Every override of the name is a body the call may run: the type's own, one it
                // inherits, and those of the types that inherit from it. Another type's method of
                // the same name is not, as `std`'s private `sort` was taken to be.
                let related = |t: SymbolId| {
                    t == *o || table.inherits_from(t, *o) || table.inherits_from(*o, t)
                };
                let all = self
                    .cx
                    .hir
                    .bodies()
                    .filter(|(_, b)| {
                        matches!(&b.owner, BodyOwner::Method { owner: t, name: n }
                            if n == name && related(*t))
                    })
                    .map(|(_, b)| b.owner.clone())
                    .collect();
                return Ok(all);
            }
            _ => return Ok(vec![owner]),
        };
        Ok(self.implementing(trait_sym, &name, self_ty.as_ref()))
    }

    /// The bodies of `trait_sym`'s method `name`, on a value of type `self_ty`.
    fn implementing(
        &self,
        trait_sym: SymbolId,
        name: &str,
        self_ty: Option<&Ty>,
    ) -> Vec<BodyOwner> {
        let (table, res) = (self.cx.table, self.cx.res);
        // A concrete receiver runs the implementations that apply to it; a type parameter
        // or a trait object any of them.
        let concrete = self_ty.filter(|t| match t {
            Ty::Param(_) => false,
            Ty::Named { sym, .. } => res.symbol(*sym).kind != dz_resolve::SymbolKind::Trait,
            _ => true,
        });
        let mut out: Vec<BodyOwner> = table
            .impls()
            .iter()
            .enumerate()
            .filter(|(_, imp)| {
                imp.trait_ref.trait_sym == trait_sym
                    && imp.methods.contains_key(name)
                    && concrete.is_none_or(|t| table.impl_applies(imp, t).is_some())
            })
            .map(|(i, _)| BodyOwner::ImplMethod { imp: i as u32, name: name.to_owned() })
            .collect();
        out.push(BodyOwner::TraitDefaults { owner: trait_sym, name: name.to_owned() });
        out
    }

    /// A copy taken by value that placement did not place is built on the heap.
    fn copies(&mut self) {
        let (table, res) = (self.cx.table, self.cx.res);
        for e in std::mem::take(&mut self.by_value) {
            let node = self.body.expr(e);
            let place = matches!(
                node.kind,
                hir::ExprKind::Local(_)
                    | hir::ExprKind::Field { .. }
                    | hir::ExprKind::TupleIndex { .. }
                    | hir::ExprKind::Index { .. }
                    | hir::ExprKind::Deref(_)
            );
            if place && placed_copy(table, res, &node.ty) && !self.sites.contains_key(&e) {
                self.heap(node.span, "a copy, built on the heap".to_owned());
            }
        }
    }

    /// Each `drop` the body runs ([`DropPoints`]): one that allocates counts.
    fn drops(&mut self) {
        let points = DropPoints::of(self.body, self.cx.table);
        let mut locals: Vec<LocalId> = points.locals.iter().copied().collect();
        locals.sort_by_key(|l| l.0);
        for l in locals {
            let local = self.body.local(l);
            let name = format!("the drop of `{}`", local.name);
            self.drop_at(local.span, name, &local.ty, self.local_root(l));
        }
        let mut replaced: Vec<(&StmtId, &Ty)> = points.replaced.iter().collect();
        replaced.sort_by_key(|(s, _)| s.0);
        for (s, ty) in replaced {
            let hir::StmtKind::Assign { target, .. } = self.body.stmt(*s).kind else { continue };
            let name = "the drop of what this replaces".to_owned();
            self.drop_at(self.body.expr(target).span, name, ty, self.root(target));
        }
        let mut walked: Vec<(&StmtId, &Ty)> = points.walked.iter().collect();
        walked.sort_by_key(|(s, _)| s.0);
        for (s, ty) in walked {
            let hir::StmtKind::For { subject, .. } = self.body.stmt(*s).kind else { continue };
            let name = "the drop of the iterator this loop takes".to_owned();
            self.drop_at(self.body.expr(subject).span, name, ty, Root::default());
        }
        let mut after: Vec<(&ExprId, &Vec<Ty>)> = points.after.iter().collect();
        after.sort_by_key(|(e, _)| e.0);
        for (e, tys) in after {
            for ty in tys {
                let name = "the drop of what this makes".to_owned();
                self.drop_at(self.body.expr(*e).span, name, ty, Root::default());
            }
        }
    }

    fn drop_at(&mut self, at: Span, name: String, ty: &Ty, recv: Root) {
        let mut found = Vec::new();
        self.drops_of(ty, &mut found, &mut Vec::new());
        self.implicit(at, name, found, recv);
    }

    fn drops_of(&self, ty: &Ty, out: &mut Vec<BodyOwner>, seen: &mut Vec<Ty>) {
        let (sym, args) = match ty {
            Ty::Array { elem: inner, .. } | Ty::Optional(inner) | Ty::Fallible(inner) => {
                return self.drops_of(inner, out, seen);
            }
            Ty::Tuple(parts) => return parts.iter().for_each(|p| self.drops_of(p, out, seen)),
            Ty::Named { sym, args } => (sym, args),
            _ => return,
        };
        if seen.contains(ty) || seen.len() > 8 {
            return;
        }
        seen.push(ty.clone());
        let table = self.cx.table;
        let prelude = self.cx.res.symbol(*sym).module == self.cx.res.prelude;
        // `std`'s drops free, through the allocator their value keeps; freeing is not
        // allocating. A program's own may do anything.
        if !prelude {
            if let Some(imp) = table.drop_impl(*sym) {
                for owner in [
                    BodyOwner::Drop(*sym),
                    BodyOwner::ImplMethod { imp: imp as u32, name: "drop".to_owned() },
                ] {
                    if self.cx.hir.find(&owner).is_some() {
                        out.push(owner);
                    }
                }
            }
        }
        if let Some(s) = table.struct_sig(*sym) {
            for f in table.field_types(*sym, args, &s.fields) {
                self.drops_of(&f, out, seen);
            }
        }
        if let Some(ItemSig::Union { variants, .. }) = table.get(*sym) {
            for v in variants {
                for f in table.payload_types(*sym, args, v) {
                    self.drops_of(&f, out, seen);
                }
                if let Some(c) = v.carries {
                    self.drops_of(&Ty::plain(c), out, seen);
                }
            }
        }
        // A container of `std`'s drops what it holds, which is behind a pointer.
        if prelude {
            args.iter().for_each(|a| self.drops_of(a, out, seen));
        }
    }
}

/// The expressions directly under an expression, its blocks' statements left out.
fn children(kind: &hir::ExprKind) -> Vec<ExprId> {
    use hir::ExprKind as K;
    match kind {
        K::Field { base, .. }
        | K::TupleIndex { base, .. }
        | K::Len(base)
        | K::DataPtr(base)
        | K::Deref(base)
        | K::Move(base)
        | K::Spread { base, .. }
        | K::Ref { place: base, .. }
        | K::Unary { operand: base, .. }
        | K::Cast { operand: base, .. } => vec![*base],
        K::Index { base, index } => vec![*base, *index],
        K::SliceRange { base, start, end } => {
            [Some(*base), *start, *end].into_iter().flatten().collect()
        }
        K::Binary { lhs, rhs, .. } => vec![*lhs, *rhs],
        K::Range { start, end, .. } => [*start, *end].into_iter().flatten().collect(),
        K::StructLit { fields, .. } | K::UnionVariant { payload: fields, .. } => {
            fields.iter().flatten().copied().collect()
        }
        K::Expand { over, pattern, .. } => over.iter().copied().chain([*pattern]).collect(),
        K::Tuple(parts)
        | K::ArrayLit(parts)
        | K::Expanded(parts)
        | K::Closure { env: parts, .. }
        | K::Builtin { args: parts, .. }
        | K::Intrinsic { args: parts, .. } => parts.clone(),
        K::Call { callee, args } => {
            let mut v = match callee {
                Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => vec![*recv],
                Callee::Value(f) => vec![*f],
                _ => Vec::new(),
            };
            v.extend(args.iter().copied());
            v
        }
        K::If { cond, .. } => vec![*cond],
        K::IfLet { operand, .. } => vec![*operand],
        K::Switch { subject, arms, .. } => {
            std::iter::once(*subject).chain(arms.iter().flat_map(|a| a.values.clone())).collect()
        }
        K::Guarded { init, value, .. } => vec![*init, *value],
        K::Formatted { args, .. } => args.clone(),
        K::Or { operand, clause } => match clause {
            hir::OrClause::Value(v) => vec![*operand, *v],
            _ => vec![*operand],
        },
        K::Return(Some(v)) => vec![*v],
        _ => Vec::new(),
    }
}

/// The blocks an expression runs.
fn blocks_of(kind: &hir::ExprKind) -> Vec<BlockId> {
    use hir::ExprKind as K;
    match kind {
        K::Block(b) => vec![*b],
        K::If { then, else_branch, .. } | K::IfLet { then, else_branch, .. } => {
            std::iter::once(*then).chain(*else_branch).collect()
        }
        K::Switch { arms, default, .. } => arms.iter().map(|a| a.body).chain(*default).collect(),
        K::Formatted { body, .. } => vec![*body],
        K::Or { clause: hir::OrClause::Block { body, .. }, .. } => vec![*body],
        _ => Vec::new(),
    }
}
