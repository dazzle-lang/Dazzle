//! Closures given to another thread (spec §22.7, T-1162).
//!
//! A `view fn`'s type says nothing of what the closure captured or does, so where one goes to
//! code that runs at once, the type has no answer to whether it may. A function that gives its own
//! `view fn` on says so with `lends` (§22.12), so every closure is met in the body that writes it:
//! here, each value that may hold a closure and reaches another thread is followed back to the
//! closures it may hold, whose captures are then held to what crosses (`DZ0599`), and whose bodies
//! must need nothing of the main thread (`DZ0598`).
//!
//! Following is by class and not by flow: two locals that may hold one closure are one class, from
//! the first line to the last. It can only take a value to hold more than it does. What a function
//! of the program returns, or puts in something it was lent, may be a closure that only its own
//! body shows, so that is refused.

use std::collections::{HashMap, HashSet};

use dz_check::{Crossing, TypeTable};
use dz_diag::{codes, Diagnostic, Diagnostics, Label};
use dz_hir::ty::{FnKills, Ty};
use dz_hir::{walk, Body, BodyOwner, Callee, ExprId, ExprKind, LocalId, StmtKind};
use dz_resolve::{Resolution, SymbolId, SymbolKind};
use dz_span::Span;

use crate::ties::call_signature;

/// What may hold a closure, in the body at the index.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Item {
    Local(usize, LocalId),
    /// The closure whose body is at the index.
    Closure(usize),
    /// What a call of the program's own function returns.
    Made(usize, ExprId),
}

struct Web<'a> {
    table: &'a TypeTable,
    res: &'a Resolution,
    /// The body, then every closure in it, at any depth.
    bodies: Vec<&'a Body>,
    /// Where each body's own closures begin in `bodies`.
    first: Vec<usize>,
    ids: HashMap<Item, usize>,
    items: Vec<Item>,
    /// Each item's class, by an item nearer its root.
    up: Vec<usize>,
}

/// A value that reaches another thread, by what it may hold, and where it is given.
struct Given {
    items: Vec<Item>,
    at: Span,
    /// The body that gives it, by its index.
    by: usize,
}

/// Report what `body`, no closure itself, gives to another thread that may not run there.
pub(crate) fn check(body: &Body, table: &TypeTable, res: &Resolution, diags: &mut Diagnostics) {
    let Some((mut web, given)) = Web::of(body, table, res) else { return };
    let mut said: HashSet<Item> = HashSet::new();
    for g in given {
        for item in web.reached(&g.items) {
            if !said.insert(item) {
                continue;
            }
            let found = match item {
                Item::Closure(c) => web.may_run_elsewhere(c, g.at),
                Item::Made(b, e) => Some(web.unknown(b, e, g.at)),
                Item::Local(b, l) => web.lent_unsaid(b, l, &g),
            };
            diags.extend(found);
        }
    }
}

/// The closures in `body` that code on another thread may run, by their owners.
pub fn run_elsewhere(body: &Body, table: &TypeTable, res: &Resolution) -> Vec<BodyOwner> {
    // Only its own are looked for: every instance of the program is asked, and few write any.
    if body.closures.is_empty() {
        return Vec::new();
    }
    let Some((mut web, given)) = Web::of(body, table, res) else { return Vec::new() };
    let items: Vec<Item> = given.into_iter().flat_map(|g| g.items).collect();
    web.reached(&items)
        .into_iter()
        .filter_map(|i| match i {
            Item::Closure(c) => Some(web.bodies[c].owner.clone()),
            _ => None,
        })
        .collect()
}

impl<'a> Web<'a> {
    /// `None` where nothing that may hold a closure reaches another thread, as in most bodies.
    fn of(
        body: &'a Body,
        table: &'a TypeTable,
        res: &'a Resolution,
    ) -> Option<(Web<'a>, Vec<Given>)> {
        let mut bodies = vec![body];
        let mut first = Vec::new();
        let mut i = 0;
        while i < bodies.len() {
            first.push(bodies.len());
            bodies.extend(bodies[i].closures.iter());
            i += 1;
        }
        let (ids, items, up) = Default::default();
        let mut web = Web { table, res, bodies, first, ids, items, up };
        let given: Vec<Given> = (0..web.bodies.len()).flat_map(|b| web.given_in(b)).collect();
        if given.is_empty() {
            return None;
        }
        for b in 0..web.bodies.len() {
            web.link(b);
        }
        Some((web, given))
    }

    fn holds(&self, ty: &Ty) -> bool {
        self.table.holds_view_fn(ty)
    }

    /// What `e` of body `b` may hold: every closure, and every local that may hold one, in it.
    fn parts(&self, b: usize, e: ExprId) -> Vec<Item> {
        let body = self.bodies[b];
        let one = |x: ExprId| match &body.expr(x).kind {
            ExprKind::Local(l) => self.holds(&body.local(*l).ty).then_some(Item::Local(b, *l)),
            ExprKind::Closure { index, .. } => Some(Item::Closure(self.first[b] + index)),
            ExprKind::Call { callee, .. } => {
                (self.holds(body.ty(x)) && !self.is_std(body, callee)).then_some(Item::Made(b, x))
            }
            _ => None,
        };
        walk::subtree(body, e).into_iter().filter_map(one).collect()
    }

    /// Whether a call runs `std`'s own code, which makes no closure of its own.
    fn is_std(&self, body: &Body, callee: &Callee) -> bool {
        let std = |s: SymbolId| self.res.symbol(s).module == self.res.prelude;
        // A trait's method is whoever's the type is.
        let of = |owner: SymbolId, on: &Ty| match self.res.symbol(owner).kind {
            SymbolKind::Trait => match on.peeled() {
                Ty::Named { sym, .. } => std(*sym) && std(owner),
                Ty::Param(_) | Ty::Assoc(_) | Ty::SelfTy => false,
                _ => std(owner),
            },
            _ => std(owner),
        };
        match callee {
            Callee::Fn { sym, .. } => std(*sym),
            Callee::Method { recv, owner, .. } | Callee::BaseMethod { recv, owner, .. } => {
                of(*owner, body.ty(*recv))
            }
            Callee::Assoc { owner, .. } | Callee::Ctor { owner, .. } => std(*owner),
            Callee::TraitFn { trait_sym, self_ty, .. } => of(*trait_sym, self_ty),
            Callee::Value(_) => false,
        }
    }

    /// The arguments of the call `e`, its receiver and the function value it calls included,
    /// that may hold a closure.
    fn inputs(&self, body: &Body, e: ExprId) -> Vec<ExprId> {
        walk::children(body, e).into_iter().filter(|x| self.holds(body.ty(*x))).collect()
    }

    /// What body `b` gives to another thread.
    fn given_in(&self, b: usize) -> Vec<Given> {
        let body = self.bodies[b];
        let mut out = Vec::new();
        let mut give = |e: ExprId| {
            out.push(Given { items: self.parts(b, e), at: body.expr(e).span, by: b });
        };
        for s in &body.stmts {
            match &s.kind {
                StmtKind::Parallel { calls, .. } => {
                    for c in calls {
                        self.inputs(body, *c).into_iter().for_each(&mut give);
                    }
                }
                StmtKind::For { parallel: true, subject, body: passes, one_of: None, .. } => {
                    if self.holds(body.ty(*subject)) {
                        give(*subject);
                    }
                    // What every pass shares. A closure made in a pass runs on its thread.
                    let own = declared_in(body, *passes);
                    for x in walk::block_exprs(body, *passes) {
                        if let ExprKind::Local(l) = body.expr(x).kind {
                            if !own.contains(&l) && self.holds(&body.local(l).ty) {
                                give(x);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        for i in 0..body.exprs.len() {
            let e = ExprId(i as u32);
            let ExprKind::Call { callee, args } = &body.expr(e).kind else { continue };
            if self.inputs(body, e).is_empty() {
                continue;
            }
            if let Callee::Value(f) = callee {
                // The clause of a function type: every argument, which can only be too many.
                let lends = matches!(body.ty(*f).peeled(),
                    Ty::Fn { kills: FnKills::Known { lends, .. }, .. } if !lends.is_empty());
                if lends {
                    args.iter().filter(|a| self.holds(body.ty(**a))).for_each(|a| give(*a));
                    continue;
                }
            }
            let Some(sig) = call_signature(body, callee, args, e, self.table, self.res) else {
                continue;
            };
            for path in &sig.sig.lends {
                let recv = match callee {
                    Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => Some(*recv),
                    _ => None,
                };
                let lent = match path.root.name.as_str() {
                    "self" if recv.is_some() => recv,
                    name => {
                        let at = sig.sig.params.iter().position(|p| p.name == name);
                        at.and_then(|i| args.get(i)).copied()
                    }
                };
                if let Some(a) = lent.filter(|a| self.holds(body.ty(*a))) {
                    give(a);
                }
            }
        }
        out
    }

    /// Makes one class of what body `b` may put in one place.
    fn link(&mut self, b: usize) {
        let body = self.bodies[b];
        let local =
            |web: &Self, l: LocalId| web.holds(&body.local(l).ty).then_some(Item::Local(b, l));
        for s in &body.stmts {
            match &s.kind {
                StmtKind::Let { local: Some(l), init: Some(e) } => {
                    let to = local(self, *l).into_iter().collect();
                    self.join(to, b, &[*e]);
                }
                StmtKind::LetTuple { locals: to, init: from }
                | StmtKind::For { bindings: to, subject: from, .. } => {
                    let to = to.iter().flatten().filter_map(|l| local(self, *l)).collect();
                    self.join(to, b, &[*from]);
                }
                StmtKind::Assign { target, value, .. } if self.holds(body.ty(*value)) => {
                    self.join(Vec::new(), b, &[*target, *value]);
                }
                _ => {}
            }
        }
        for (i, x) in body.exprs.iter().enumerate() {
            let e = ExprId(i as u32);
            match &x.kind {
                ExprKind::IfLet { binding: l, operand: from, .. }
                | ExprKind::Guarded { guard: l, init: from, .. } => {
                    let to = local(self, *l).into_iter().collect();
                    self.join(to, b, &[*from]);
                }
                ExprKind::Switch { subject, arms, .. } => {
                    let bound = arms.iter().filter_map(|a| a.binding);
                    let to = bound.filter_map(|l| local(self, l)).collect();
                    self.join(to, b, &[*subject]);
                }
                ExprKind::Formatted { args, params, .. } => {
                    for (a, p) in args.iter().zip(params) {
                        let to = local(self, *p).into_iter().collect();
                        self.join(to, b, &[*a]);
                    }
                }
                ExprKind::Expand { over, elem, .. } => {
                    let to: Vec<Item> = elem.iter().filter_map(|l| local(self, *l)).collect();
                    for o in over {
                        self.join(to.clone(), b, &[*o]);
                    }
                }
                // A closure holds each place it captured, which its body names as a parameter;
                // whoever calls it gives it the others.
                ExprKind::Closure { env, index } => {
                    let c = self.first[b] + index;
                    let own = self.bodies[c];
                    for (n, p) in own.params.iter().enumerate() {
                        if self.holds(&own.local(*p).ty) {
                            let from: Vec<ExprId> = env.get(n).copied().into_iter().collect();
                            self.join(vec![Item::Closure(c), Item::Local(c, *p)], b, &from);
                        }
                    }
                }
                // What it returns, its caller is given.
                ExprKind::Return(Some(v)) if b > 0 && self.holds(body.ty(*v)) => {
                    self.join(vec![Item::Closure(b)], b, &[*v]);
                }
                // A call may put what one argument holds in another, and in what it calls; and a
                // closure of its own where one is lent it to write.
                ExprKind::Call { callee, .. } => {
                    let given = self.inputs(body, e);
                    let writes = given.iter().any(|x| self.may_store(body, callee, *x));
                    let made = writes && !self.is_std(body, callee);
                    if made || given.len() > 1 {
                        let to = made.then_some(Item::Made(b, e)).into_iter().collect();
                        self.join(to, b, &given);
                    }
                }
                _ => {}
            }
        }
    }

    /// Whether the call may write what its input `x`, which may hold a closure, refers to.
    fn may_store(&self, body: &Body, callee: &Callee, x: ExprId) -> bool {
        match (body.ty(x), callee) {
            (
                _,
                Callee::Method { recv, owner, name, .. } | Callee::BaseMethod { recv, owner, name },
            ) if *recv == x => {
                let sig = self.table.methods_sig(*owner).and_then(|s| s.methods.get(name));
                sig.is_none_or(|s| s.takes_self == Some(true))
            }
            (Ty::Ref { mutable, .. } | Ty::Slice { mutable, .. } | Ty::Ptr { mutable, .. }, _) => {
                *mutable
            }
            _ => false,
        }
    }

    fn join(&mut self, mut items: Vec<Item>, b: usize, from: &[ExprId]) {
        // Bound to a place that can hold no closure.
        if items.is_empty() && from.len() < 2 {
            return;
        }
        items.extend(from.iter().flat_map(|e| self.parts(b, *e)));
        let ids: Vec<usize> = items.into_iter().map(|i| self.id(i)).collect();
        for pair in ids.windows(2) {
            let (x, y) = (self.root(pair[0]), self.root(pair[1]));
            self.up[x] = y;
        }
    }

    fn id(&mut self, item: Item) -> usize {
        let next = self.items.len();
        let id = *self.ids.entry(item).or_insert(next);
        if id == next {
            self.items.push(item);
            self.up.push(next);
        }
        id
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.up[i] != i {
            self.up[i] = self.up[self.up[i]];
            i = self.up[i];
        }
        i
    }

    /// Everything in a class with one of `items`, in the order it was met.
    fn reached(&mut self, items: &[Item]) -> Vec<Item> {
        let ids: Vec<usize> = items.iter().map(|i| self.id(*i)).collect();
        let roots: HashSet<usize> = ids.into_iter().map(|i| self.root(i)).collect();
        let of: Vec<usize> =
            (0..self.items.len()).filter(|i| roots.contains(&self.root(*i))).collect();
        of.into_iter().map(|i| self.items[i]).collect()
    }

    /// Why the closure at `c`, given to another thread at `at`, may not run there.
    fn may_run_elsewhere(&self, c: usize, at: Span) -> Option<Diagnostic> {
        let own = self.bodies[c];
        let file = own.file;
        let given = |d: Diagnostic, said: Span| {
            if at == said {
                return d;
            }
            d.with_label(Label::secondary(file, at, "given to another thread here"))
        };
        if let Some((span, why)) = &own.main_thread_need {
            let d = Diagnostic::error(
                codes::PARALLEL_MAIN_THREAD,
                "this closure runs on another thread, and it needs the main thread",
            )
            .at(file, *span, why.clone())
            .with_help(
                "a closure given to code that runs at once runs on another thread, so it may not \
                 touch a plain static or call what needs the main thread; do that before or after \
                 the parallel code, or reach the static through a `Mutex` or an atomic (spec \
                 §22.5, §22.7)",
            );
            return Some(given(d, *span));
        }
        let (parent, index) = (0..self.bodies.len()).find_map(|p| {
            let index = c.checked_sub(self.first[p])?;
            (index < self.bodies[p].closures.len()).then_some((self.bodies[p], index))
        })?;
        let env = parent.exprs.iter().find_map(|x| match &x.kind {
            ExprKind::Closure { index: i, env } if *i == index => Some(env),
            _ => None,
        })?;
        for (cap, p) in env.iter().zip(&own.params) {
            let Ty::Ref { mutable, inner } = parent.ty(*cap) else { continue };
            // Through a  it captured, a closure may write or only read: nothing here says
            // which.
            let asked = match &**inner {
                Ty::Ref { mutable: true, inner: t } | Ty::Slice { mutable: true, elem: t } => {
                    vec![(t, Crossing::Send), (t, Crossing::Share)]
                }
                _ if *mutable => vec![(inner, Crossing::Send)],
                _ => vec![(inner, Crossing::Share)],
            };
            let blocked = asked.into_iter().find_map(|(t, which)| {
                self.table.parallel_crossing_blocker(t, which).map(|b| (t, which, b))
            });
            let Some((inner, which, blocker)) = blocked else { continue };
            let name = &own.local(*p).name;
            let shown = dz_check::type_name(self.res, inner);
            let (trait_name, how) = match which {
                Crossing::Send => ("Send", "written"),
                Crossing::Share => ("Share", "read"),
            };
            let held = dz_check::describe_blocker(self.res, self.table, &blocker);
            let d = Diagnostic::error(
                codes::PARALLEL_NOT_SEND,
                format!("a closure given to another thread captures `{name}`, which may not cross"),
            )
            .at(file, own.span, format!("`{name}`, a `{shown}`, is not `{trait_name}`"))
            .with_help(format!(
                "a closure holds a reference to what it uses from around it, and here that is \
                 {how} on another thread, so its type is `{trait_name}`; `{shown}` is not, since \
                 {held} (spec §22.2, §22.7)"
            ));
            return Some(given(d, own.span));
        }
        None
    }

    /// `l`, a parameter of the function, holds a closure that goes to another thread, and no
    /// `lends` may have the callers asked about it: it is taken as `&`, which the clause does not
    /// name, or a closure of the function gives it, which has no clause of its own (spec §22.12).
    fn lent_unsaid(&self, b: usize, l: LocalId, given: &Given) -> Option<Diagnostic> {
        let body = self.bodies[b];
        let local = body.local(l);
        let shared =
            matches!(local.ty, Ty::Ref { mutable: false, .. } | Ty::Slice { mutable: false, .. });
        if b > 0 || !body.params.contains(&l) || !(shared || given.by > 0) {
            return None;
        }
        let at = given.at;
        let name = &local.name;
        let shown = dz_check::type_name(self.res, &local.ty);
        if !shared {
            let d = Diagnostic::error(
                codes::PARALLEL_NOT_SEND,
                format!("`{name}` may not go to another thread from inside a closure"),
            )
            .at(body.file, at, format!("`{name}`, a `{shown}`, is the caller's"))
            .with_help(format!(
                "`lends {name}` has the callers asked what the closure they give captured, and it \
                 is for what the function itself gives to a thread: write the parallel code outside \
                 the closure (spec §22.7, §22.12)"
            ));
            return Some(d);
        }
        let d = Diagnostic::error(
            codes::PARALLEL_NOT_SEND,
            format!("a closure in what `{name}` refers to may not go to another thread"),
        )
        .at(body.file, at, format!("`{name}` is a `{shown}`, which holds a closure"))
        .with_help(format!(
            "nothing here says what the closure captured or whether it needs the main thread, and \
             no clause asks the callers through a `&`: take `{name}` by value and say `lends \
             {name}`, or give the thread what the closure would read (spec §22.7, §22.12)"
        ));
        Some(d)
    }

    /// The call `e` of body `b` may give back a closure that only the function called shows.
    fn unknown(&self, b: usize, e: ExprId, at: Span) -> Diagnostic {
        let body = self.bodies[b];
        let span = body.expr(e).span;
        let d = Diagnostic::error(
            codes::PARALLEL_NOT_SEND,
            "a closure given to another thread may be one that another function made",
        )
        .at(body.file, span, "what a closure from this call captures is not known here")
        .with_help(
            "a `view fn`'s type does not say what it captured, nor whether it needs the main \
             thread, so one that goes to another thread is written in the function that gives it: \
             make the closure here, or pass a function by name (spec §22.7)",
        );
        if at == span {
            return d;
        }
        d.with_label(Label::secondary(body.file, at, "given to another thread here"))
    }
}

/// The locals the block `b` declares, at any depth.
fn declared_in(body: &Body, b: dz_hir::BlockId) -> HashSet<LocalId> {
    let mut out = HashSet::new();
    for s in walk::block_stmts(body, b) {
        match &body.stmt(s).kind {
            StmtKind::Let { local, .. } => out.extend(*local),
            StmtKind::LetTuple { locals, .. }
            | StmtKind::For { bindings: locals, .. }
            | StmtKind::Parallel { results: locals, .. } => out.extend(locals.iter().flatten()),
            _ => {}
        }
    }
    for e in walk::block_exprs(body, b) {
        match &body.expr(e).kind {
            ExprKind::IfLet { binding: l, .. } | ExprKind::Guarded { guard: l, .. } => {
                out.insert(*l);
            }
            ExprKind::Switch { arms, .. } => out.extend(arms.iter().filter_map(|a| a.binding)),
            ExprKind::Formatted { params: locals, .. } | ExprKind::Expand { elem: locals, .. } => {
                out.extend(locals)
            }
            _ => {}
        }
    }
    out
}
