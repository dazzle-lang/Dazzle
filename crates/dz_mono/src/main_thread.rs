//! The main thread's rule asked of the instances (spec §22.5, T-1160).
//!
//! A generic body is checked once, where `T`'s `drop` is not known, so `fn churn<T>() { let x: T }`
//! says nothing of the main thread, and `spawn(churn<D>)` ran a `#[main_thread]` drop on another.
//! What an instance can do that its template could not say is one thing: build a value of a type
//! the caller chose, at its default. Any other value of such a type came from somewhere that the
//! checker held to the rule, and none of them crosses (§22.2), so whoever has one is on the main
//! thread. So this looks for the instances that build one, follows the calls that reach them up to
//! the code that chose the type, and says it there:
//!
//! - a call, from a function that does not say `#[main_thread]` (`DZ0592`), or on another thread
//!   (`DZ0598`);
//! - a function value whose type does not say it (`DZ0594`);
//! - a method an `impl`, an `override`, a `clone` or a `drop` gives, which something that does not
//!   say it may run (`DZ0595`).

use std::collections::HashSet;

use dz_ast::Dispatch;
use dz_check::{type_name, FnSig, ItemSig, TypeTable};
use dz_diag::{codes, Diagnostic, Diagnostics, Label};
use dz_flow::implicit::{Built, Defaults};
use dz_hir::ty::{MainThread, Ty};
use dz_hir::{walk, Body, BodyOwner, Callee, ExprId, ExprKind, Hir, StmtId, StmtKind};
use dz_resolve::{Resolution, SymbolId};

use crate::graph::{Graph, Node, Place};

/// Whether any type of the program's has something only the main thread may do to a value of it.
/// Where none has, there is nothing to ask an instance.
pub(crate) fn concerns(res: &Resolution, table: &TypeTable) -> bool {
    (0..res.symbols.len()).any(|i| {
        let sym = SymbolId(i as u32);
        matches!(table.get(sym), Some(ItemSig::Struct(_))) && built_on_main(table, sym)
    })
}

/// Whether the program's text gives a generic such a type anywhere, or an `impl` of a trait does: a
/// quick look at what the checker made, before every instance is written out only to be asked. It
/// may say yes of a program that has none to blame, and [`check`] then finds none.
pub(crate) fn may_be_chosen(res: &Resolution, table: &TypeTable, hir: &Hir) -> bool {
    let is_std = |file| res.module_of_file(file) == Some(res.prelude);
    let found = concerned(res, table);
    let of = |t: &Ty| names_one(&found, t);
    let given = |t: &Ty| parts(t).into_iter().any(of);
    let in_impls = table.impls().iter().filter(|i| !is_std(i.file)).any(|i| {
        let Ty::Named { sym, .. } = i.self_ty.peeled() else { return true };
        // A default body of the trait's builds a `Self`.
        let own_drop = table.drop_impl(*sym).is_some_and(|d| std::ptr::eq(&table.impls()[d], i));
        !own_drop && of(&i.self_ty)
            || i.assoc_types.iter().filter_map(|a| a.ty.as_ref()).any(of)
            || i.trait_ref.args.iter().any(of)
    });
    // What a field is built as needs no expression.
    let in_types = (0..res.symbols.len())
        .map(|i| SymbolId(i as u32))
        .any(|s| !is_std(res.symbol(s).file) && field_types(table, s).iter().any(given));
    in_impls
        || in_types
        || hir.bodies().filter(|(_, b)| !is_std(b.file)).any(|(_, b)| {
            b.with_closures().into_iter().any(|b| {
                b.exprs.iter().any(|e| {
                    given(&e.ty)
                        || match &e.kind {
                            ExprKind::Call { callee, .. } => match callee {
                                Callee::Fn { type_args, .. } => type_args.iter().any(of),
                                Callee::Assoc { type_args, method_args, .. } => {
                                    type_args.iter().chain(method_args).any(of)
                                }
                                Callee::Method { method_args, .. } => method_args.iter().any(of),
                                Callee::TraitFn { self_ty, method_args, .. } => {
                                    of(self_ty) || method_args.iter().any(of)
                                }
                                _ => false,
                            },
                            ExprKind::FnItem { type_args, .. } => type_args.iter().any(of),
                            ExprKind::MethodItem { owner_args, method_args, .. } => {
                                owner_args.iter().chain(method_args).any(of)
                            }
                            _ => false,
                        }
                })
            })
        })
}

/// The arguments of `t`, or of what it points at or wraps.
fn parts(t: &Ty) -> Vec<&Ty> {
    match t.peeled() {
        Ty::Optional(t) | Ty::Fallible(t) | Ty::Array { elem: t, .. } => parts(t),
        Ty::Slice { elem: t, .. } => parts(t),
        Ty::Tuple(all) => all.iter().flat_map(parts).collect(),
        Ty::Named { args, .. } => args.iter().collect(),
        _ => Vec::new(),
    }
}

/// Each struct and union whose default, or a part of it, may be the main thread's to build, going by
/// the types its fields are written with: one that names such a type anywhere is taken for one.
fn concerned(res: &Resolution, table: &TypeTable) -> HashSet<SymbolId> {
    let all: Vec<SymbolId> = (0..res.symbols.len()).map(|i| SymbolId(i as u32)).collect();
    let is_struct = |s: SymbolId| matches!(table.get(s), Some(ItemSig::Struct(_)));
    let mut found: HashSet<SymbolId> =
        all.iter().copied().filter(|s| is_struct(*s) && built_on_main(table, *s)).collect();
    loop {
        let before = found.len();
        for &s in &all {
            if !found.contains(&s) && field_types(table, s).iter().any(|t| names_one(&found, t)) {
                found.insert(s);
            }
            // What a base may really be (spec §7.3).
            if let Some(base) = table.struct_sig(s).and_then(|sig| sig.base) {
                if found.contains(&s) {
                    found.insert(base);
                }
            }
        }
        if found.len() == before {
            return found;
        }
    }
}

/// The types a struct or a union is written to hold.
fn field_types(table: &TypeTable, s: SymbolId) -> Vec<Ty> {
    match table.get(s) {
        Some(ItemSig::Struct(sig)) => sig.fields.iter().map(|f| f.ty.clone()).collect(),
        Some(ItemSig::Union { variants, .. }) => {
            let args: Vec<Ty> =
                table.type_params(s).iter().map(|g| Ty::Param(g.param.clone())).collect();
            variants.iter().flat_map(|v| table.payload_types(s, &args, v)).collect()
        }
        _ => Vec::new(),
    }
}

/// Whether `t` names a type of `found`, itself or in what it is written with.
fn names_one(found: &HashSet<SymbolId>, t: &Ty) -> bool {
    let of = |t: &Ty| names_one(found, t);
    match t.peeled() {
        Ty::Optional(t) | Ty::Fallible(t) | Ty::Array { elem: t, .. } => of(t),
        Ty::Slice { elem: t, .. } => of(t),
        Ty::Tuple(all) => all.iter().any(of),
        Ty::Named { sym, args } => found.contains(sym) || args.iter().any(of),
        _ => false,
    }
}

/// Whether a `sym` may be built at its default only on the main thread, for a reason of its own:
/// its `drop`, or the constructor a default runs.
fn built_on_main(table: &TypeTable, sym: SymbolId) -> bool {
    table.own_drop_on_main_thread(sym) || table.default_ctor_on_main_thread(sym)
}

/// Each constructor that runs the default of a field which is the main thread's to build, and does not
/// say `#[main_thread]` (T-1644). The checker asks the same of a literal and of a `let`; but which
/// fields a constructor builds by its opening statements goes by every field's default, so it is
/// asked once the bodies are there.
pub(crate) fn constructors(res: &Resolution, table: &TypeTable, hir: &Hir) -> Diagnostics {
    let mut out = Diagnostics::new();
    let found = concerned(res, table);
    let has = |o: &BodyOwner| hir.find(o).is_some();
    let defaults = Defaults { table, res, has: &has };
    for (_, b) in hir.bodies() {
        let BodyOwner::Ctor { owner, index } = b.owner else { continue };
        if !found.contains(&owner) || res.module_of_file(b.file) == Some(res.prelude) {
            continue;
        }
        let Some(sig) = table.struct_sig(owner).and_then(|s| s.ctors.get(index)) else { continue };
        if sig.main_thread {
            continue;
        }
        let args: Vec<Ty> =
            table.type_params(owner).iter().map(|g| Ty::Param(g.param.clone())).collect();
        let mut made = Built::default();
        defaults.left_by_ctor(hir, b, owner, &args, &mut made);
        through_unwritten(&defaults, &mut made);
        let of = made.types.iter().find(|t| match t {
            Ty::Named { sym, .. } => table.default_ctor_on_main_thread(*sym),
            _ => false,
        });
        if let Some(t) = of {
            let text = format!(
                "builds a `{}` at its default first, whose constructor runs on the main thread only",
                type_name(res, t)
            );
            out.push(not_declared(&res.symbol(owner).name).at(b.file, sig.span, text));
        }
    }
    out
}

/// Adds to `out` what the defaults in it that nobody wrote run: the checker wrote each, a body of its
/// own, which says nothing of what it needs (T-1644).
fn through_unwritten(defaults: &Defaults, out: &mut Built) {
    let table = defaults.table;
    let mut i = 0;
    while i < out.bodies.len() {
        if let BodyOwner::FieldDefault { owner, index } = out.bodies[i] {
            let fields = table.struct_sig(owner).map(|s| s.fields.as_slice()).unwrap_or_default();
            if fields.get(index).is_some_and(|f| !f.has_default) {
                let types = table.field_types(owner, &out.args[i], fields);
                defaults.built(&types[index], out, 0);
            }
        }
        i += 1;
    }
}

/// How a body reaches what an edge or a need is of.
#[derive(Clone, Copy, PartialEq)]
enum How {
    /// On the thread that runs the body.
    Here,
    /// On another: a pass, or a call of a `parallel` block.
    Elsewhere,
    /// Named as a value, whose type does not say `#[main_thread]`: it may run anywhere.
    Value,
}

struct Edge {
    to: usize,
    how: How,
    at: Place,
    /// The types it reaches `to` at were chosen in this body's own text, rather than by whoever
    /// asked for the instance the body is.
    chosen: bool,
}

/// Why something needs the main thread, and where it is built.
#[derive(Clone)]
struct Why {
    text: String,
    at: Place,
}

/// What is known of one node of the graph.
struct Facts {
    /// It says `#[main_thread]`, or is run by nothing but the main thread.
    marked: bool,
    /// What this may be run through that does not say it, `Clone::clone`.
    through: Option<String>,
    direct: Vec<(How, Why)>,
    edges: Vec<Edge>,
    /// Why the thread that runs it must be the main one, where it does not say so.
    need: Option<Why>,
    /// Why no thread may run it: it needs the main thread on another.
    never: Option<Why>,
}

pub(crate) fn check(g: &Graph) -> Diagnostics {
    // Most programs have such a type and no instance that builds one, and then nothing is followed.
    if !g.nodes.iter().any(|n| n.asked.is_some() && builds_one(g, n)) {
        return Diagnostics::new();
    }
    let mut all: Vec<Facts> = g.nodes.iter().map(|n| facts(g, n)).collect();
    settle(g, &mut all);
    report(g, &all)
}

/// Whether the body of `node` itself builds what only the main thread may.
fn builds_one(g: &Graph, node: &Node) -> bool {
    let mut found = Found::new(g, node, true);
    found.all();
    !found.direct.is_empty()
}

/// A node's needs of its own, and what it reaches.
fn facts(g: &Graph, node: &Node) -> Facts {
    let owner = &node.body.owner;
    let sig = g.sig(owner);
    let mut found = Found::new(g, node, false);
    found.far = dz_flow::given::run_elsewhere(node.body, g.table, g.res);
    found.all();
    let (direct, mut edges) = (found.direct, found.edges);
    for e in &mut edges {
        e.chosen = chosen_at(g, node, e.at);
    }
    // A static is built before `main` starts another thread, but for one each thread builds.
    let first = matches!(owner, BodyOwner::Static(s) if !g.table.is_thread_local(*s));
    Facts {
        marked: first || sig.is_some_and(|s| s.main_thread || s.entry_point && !s.any_thread),
        through: through(g, owner, sig),
        direct,
        edges,
        need: None,
        never: None,
    }
}

/// What may run `owner` without saying that it is the main thread's.
fn through(g: &Graph, owner: &BodyOwner, sig: Option<&FnSig>) -> Option<String> {
    let name_of = |s: SymbolId| g.res.symbol(s).name.as_str();
    match owner {
        BodyOwner::Copy(_) => Some("`Clone::clone`".to_owned()),
        // A `drop` runs wherever a value dies.
        BodyOwner::Drop(_) => Some("`Drop::drop`".to_owned()),
        BodyOwner::ImplMethod { imp, name } => {
            let t = g.table.impls()[*imp as usize].trait_ref.trait_sym;
            let theirs = g.table.struct_sig(t)?.methods.get(name)?;
            (!theirs.main_thread).then(|| format!("`{}::{name}`", name_of(t)))
        }
        BodyOwner::Method { owner, name }
            if sig.is_some_and(|s| s.dispatch == Dispatch::Override) =>
        {
            let name = crate::base_name(name);
            g.table.with_bases(*owner).into_iter().skip(1).find_map(|b| {
                let s = g.table.struct_sig(b)?;
                let theirs = s.methods.get(s.overloads.get(name)?.first()?)?;
                (!theirs.main_thread).then(|| format!("`{}::{name}`", name_of(b)))
            })
        }
        _ => None,
    }
}

/// Follows each need up, to where nothing more changes: each node takes one at most.
fn settle(g: &Graph, all: &mut [Facts]) {
    loop {
        let mut changed = false;
        for i in 0..all.len() {
            let node = &all[i];
            // The checker holds a body that is no instance to its own.
            let direct = g.nodes[i].asked.is_some().then_some(&node.direct).into_iter().flatten();
            let mut need = None;
            let mut never = None;
            for (how, why) in direct {
                let slot = if *how == How::Here { &mut need } else { &mut never };
                slot.get_or_insert_with(|| why.clone());
            }
            // Said where the type is chosen, and no further up.
            for e in node.edges.iter().filter(|e| !e.chosen) {
                let to = &all[e.to];
                if let Some(why) = &to.never {
                    never.get_or_insert_with(|| why.clone());
                }
                if let Some(why) = to.need.as_ref().filter(|_| !to.marked) {
                    let slot = if e.how == How::Here { &mut need } else { &mut never };
                    slot.get_or_insert_with(|| why.clone());
                }
            }
            let node = &mut all[i];
            if node.need.is_none() && need.is_some() {
                node.need = need;
                changed = true;
            }
            if node.never.is_none() && never.is_some() {
                node.never = never;
                changed = true;
            }
        }
        if !changed {
            return;
        }
    }
}

/// See [`Edge::chosen`].
fn chosen_at(g: &Graph, from: &Node, at: Place) -> bool {
    if from.asked.is_none() {
        return true;
    }
    // A default an `impl` inherits has no template of its own: `Self` chose its types.
    let Some(template) = g.hir.find(&from.body.owner) else { return false };
    // `std`'s code is the same for every program, so it is never the one to say.
    if g.is_std(template.file) {
        return false;
    }
    let open = |ts: &[Ty]| ts.iter().any(Ty::has_params);
    // The same place of the text: a `#for`'s copies have ids of their own.
    template.with_closures().into_iter().all(|b| {
        b.exprs.iter().filter(|x| (b.file, x.span) == at).all(|x| match &x.kind {
            ExprKind::Call { callee, .. } => match callee {
                Callee::Fn { type_args, .. } => !open(type_args),
                Callee::Assoc { type_args, method_args, .. } => {
                    !open(type_args) && !open(method_args)
                }
                Callee::Method { recv, method_args, .. } => {
                    !b.ty(*recv).has_params() && !open(method_args)
                }
                Callee::BaseMethod { recv, .. } => !b.ty(*recv).has_params(),
                Callee::Ctor { .. } => !x.ty.has_params(),
                _ => true,
            },
            ExprKind::FnItem { type_args, .. } => !open(type_args),
            ExprKind::MethodItem { owner_args, method_args, .. } => {
                !open(owner_args) && !open(method_args)
            }
            _ => !x.ty.has_params(),
        })
    })
}

fn report(g: &Graph, all: &[Facts]) -> Diagnostics {
    let mut out = Diagnostics::new();
    let mut said: HashSet<Place> = HashSet::new();
    for (node, facts) in g.nodes.iter().zip(all) {
        for e in facts.edges.iter().filter(|e| e.chosen) {
            let to = &all[e.to];
            let need = to.need.as_ref().filter(|_| !to.marked);
            let Some(why) = to.never.as_ref().or(need) else { continue };
            if to.never.is_none() && e.how == How::Here && facts.marked {
                continue;
            }
            if !said.insert(e.at) {
                continue;
            }
            let reached = &g.nodes[e.to];
            let shown = g.name(&reached.body.owner, &reached.args);
            let elsewhere = to.never.is_some() || e.how == How::Elsewhere;
            let own = || g.name(&node.body.owner, &node.args);
            let event = is_event(&node.body.owner);
            let d = match (&facts.through, e.how) {
                (_, How::Value) => value(),
                _ if elsewhere => on_another_thread(),
                _ if event.is_some() => not_in_event(event.unwrap_or_default()),
                (Some(theirs), _) => not_in_trait(&own(), theirs),
                _ => not_declared(&own()),
            };
            out.push(because(g, d, e.at, &shown, why));
        }
        // What may be run by code that does not say it, at the types it was asked for.
        let (Some(theirs), Some(asked)) = (&facts.through, node.asked) else { continue };
        let Some(why) = facts.need.as_ref().filter(|_| !facts.marked) else { continue };
        if said.insert(asked) {
            let shown = g.name(&node.body.owner, &node.args);
            out.push(because(g, not_in_trait(&shown, theirs), asked, &shown, why));
        }
    }
    out
}

/// `d` with what `shown` builds as its label, and where, when that is the program's text.
fn because(g: &Graph, d: Diagnostic, at: Place, shown: &str, why: &Why) -> Diagnostic {
    let d = d.at(at.0, at.1, format!("`{shown}` {}", why.text));
    if why.at == at || g.is_std(why.at.0) {
        return d;
    }
    d.with_label(Label::secondary(why.at.0, why.at.1, "built here"))
}

fn not_declared(name: &str) -> Diagnostic {
    Diagnostic::error(
        codes::MAIN_THREAD_NOT_DECLARED,
        format!("`{name}` runs on the main thread only, and does not say so"),
    )
    .with_help(
        "a function that calls one which needs the main thread, at the types it is called with, \
         is written `#[main_thread]`, so no other thread ever runs it (spec §22.5)",
    )
}

fn on_another_thread() -> Diagnostic {
    Diagnostic::error(
        codes::PARALLEL_MAIN_THREAD,
        "this runs on another thread, and it needs the main thread",
    )
    .with_help(
        "a value whose `drop` or constructor is `#[main_thread]` is made and dies on the main \
         thread: do this before or after the parallel code, or use another type there (spec \
         §22.3, §22.5)",
    )
}

fn value() -> Diagnostic {
    Diagnostic::error(
        codes::MAIN_THREAD_FN_VALUE,
        "this function runs on the main thread only, and the function type does not say so",
    )
    .with_help(
        "a function type without `#[main_thread]` may be called on any thread; write the type \
         `#[main_thread] fn(…)`, or use a type that any thread may make and drop (spec §22.5)",
    )
}

/// The event whose handler `owner` is, `on request`.
fn is_event(owner: &BodyOwner) -> Option<&str> {
    match owner {
        BodyOwner::ImplMethod { name, .. } if name.starts_with(dz_ast::EVENT) => Some(name),
        _ => None,
    }
}

fn not_in_event(name: &str) -> Diagnostic {
    Diagnostic::error(
        codes::MAIN_THREAD_NOT_IN_TRAIT,
        format!("`{name}` may run on many threads at once, and this needs the main one"),
    )
    .with_help(
        "its library calls it from any thread, with the state lent as `&`, so it may not make a value          that is the main thread's: do that in an event that is lent `&mut` (spec §3.1, §22.5)",
    )
}

fn not_in_trait(name: &str, theirs: &str) -> Diagnostic {
    Diagnostic::error(
        codes::MAIN_THREAD_NOT_IN_TRAIT,
        format!("`{name}` runs on the main thread only, and {theirs} may run on any"),
    )
    .with_help(format!(
        "a call through {theirs} may run on any thread, so what implements it may not make a value \
         that is the main thread's (spec §22.5)"
    ))
}

/// What one node's body builds and reaches.
struct Found<'g, 'a> {
    from: &'g Node<'a>,
    g: &'g Graph<'a>,
    /// The closures of the body that another thread may run.
    far: Vec<BodyOwner>,
    direct: Vec<(How, Why)>,
    edges: Vec<Edge>,
    /// Only `direct` is asked for.
    no_edges: bool,
}

impl<'g, 'a> Found<'g, 'a> {
    fn new(g: &'g Graph<'a>, from: &'g Node<'a>, no_edges: bool) -> Self {
        Found { from, g, far: Vec::new(), direct: Vec::new(), edges: Vec::new(), no_edges }
    }

    fn all(&mut self) {
        let from = self.from;
        self.body(from.body, How::Here);
        match &from.body.owner {
            BodyOwner::Ctor { owner, .. } => self.ctor(*owner),
            // It runs on a value at its defaults (spec §6.2).
            BodyOwner::Copy(owner) => self.fields(*owner),
            _ => {}
        }
    }

    fn body(&mut self, b: &Body, whole: How) {
        // What of this body runs on another thread: the passes of a `parallel for`, and the calls
        // of a `parallel` block, though not their arguments (spec §22.3).
        let mut elsewhere: HashSet<ExprId> = HashSet::new();
        let mut stmts_elsewhere: HashSet<StmtId> = HashSet::new();
        for s in &b.stmts {
            match &s.kind {
                StmtKind::Parallel { calls, .. } => elsewhere.extend(calls),
                StmtKind::For { parallel: true, body, .. } => {
                    elsewhere.extend(walk::block_exprs(b, *body));
                    stmts_elsewhere.extend(walk::block_stmts(b, *body));
                }
                _ => {}
            }
        }
        for i in 0..b.exprs.len() {
            let e = ExprId(i as u32);
            self.expr(b, e, if elsewhere.contains(&e) { How::Elsewhere } else { whole });
        }
        for i in 0..b.stmts.len() {
            let s = StmtId(i as u32);
            let how = if stmts_elsewhere.contains(&s) { How::Elsewhere } else { whole };
            self.built((b.file, b.stmt(s).span), how, |d, out| d.at_stmt(b, s, out));
        }
    }

    fn expr(&mut self, b: &Body, e: ExprId, how: How) {
        let node = b.expr(e);
        let at = (b.file, node.span);
        self.built(at, how, |d, out| d.at_expr(b, e, out));
        match &node.kind {
            _ if self.no_edges && !matches!(node.kind, ExprKind::Closure { .. }) => {}
            ExprKind::Closure { index, .. } => {
                if let Some(c) = b.closures.get(*index) {
                    let far = self.far.contains(&c.owner);
                    self.body(c, if far { How::Elsewhere } else { how });
                }
            }
            // A trait's method is an `impl`'s, which is held to its trait.
            ExprKind::Call { callee, .. } => {
                if let Some((owner, args)) = self.g.callee(b, e, callee) {
                    self.edge(owner, args, how, at);
                }
            }
            ExprKind::FnItem { sym, type_args } => {
                self.value(b, e, BodyOwner::Fn(*sym), type_args.clone());
            }
            ExprKind::MethodItem { owner, owner_args, name, method_args } => {
                let args = owner_args.iter().chain(method_args).cloned().collect();
                let name = b.method_key(e).unwrap_or(name).to_owned();
                self.value(b, e, BodyOwner::Method { owner: *owner, name }, args);
            }
            _ => {}
        }
    }

    /// The defaults a constructor builds before its own statements, and its base's constructor
    /// where it calls none.
    fn ctor(&mut self, owner: SymbolId) {
        let (b, args, table) = (self.from.body, self.from.args.clone(), self.g.table);
        let at = (b.file, b.span);
        let hir = self.g.hir;
        self.built(at, How::Here, |d, out| d.left_by_ctor(hir, b, owner, &args, out));
        let Some(base) = table.struct_sig(owner).and_then(|s| s.base) else { return };
        if b.base_init.is_some() {
            return;
        }
        let ctors = table.struct_sig(base).map(|s| s.ctors.as_slice()).unwrap_or_default();
        if let Some(index) = ctors.iter().position(|c| c.required() == 0) {
            let args = table.args_as(owner, &args, base);
            self.edge(BodyOwner::Ctor { owner: base, index }, args, How::Here, at);
        }
    }

    /// The default of each field of `owner`, whose body this is.
    fn fields(&mut self, owner: SymbolId) {
        let (b, args) = (self.from.body, self.from.args.clone());
        self.built((b.file, b.span), How::Here, |d, out| d.at_ctor_of(owner, &args, out));
    }

    /// `e`, `owner` named as a value: a call of it is held to its type, where that says it.
    fn value(&mut self, b: &Body, e: ExprId, owner: BodyOwner, args: Vec<Ty>) {
        if !args.is_empty() && !self.says_main(b, e) {
            self.edge(owner, args, How::Value, (b.file, b.expr(e).span));
        }
    }

    fn edge(&mut self, owner: BodyOwner, args: Vec<Ty>, how: How, at: Place) {
        // One that is no instance answers for itself.
        if args.is_empty() || self.no_edges {
            return;
        }
        if let Some(to) = self.g.find(&owner, &args) {
            self.edges.push(Edge { to, how, at, chosen: false });
        }
    }

    /// What building a default here runs, and whether it is the main thread's to build.
    fn built(&mut self, at: Place, how: How, ask: impl FnOnce(&Defaults, &mut Built)) {
        let (res, table) = (self.g.res, self.g.table);
        let has = |o: &BodyOwner| self.g.hir.find(o).is_some();
        let mut out = Built::default();
        let defaults = Defaults { table, res, has: &has };
        ask(&defaults, &mut out);
        through_unwritten(&defaults, &mut out);
        for t in &out.types {
            let Ty::Named { sym, .. } = t else { continue };
            if !built_on_main(table, *sym) {
                continue;
            }
            let shown = type_name(res, t);
            let which = if table.own_drop_on_main_thread(*sym) { "drop" } else { "constructor" };
            let text = format!("builds a `{shown}`, whose {which} runs on the main thread only");
            self.direct.push((how, Why { text, at }));
        }
        for (o, args) in out.bodies.into_iter().zip(out.args) {
            self.edge(o, args, how, at);
        }
    }

    /// Whether the function value `e` goes where the type says `#[main_thread] fn`.
    fn says_main(&self, b: &Body, e: ExprId) -> bool {
        let on_main = |t: &Ty| match t {
            Ty::Fn { main_thread, .. } => main_thread.0,
            Ty::Optional(t) => matches!(&**t, Ty::Fn { main_thread: MainThread(true), .. }),
            _ => false,
        };
        // A conversion between function types stands around it.
        let mut e = e;
        let around = |e: ExprId| {
            b.exprs.iter().position(|x| match &x.kind {
                ExprKind::Cast { operand, .. } | ExprKind::Move(operand) => *operand == e,
                _ => false,
            })
        };
        while let Some(i) = around(e) {
            e = ExprId(i as u32);
        }
        let table = self.g.table;
        on_main(b.ty(e))
            || b.stmts.iter().any(|s| match &s.kind {
                StmtKind::Let { local: Some(l), init: Some(x) } => {
                    *x == e && on_main(&b.local(*l).ty)
                }
                StmtKind::Assign { target, value, .. } => *value == e && on_main(b.ty(*target)),
                _ => false,
            })
            || b.exprs.iter().enumerate().any(|(i, x)| match &x.kind {
                ExprKind::Call { callee, args } => {
                    let Some(n) = args.iter().position(|a| *a == e) else { return false };
                    self.param(b, ExprId(i as u32), callee, n).is_some_and(|t| on_main(&t))
                }
                ExprKind::StructLit { ty, fields } => {
                    let Some(n) = fields.iter().position(|f| *f == Some(e)) else { return false };
                    let Some(s) = table.struct_sig(*ty) else { return false };
                    let types = table.field_types(*ty, &self.g.args_of(&x.ty, *ty), &s.fields);
                    types.get(n).is_some_and(on_main)
                }
                ExprKind::Return(Some(v)) => *v == e && on_main(&b.ret),
                _ => false,
            })
    }

    /// The type of parameter `n` of the call `e`.
    fn param(&self, b: &Body, e: ExprId, callee: &Callee, n: usize) -> Option<Ty> {
        if let Callee::Value(f) = callee {
            let Ty::Fn { params, .. } = b.ty(*f).peeled() else { return None };
            return params.get(n).cloned();
        }
        let table = self.g.table;
        let (owner, args) = self.g.callee(b, e, callee)?;
        let sig = self.g.sig(&owner)?;
        let of_type = match &owner {
            BodyOwner::Method { owner, .. } | BodyOwner::Ctor { owner, .. } => {
                table.type_params(*owner)
            }
            _ => &[],
        };
        let params = of_type.iter().chain(&sig.generics).map(|g| g.param.id);
        let map = params.zip(args).collect();
        sig.params.get(n).map(|p| table.subst(&p.ty, &map))
    }
}
