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
//! looked at. `std` has nothing `parallel`, so its bodies give nothing on.

use std::collections::HashMap;

use dz_check::TypeTable;
use dz_hir::ty::Ty;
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

/// A span, and the file it is in.
pub(crate) type InFile = (FileId, Span);

impl ThreadReads {
    /// `program` is every body outside `std`, closures included.
    pub fn of(program: &[&Body], table: &TypeTable, res: &Resolution) -> ThreadReads {
        let own_static = table.thread_locals().any(|s| res.symbol(s).module != res.prelude);
        let runs_parallel = |b: &&Body| {
            b.stmts.iter().any(|s| {
                matches!(s.kind, StmtKind::Parallel { .. } | StmtKind::For { parallel: true, .. })
            })
        };
        if !own_static || !program.iter().any(runs_parallel) {
            return ThreadReads::default();
        }
        let mut bodies: Vec<Reads> = Vec::new();
        let mut given: Vec<(usize, usize, Target, At, InFile)> = Vec::new();
        let mut made: HashMap<String, Vec<Ty>> = HashMap::new();
        let key = |o: &BodyOwner| format!("{o:?}");
        for (n, body) in program.iter().enumerate() {
            for e in &body.exprs {
                let owner = match &e.kind {
                    ExprKind::FnItem { sym, .. } => BodyOwner::Fn(*sym),
                    ExprKind::MethodItem { owner, name, .. } => {
                        BodyOwner::Method { owner: *owner, name: name.clone() }
                    }
                    ExprKind::Closure { index, .. } => {
                        BodyOwner::Closure { parent: Box::new(body.owner.clone()), index: *index }
                    }
                    _ => continue,
                };
                made.entry(key(&owner)).or_default().push(e.ty.clone());
            }
            let found = crate::ties::body::given_to_threads(body, table, res);
            let param = |l| body.params.iter().position(|p| *p == l);
            let mut params: Vec<(usize, InFile)> = Vec::new();
            for (l, at) in found.read_on_threads {
                if let Some(i) = param(l) {
                    if !params.iter().any(|(p, _)| *p == i) {
                        params.push((i, (body.file, at)));
                    }
                }
            }
            for (l, target, at, span) in found.params_given {
                if let Some(i) = param(l) {
                    given.push((n, i, target, at, (body.file, span)));
                }
            }
            bodies.push(Reads {
                owner: body.owner.clone(),
                made: Vec::new(),
                has_self: body.params.first().is_some_and(|p| body.local(*p).name == "self"),
                count: body.params.len(),
                params,
            });
        }
        for b in &mut bodies {
            b.made = made.remove(&key(&b.owner)).unwrap_or_default();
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
