//! Which of its parameters each function gives to another thread to read, worked out over the
//! whole program (spec §7.7, §22.3, T-0897).
//!
//! A reference into a `#[thread_local]` static may not go to another thread: it is to the copy
//! of the thread that took it, which goes on writing it by name. Where a body gives one to a
//! `parallel` call itself, the ties walk sees both. Given to a function first, neither body
//! shows it: `both(&WORD)` names the static, and `both` gives its `w`, any `Word`, to a
//! `parallel` block. A parameter another thread writes is in the `lends` clause; one it only
//! reads is in none, by design (§22.12). So, as [`crate::rc_writes`] does, the compiler finds
//! it from the bodies: one ties walk of each body, which says what of its parameters it gives
//! to a thread and what it gives to the calls it makes, then a fixpoint over those calls.
//!
//! Only a program with a `#[thread_local]` static of its own and something `parallel` is
//! looked at. `std` has nothing `parallel`, so its bodies give nothing on. Of the program's, only
//! those are walked that give something to a thread themselves ([`Lending::may_give`]), and those
//! with a call that may run one that is walked: a walk costs what the body's own check does.

use std::collections::{HashMap, HashSet};

use dz_check::{ItemSig, TypeTable};
use dz_hir::ty::{FnKills, Ty};
use dz_hir::{Body, BodyOwner, Callee, ExprKind, StmtKind};
use dz_resolve::{Resolution, SymbolId, SymbolKind};
use dz_span::{FileId, Span};

use crate::rc_writes::{fits, plain_name, value_called, Called};

/// Where a value is given to what a call runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Receiver,
    Arg(usize),
    /// Argument `.0` of `.1` given through a function value: a method made into one takes its
    /// `self` as an argument, and a closure has its captures before them.
    Through(usize, usize),
    Capture(usize),
}

/// What a call may run.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Body(BodyOwner),
    /// A method by name, on a value of the type, when there is one.
    Method {
        owner: SymbolId,
        name: String,
        on: Option<Ty>,
    },
    /// A trait's method, on a value of the type.
    Trait {
        name: String,
        on: Ty,
    },
    /// Any function made into a value whose type fits.
    Value(Ty),
}

impl Target {
    pub fn of(body: &Body, callee: &Callee) -> Target {
        match callee {
            Callee::Fn { sym, .. } => Target::Body(BodyOwner::Fn(*sym)),
            Callee::Ctor { owner, index } => {
                Target::Body(BodyOwner::Ctor { owner: *owner, index: *index })
            }
            Callee::Method { recv, owner, name, .. } | Callee::BaseMethod { recv, owner, name } => {
                Target::Method {
                    owner: *owner,
                    name: name.clone(),
                    on: Some(body.ty(*recv).clone()),
                }
            }
            Callee::Assoc { owner, name, .. } => {
                Target::Method { owner: *owner, name: name.clone(), on: None }
            }
            Callee::TraitFn { self_ty, name, .. } => {
                Target::Trait { name: name.clone(), on: self_ty.clone() }
            }
            Callee::Value(f) => {
                match value_called(body, *f, matches!(body.owner, BodyOwner::Closure { .. })) {
                    Called::Body(o) => Target::Body(o),
                    Called::Any(ty) => Target::Value(ty),
                    // A function the caller chose: any of the type.
                    Called::Accounted => Target::Value(body.ty(*f).clone()),
                }
            }
        }
    }
}

/// The parameters of one body another thread reads through, each with where it is given.
#[derive(Clone, Debug)]
struct Reads {
    owner: BodyOwner,
    /// The types it was made into a function value as.
    made: Vec<Ty>,
    has_self: bool,
    count: usize,
    params: Vec<(usize, (FileId, Span))>,
}

impl Reads {
    fn index(&self, at: At) -> Option<usize> {
        match at {
            At::Receiver => self.has_self.then_some(0),
            At::Arg(i) => Some(i + usize::from(self.has_self)),
            At::Through(i, of) => (self.count + i).checked_sub(of),
            At::Capture(i) => Some(i),
        }
    }

    fn at(&self, at: At) -> Option<(FileId, Span)> {
        let i = self.index(at)?;
        self.params.iter().find(|(p, _)| *p == i).map(|(_, whence)| *whence)
    }
}

#[derive(Clone, Debug, Default)]
pub struct ThreadReads {
    bodies: Vec<Reads>,
}

/// Which functions have a `lends` clause, for what a call of one gives to a thread.
pub(crate) struct Lending {
    /// The methods of implementations that have one, by their names: which implementation a call
    /// runs is not asked.
    in_impls: HashSet<String>,
}

impl Lending {
    pub(crate) fn of(table: &TypeTable) -> Lending {
        let methods = table.impls().iter().flat_map(|i| &i.methods);
        let in_impls =
            methods.filter(|(_, m)| !m.lends.is_empty()).map(|(name, _)| name.to_string());
        Lending { in_impls: in_impls.collect() }
    }

    /// Whether `body` may itself give something to another thread: everything the walk records as
    /// read on one is in a `parallel`, in a `parallel for`, or lent to a call.
    pub(crate) fn may_give(&self, table: &TypeTable, body: &Body) -> bool {
        runs_parallel(body)
            || body.exprs.iter().any(|e| match &e.kind {
                ExprKind::Call { callee, .. } => self.lends(table, body, callee),
                _ => false,
            })
    }

    fn lends(&self, table: &TypeTable, body: &Body, callee: &Callee) -> bool {
        let of_fn = |sym: &SymbolId| match table.get(*sym) {
            Some(ItemSig::Fn(sig)) => !sig.lends.is_empty(),
            _ => false,
        };
        match callee {
            Callee::Fn { sym, .. } => of_fn(sym),
            Callee::Ctor { owner, index } => {
                let sig = table.struct_sig(*owner).and_then(|s| s.ctors.get(*index));
                sig.is_some_and(|s| !s.lends.is_empty())
            }
            Callee::Method { owner, name, .. }
            | Callee::BaseMethod { owner, name, .. }
            | Callee::Assoc { owner, name, .. }
            | Callee::TraitFn { trait_sym: owner, name, .. } => {
                let sig = table.methods_sig(*owner).and_then(|s| s.methods.get(name));
                sig.is_some_and(|s| !s.lends.is_empty()) || self.in_impls.contains(&**name)
            }
            Callee::Value(f) => match (&body.expr(*f).kind, body.ty(*f)) {
                (ExprKind::FnItem { sym, .. }, _) => of_fn(sym),
                (_, Ty::Fn { kills: FnKills::Known { lends, .. }, .. }) => !lends.is_empty(),
                _ => false,
            },
        }
    }
}

fn runs_parallel(body: &Body) -> bool {
    body.stmts
        .iter()
        .any(|s| matches!(s.kind, StmtKind::Parallel { .. } | StmtKind::For { parallel: true, .. }))
}

/// What `body` may run by giving it something: its calls, and the closures it makes, which are
/// given what they capture.
fn targets(body: &Body) -> Vec<Target> {
    let target = |e: &dz_hir::Expr| match &e.kind {
        ExprKind::Call { callee, .. } => Some(Target::of(body, callee)),
        ExprKind::Closure { index, .. } => Some(Target::Body(closure_of(body, *index))),
        _ => None,
    };
    body.exprs.iter().filter_map(target).collect()
}

fn closure_of(body: &Body, index: usize) -> BodyOwner {
    BodyOwner::Closure { parent: Box::new(body.owner.clone()), index }
}

/// A span, and the file it is in.
pub(crate) type InFile = (FileId, Span);

impl ThreadReads {
    /// `program` is every body outside `std`, closures included.
    pub fn of(program: &[&Body], table: &TypeTable, res: &Resolution) -> ThreadReads {
        let own_static = table.thread_locals().any(|s| res.symbol(s).module != res.prelude);
        if !own_static || !program.iter().any(|b| runs_parallel(b)) {
            return ThreadReads::default();
        }
        let mut made: HashMap<BodyOwner, Vec<Ty>> = HashMap::new();
        for body in program {
            for e in &body.exprs {
                let owner = match &e.kind {
                    ExprKind::FnItem { sym, .. } => BodyOwner::Fn(*sym),
                    ExprKind::MethodItem { owner, name, .. } => {
                        BodyOwner::Method { owner: *owner, name: name.clone() }
                    }
                    ExprKind::Closure { index, .. } => closure_of(body, *index),
                    _ => continue,
                };
                made.entry(owner).or_default().push(e.ty.clone());
            }
        }
        let mut bodies: Vec<Reads> = program
            .iter()
            .map(|body| Reads {
                owner: body.owner.clone(),
                made: made.remove(&body.owner).unwrap_or_default(),
                has_self: body.params.first().is_some_and(|p| body.local(*p).name == "self"),
                count: body.params.len(),
                params: Vec::new(),
            })
            .collect();
        let mut given: Vec<(usize, usize, Target, At, InFile)> = Vec::new();
        // A walk reads its body alone, so any thread may do it.
        let walks = walked(program, &bodies, table, res);
        let found = dz_span::share::on_each(
            &walks,
            |n| program[*n].exprs.len(),
            |n| {
                let found = crate::ties::body::given_to_threads(program[*n], table, res);
                (found.read_on_threads, found.params_given)
            },
        );
        for (n, (read_on_threads, params_given)) in walks.into_iter().zip(found) {
            let body = program[n];
            let param = |l| body.params.iter().position(|p| *p == l);
            let params = &mut bodies[n].params;
            for (l, at) in read_on_threads {
                if let Some(i) = param(l) {
                    if !params.iter().any(|(p, _)| *p == i) {
                        params.push((i, (body.file, at)));
                    }
                }
            }
            for (l, target, at, span) in params_given {
                if let Some(i) = param(l) {
                    given.push((n, i, target, at, (body.file, span)));
                }
            }
        }
        // Each set only grows, and is bounded by the body's parameters.
        loop {
            let mut changed = false;
            for (n, i, target, at, _) in &given {
                if bodies[*n].params.iter().any(|(p, _)| p == i) {
                    continue;
                }
                let whence = bodies
                    .iter()
                    .filter(|b| !b.params.is_empty() && runs(table, res, target, b))
                    .find_map(|b| b.at(*at));
                if let Some(whence) = whence {
                    bodies[*n].params.push((*i, whence));
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        bodies.retain(|b| !b.params.is_empty());
        ThreadReads { bodies }
    }

    /// Whether no function gives a parameter of its own to another thread.
    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    /// Where what is given at `at` to a call of `target` goes to another thread, if it does.
    pub fn read(
        &self,
        table: &TypeTable,
        res: &Resolution,
        target: &Target,
        at: At,
    ) -> Option<(FileId, Span)> {
        self.bodies.iter().filter(|b| runs(table, res, target, b)).find_map(|b| b.at(at))
    }

    /// What decides every answer, for a cache of body findings.
    pub fn fingerprint(&self) -> String {
        format!("{:?}", self.bodies)
    }
}

/// The bodies to walk, by their places in `program` and in its order, which decides where what
/// goes to a thread is said to: each that may give something itself, and, over and over, each that
/// may run one of those found.
fn walked(program: &[&Body], bodies: &[Reads], table: &TypeTable, res: &Resolution) -> Vec<usize> {
    let lending = Lending::of(table);
    let mut found: Vec<usize> = Vec::new();
    let mut left: Vec<(usize, Vec<Target>)> = Vec::new();
    for (n, body) in program.iter().enumerate() {
        // Only a parameter of the body's own is looked for.
        if body.params.is_empty() {
            continue;
        }
        match lending.may_give(table, body) {
            true => found.push(n),
            false => left.push((n, targets(body))),
        }
    }
    let mut asked = 0;
    while let Some(&to) = found.get(asked) {
        asked += 1;
        left.retain(|(n, targets)| {
            let runs_it = targets.iter().any(|t| runs(table, res, t, &bodies[to]));
            if runs_it {
                found.push(*n);
            }
            !runs_it
        });
    }
    found.sort_unstable();
    found
}

/// Whether a call of `target` may run `body`.
fn runs(table: &TypeTable, res: &Resolution, target: &Target, body: &Reads) -> bool {
    let named = |name: &str| match &body.owner {
        BodyOwner::Method { name: n, .. } | BodyOwner::ImplMethod { name: n, .. } => {
            plain_name(n) == plain_name(name)
        }
        _ => false,
    };
    match target {
        Target::Body(o) => *o == body.owner,
        Target::Value(ty) => body.made.iter().any(|m| fits(ty, m)),
        Target::Method { owner, name, on } => {
            named(name)
                && match &body.owner {
                    BodyOwner::Method { owner: o, .. } => {
                        o == owner
                            || table.derived_from(*owner).iter().any(|(d, _)| d == o)
                            || res.symbol(*owner).kind == SymbolKind::Trait
                                && on_type(table, res, on.as_ref(), &Ty::plain(*o))
                    }
                    BodyOwner::ImplMethod { imp, .. } => {
                        on_type(table, res, on.as_ref(), &table.impls()[*imp as usize].self_ty)
                    }
                    _ => false,
                }
        }
        Target::Trait { name, on } => {
            named(name)
                && match &body.owner {
                    BodyOwner::Method { owner: o, .. } => {
                        res.symbol(*o).kind == SymbolKind::Trait
                            || on_type(table, res, Some(on), &Ty::plain(*o))
                    }
                    BodyOwner::ImplMethod { imp, .. } => {
                        on_type(table, res, Some(on), &table.impls()[*imp as usize].self_ty)
                    }
                    _ => false,
                }
        }
    }
}

/// Whether a method written for `of` may be the one called on a value of type `on`: any, for a
/// type parameter or a trait object.
fn on_type(table: &TypeTable, res: &Resolution, on: Option<&Ty>, of: &Ty) -> bool {
    let (Some(on), of) = (on.map(Ty::peeled), of.peeled()) else { return true };
    let any = |t: &Ty| {
        matches!(t, Ty::Param(_) | Ty::Each(_))
            || t.named().is_some_and(|s| res.symbol(s).kind == SymbolKind::Trait)
    };
    if any(on) || any(of) {
        return true;
    }
    match (on.named(), of.named()) {
        (Some(a), Some(b)) => {
            a == b
                || table.with_bases(a).contains(&b)
                || table.derived_from(a).iter().any(|(d, _)| *d == b)
        }
        (None, None) => std::mem::discriminant(on) == std::mem::discriminant(of),
        _ => false,
    }
}
