//! What running something ends in the values that an `Rc` keeps (spec §14.5): the one thing of a
//! call that no signature says, so it is worked out from the bodies.
//!
//! A body reaches such a value through a handle, a guard keeping it there, and what it ends of it
//! is an event at a root of its own ([`super::place::Root::Shared`]), which its own walk finds.
//! What it runs beside is read off its instructions: calls, drops, copies, defaults ([`Run`]).
//! [`Program::ends`] is then what a run ends, itself or through anything it runs, at the types it
//! is run with.
//!
//! What cannot be told is every body it may be: a trait's method on a type not known, each
//! implementation of it; a function value, every one made of its type; a function of C's, every
//! function value that C was ever given.
//!
//! Nothing here is asked for by a body that has no view into an `Rc`'s value, so a program with
//! none pays nothing.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use dz_check::{ItemSig, TypeTable};
use dz_hir::ty::{FnKills, Ty};
use dz_hir::{Body, BodyOwner, Callee as Hir_, ExprId, ExprKind, Hir, StmtKind};
use dz_resolve::{Resolution, SymbolId};

use super::births::{self, Birthplaces, Births};
use super::ends::Kind;
use super::given::Given;
use super::place::Hop;
use super::Walk;
use crate::steps::loops::WALKS;
use crate::steps::{types, Callee, Ending, NameId, Old, Op, Path, Steps};
use crate::thread_reads::Lending;

/// The values of one type that handles keep: an event at one is at any of them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shared {
    /// The handle's type, as an `Rc`; or a type parameter that may be one.
    pub handle: Ty,
    pub births: Births,
}

/// Something that ends in such a value: what, in which, and the steps to it from the value.
pub type End = (Kind, Shared, Vec<Hop>);

/// What running something does to the values that handles keep.
#[derive(Clone, Default)]
pub struct Does {
    pub ends: Vec<End>,
    /// What of them it has views of in a body that ends some of its caller's.
    pub looks: Vec<(Shared, Vec<Hop>)>,
    /// What of them it reads, and writes: another thread may do neither meanwhile.
    pub reads: Vec<(Shared, Vec<Hop>)>,
    pub writes: Vec<(Shared, Vec<Hop>)>,
    /// The handles it may let go of: the last one of a value drops that.
    pub lets_go: Vec<Shared>,
    /// Whether it runs C's code, which may write any global of C's.
    pub into_c: bool,
}

impl Does {
    pub fn add(&mut self, other: &Does) {
        fn all<T: Clone + PartialEq>(to: &mut Vec<T>, from: &[T]) {
            for t in from {
                if !to.contains(t) {
                    to.push(t.clone());
                }
            }
        }
        all(&mut self.ends, &other.ends);
        all(&mut self.looks, &other.looks);
        all(&mut self.reads, &other.reads);
        all(&mut self.writes, &other.writes);
        all(&mut self.lets_go, &other.lets_go);
        self.into_c |= other.into_c;
    }
}

/// Something a body runs.
#[derive(Clone, Debug)]
pub enum Run {
    /// A body, with the types its parameters are here, and `Self`.
    Body {
        owner: BodyOwner,
        map: Vec<(u32, Ty)>,
        this: Option<Ty>,
    },
    /// A trait's method on an `of`, which its first argument and its result may pick one of.
    Method {
        of_trait: SymbolId,
        of: Ty,
        name: String,
        by: Box<(Option<Ty>, Option<Ty>)>,
    },
    Drop(Ty),
    Clone(Ty),
    Default(Ty),
    /// A function value of this type.
    Value(Ty),
    /// A function of C's, which may call any function value it has.
    Foreign,
}

struct Node {
    does: Does,
    runs: Vec<Run>,
}

/// What a run ends itself, and what it runs, each with the text it is known by.
struct One {
    does: Does,
    runs: Vec<(Arc<str>, Run)>,
}

/// The parts of a body, lowered.
pub type Lowered = Arc<[Arc<Steps>]>;

pub struct Program<'a> {
    pub hir: &'a Hir,
    pub table: &'a TypeTable,
    pub res: &'a Resolution,
    pub counted: Counted,
    nodes: Mutex<HashMap<BodyOwner, Arc<Node>>>,
    ends: Mutex<HashMap<Arc<str>, Arc<Does>>>,
    ones: Mutex<HashMap<Arc<str>, Arc<One>>>,
    /// Every function value the program makes: its type, and what it is of.
    values: OnceLock<Vec<(Ty, Run)>>,
    /// The types of those given to a function of C's.
    given_to_c: OnceLock<Vec<Ty>>,
    c_globals: OnceLock<Vec<SymbolId>>,
    births: OnceLock<Birthplaces>,
    /// The bodies lowered to find the births and what a run does, for each to be lowered once with its
    /// own check. By the body itself: one that a type takes of a trait has the owner of the trait's.
    lowered: Mutex<HashMap<usize, Lowered>>,
    /// Whether nothing is wrong in a default, or a closure in one, of a type no one knows.
    right_for_all: Mutex<HashMap<BodyOwner, bool>>,
    /// The handles in a value of a type, and in what those keep.
    kept: Mutex<Vec<(Ty, Arc<Vec<Shared>>)>>,
    has_threads: OnceLock<bool>,
    /// What each body does with its parameters, and `None` for one there is no body of.
    pub(super) given: Mutex<HashMap<BodyOwner, Option<Arc<Given>>>>,
    /// Whether running each may give something to another thread, itself or in what it runs.
    pub(super) may_cross: Mutex<HashMap<BodyOwner, bool>>,
    /// What each body runs, for that.
    pub(super) runs: Mutex<HashMap<BodyOwner, Arc<Vec<BodyOwner>>>>,
    pub(super) lending: OnceLock<Lending>,
}

thread_local! {
    /// Whether anything was asked that the bodies of other functions say.
    static ASKED_OTHERS: Cell<bool> = const { Cell::new(false) };
}

/// What is asked next is said by the bodies of other functions.
pub(super) fn asks_others() {
    ASKED_OTHERS.set(true);
}

/// Nothing is asked of the program while one of these is held: two threads may work out the same, and
/// each finds the same.
pub(super) fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The names of `std` that this is about.
pub struct Counted {
    pub rc: Option<SymbolId>,
    pub weak: Option<SymbolId>,
    pub nullable: Option<SymbolId>,
}

impl Counted {
    fn of(res: &Resolution) -> Self {
        let named = |n| res.lookup(res.prelude, n);
        Counted { rc: named("Rc"), weak: named("Weak"), nullable: named("Nullable") }
    }

    /// What `t` is as a handle, if it is one, or may be.
    pub fn handle(&self, t: &Ty) -> Option<Shared> {
        match t {
            Ty::Named { sym, args } if Some(*sym) == self.rc || Some(*sym) == self.weak => {
                Some(Shared {
                    handle: Ty::Named { sym: self.rc?, args: args.clone() },
                    births: None,
                })
            }
            Ty::Param(_) | Ty::Assoc(_) | Ty::SelfTy => {
                Some(Shared { handle: t.clone(), births: None })
            }
            _ => None,
        }
    }

    pub fn is_handle(&self, t: &Ty) -> bool {
        matches!(t, Ty::Named { sym, .. } if Some(*sym) == self.rc || Some(*sym) == self.weak)
    }
}

/// Past this many bodies, types keep growing with no end: what runs then may be anything.
const MOST_RUN: usize = 20_000;
/// Past this many types in one, it is taken to have any handle.
const MOST_KEPT: usize = 2_000;
/// How long a path to what ends is kept; a longer one is somewhere under its first steps.
const LONGEST: usize = 8;

impl<'a> Program<'a> {
    pub fn of(hir: &'a Hir, table: &'a TypeTable, res: &'a Resolution) -> Self {
        Program {
            hir,
            table,
            res,
            counted: Counted::of(res),
            nodes: Mutex::default(),
            ends: Mutex::default(),
            ones: Mutex::default(),
            values: OnceLock::new(),
            given_to_c: OnceLock::new(),
            c_globals: OnceLock::new(),
            births: OnceLock::new(),
            lowered: Mutex::default(),
            right_for_all: Mutex::default(),
            kept: Mutex::default(),
            has_threads: OnceLock::new(),
            given: Mutex::default(),
            may_cross: Mutex::default(),
            runs: Mutex::default(),
            lending: OnceLock::new(),
        }
    }

    /// What `check` gives, and whether it read the bodies of other functions for it: what a handle keeps
    /// ends by what they do, which no signature says. All else is of the body and of signatures alone.
    pub fn with_others<T>(&self, check: impl FnOnce() -> T) -> (T, bool) {
        ASKED_OTHERS.set(false);
        (check(), ASKED_OTHERS.get())
    }

    /// `body`, which is one of the program's, lowered, and kept for who asks next.
    pub fn keep_lowered(&self, body: &'a Body) -> Lowered {
        let steps = self.lowered(body);
        locked(&self.lowered).insert(place_of(body), steps.clone());
        steps
    }

    /// Any body lowered. It is not kept: in a program with no handle nothing asks for one again.
    pub fn lowered(&self, body: &Body) -> Lowered {
        // One that is kept lives as long as the program, so no other is where it is.
        if let Some(known) = locked(&self.lowered).get(&place_of(body)) {
            return known.clone();
        }
        let parts = crate::steps::lower_body(body, self.hir, self.table, self.res);
        parts.into_iter().map(Arc::new).collect()
    }

    /// The birthplaces of the handle that the name `n` of the body `owner` is, or refers to.
    pub fn births_of(&self, owner: &BodyOwner, n: NameId) -> Births {
        if self.is_of_std(owner) {
            return None;
        }
        self.birthplaces().of(owner, n)
    }

    /// Whether what one thread names may be another's too: the program has a `#[thread_local]`
    /// static, and code that runs at the same time.
    pub fn has_threads(&self) -> bool {
        // The bodies are asked only where there is such a static, which no body says.
        if !self.table.thread_locals().any(|s| !self.is_std(s)) {
            return false;
        }
        asks_others();
        *self.has_threads.get_or_init(|| {
            let is_parallel = |s: &dz_hir::Stmt| {
                matches!(s.kind, StmtKind::Parallel { .. } | StmtKind::For { parallel: true, .. })
            };
            let of = |b: &Body| b.stmts.iter().any(is_parallel);
            self.hir.bodies().any(|(_, b)| b.with_closures().into_iter().any(of))
        })
    }

    /// The bodies that `run` runs first, each with how many captures it has.
    pub fn bodies_of(&self, run: &Run) -> Vec<(BodyOwner, usize)> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut todo = vec![run.clone()];
        while let Some(run) = todo.pop() {
            match &run {
                Run::Body { owner, .. } => {
                    let captures = match owner {
                        BodyOwner::Closure { .. } => self.body(owner).map_or(0, |b| b.captures),
                        _ => 0,
                    };
                    out.push((owner.clone(), captures));
                }
                Run::Method { .. } | Run::Value(_) => {
                    if seen.insert(format!("{run:?}")) {
                        todo.extend(self.one(&run).1);
                    }
                }
                Run::Drop(_) | Run::Clone(_) | Run::Default(_) | Run::Foreign => {}
            }
        }
        out
    }

    /// Those of the handle that a field is, or of one kept where nothing tells them apart.
    pub fn births_kept(&self, field: Option<(SymbolId, &str)>) -> Births {
        self.birthplaces().kept(field)
    }

    /// What the bodies of the program say of where each handle is made.
    fn birthplaces(&self) -> &Birthplaces {
        asks_others();
        self.births.get_or_init(|| births::find(self))
    }

    /// Every handle that whoever has a `t` may get to: in it, and in the values of those. One that a
    /// `t` itself is comes first, with no birthplaces known.
    pub fn handles_in(&self, t: &Ty) -> Arc<Vec<Shared>> {
        if let Some((_, known)) = locked(&self.kept).iter().find(|(k, _)| k == t) {
            return known.clone();
        }
        let mut out: Vec<Shared> = Vec::new();
        let mut seen: Vec<(Ty, Births)> = Vec::new();
        // Each type, and where the handle that it may be is kept.
        let mut todo: Vec<(Ty, Births)> = vec![(t.clone(), None)];
        while let Some((t, births)) = todo.pop() {
            if seen.len() > MOST_KEPT {
                out.push(Shared { handle: Ty::Error, births: None });
                break;
            }
            if seen.contains(&(t.clone(), births.clone())) {
                continue;
            }
            seen.push((t.clone(), births.clone()));
            if self.counted.is_handle(&t) {
                let of = self.counted.handle(&t).expect("it is one");
                let of = Shared { births, ..of };
                let Ty::Named { args, .. } = &t else { unreachable!("a handle is a struct") };
                if !out.contains(&of) {
                    out.push(of);
                }
                todo.extend(args.iter().map(|a| (a.clone(), self.birthplaces().kept(None))));
                // The value may be of any struct that has this one in it.
                if let Some(sym) = args.first().and_then(Ty::named) {
                    let more = self.table.derived_from(sym).into_iter();
                    let pool = self.birthplaces().kept(None);
                    todo.extend(more.map(|(sym, args)| (Ty::Named { sym, args }, pool.clone())));
                }
                continue;
            }
            match &t {
                Ty::Named { sym, args } => {
                    for (s, args) in self.with_bases(*sym, args) {
                        let Some(sig) = self.table.struct_sig(s) else { continue };
                        let types = self.table.field_types(s, &args, &sig.fields);
                        for (f, t) in sig.fields.iter().zip(types) {
                            let at = self.birthplaces().kept(Some((s, &f.name)));
                            todo.push((t, at));
                        }
                    }
                    if let Some(ItemSig::Union { variants, .. }) = self.table.get(*sym) {
                        for v in variants {
                            let types = self.table.payload_types(*sym, args, v);
                            let pool = self.birthplaces().kept(None);
                            todo.extend(types.iter().map(|t| (t.clone(), pool.clone())));
                        }
                    }
                    // What a container keeps is behind a pointer to a type of its own.
                    let pool = self.birthplaces().kept(None);
                    todo.extend(args.iter().map(|a| (a.clone(), pool.clone())));
                }
                Ty::Optional(inner) | Ty::Fallible(inner) => todo.push(((**inner).clone(), births)),
                Ty::OwnPtr { inner, .. } => {
                    todo.push(((**inner).clone(), self.birthplaces().kept(None)));
                }
                Ty::Array { elem, .. } => {
                    todo.push(((**elem).clone(), self.birthplaces().kept(None)));
                }
                Ty::Tuple(parts) => {
                    let pool = self.birthplaces().kept(None);
                    todo.extend(parts.iter().map(|t| (t.clone(), pool.clone())));
                }
                _ => {}
            }
        }
        let out = Arc::new(out);
        locked(&self.kept).push((t.clone(), out.clone()));
        out
    }

    fn with_bases(&self, sym: SymbolId, args: &[Ty]) -> Vec<(SymbolId, Vec<Ty>)> {
        let all = self.table.with_bases(sym).into_iter();
        all.map(|s| (s, self.table.args_as(sym, args, s))).collect()
    }

    /// Whether the values of two handles may be one: of one type, or of a struct and one it
    /// inherits, whose `Rc` converts; or of a type not known here; and made at one place.
    pub fn may_meet(&self, a: &Shared, b: &Shared) -> bool {
        if !births::may_meet(&a.births, &b.births) {
            return false;
        }
        let (a, b) = (&a.handle, &b.handle);
        if a == b || a.has_params() || b.has_params() || is_open(a) || is_open(b) {
            return true;
        }
        let value = |t: &Ty| match t {
            Ty::Named { args, .. } => args.first().and_then(Ty::named),
            _ => None,
        };
        match (value(a), value(b)) {
            (Some(x), Some(y)) if x != y => {
                let is_trait = |s| matches!(self.table.get(s), Some(ItemSig::Trait(_)));
                is_trait(x)
                    || is_trait(y)
                    || self.table.with_bases(x).contains(&y)
                    || self.table.with_bases(y).contains(&x)
            }
            _ => false,
        }
    }

    /// What `run` does to the values handles keep, itself or through anything it runs.
    pub fn does(&self, run: &Run) -> Arc<Does> {
        asks_others();
        let key = key_of(run);
        if let Some(known) = locked(&self.ends).get(&key) {
            return known.clone();
        }
        let mut out = Does::default();
        let mut seen = HashSet::from([key.clone()]);
        let mut todo = vec![(key.clone(), run.clone())];
        while let Some((at, run)) = todo.pop() {
            if seen.len() > MOST_RUN {
                let any = Shared { handle: Ty::Error, births: None };
                out.ends.push((Kind::Gone, any.clone(), Vec::new()));
                out.looks.push((any.clone(), vec![Hop::Under(0)]));
                out.writes.push((any.clone(), Vec::new()));
                out.lets_go.push(any);
                break;
            }
            let one = self.known_one(at, &run);
            out.add(&one.does);
            for (key, next) in &one.runs {
                if !seen.insert(key.clone()) {
                    continue;
                }
                match locked(&self.ends).get(key) {
                    Some(known) => out.add(known),
                    None => todo.push((key.clone(), next.clone())),
                }
            }
        }
        let out = Arc::new(out);
        locked(&self.ends).insert(key, out.clone());
        out
    }

    /// [`Program::one`] of `run`, known by `key`: what one question walks, the next walks too.
    fn known_one(&self, key: Arc<str>, run: &Run) -> Arc<One> {
        if let Some(known) = locked(&self.ones).get(&key) {
            return known.clone();
        }
        let (does, runs) = self.one(run);
        let runs = runs.into_iter().map(|r| (key_of(&r), r)).collect();
        let one = Arc::new(One { does, runs });
        locked(&self.ones).insert(key, one.clone());
        one
    }

    /// What `run` ends itself, and what it runs.
    fn one(&self, run: &Run) -> (Does, Vec<Run>) {
        let runs = match run {
            Run::Body { owner, map, this } => return self.instance(owner, map, this.as_ref()),
            Run::Method { of_trait, of, name, by } => {
                self.method(*of_trait, of, name, by.0.as_ref(), by.1.as_ref())
            }
            Run::Drop(t) => self.dropped(t),
            Run::Clone(t) => self.cloned(t),
            Run::Default(t) => self.made(t),
            Run::Value(t) => self.called(t),
            Run::Foreign => self.given_to_c().iter().map(|t| Run::Value(t.clone())).collect(),
        };
        let mut does = Does { into_c: matches!(run, Run::Foreign), ..Does::default() };
        if let Run::Drop(t @ Ty::Named { sym, .. }) = run {
            if Some(*sym) == self.counted.rc {
                does.lets_go.extend(self.counted.handle(t));
            }
        }
        (does, runs)
    }

    fn instance(
        &self,
        owner: &BodyOwner,
        map: &[(u32, Ty)],
        this: Option<&Ty>,
    ) -> (Does, Vec<Run>) {
        let node = self.node(owner);
        let map: HashMap<u32, Ty> = map.iter().cloned().collect();
        let at = |t: &Ty| self.table.subst_with(t, &map, this);
        // A type parameter may turn out to be a handle, or something that is none.
        let of = |s: &Shared| {
            let births = s.births.clone();
            Some(Shared { births, ..self.counted.handle(&at(&s.handle))? })
        };
        let ends = node.does.ends.iter();
        let each = |all: &[(Shared, Vec<Hop>)]| {
            let all = all.iter().filter_map(|(s, hops)| Some((of(s)?, hops.clone())));
            all.collect::<Vec<_>>()
        };
        let does = Does {
            ends: ends.filter_map(|(k, s, hops)| Some((*k, of(s)?, hops.clone()))).collect(),
            // Only what a body ends of its caller's can end them while they are there, and its
            // signature says of all it does (spec §6.7).
            looks: match self.has_kills(owner) {
                true => each(&node.does.looks),
                false => Vec::new(),
            },
            reads: each(&node.does.looks),
            writes: each(&node.does.writes),
            lets_go: Vec::new(),
            into_c: false,
        };
        let maybe = |t: &Option<Ty>| t.as_ref().map(&at);
        let runs = node.runs.iter().map(|r| match r {
            Run::Body { owner, map, this } => Run::Body {
                owner: owner.clone(),
                map: map.iter().map(|(i, t)| (*i, at(t))).collect(),
                this: maybe(this),
            },
            Run::Method { of_trait, of, name, by } => Run::Method {
                of_trait: *of_trait,
                of: at(of),
                name: name.clone(),
                by: Box::new((maybe(&by.0), maybe(&by.1))),
            },
            Run::Drop(t) => Run::Drop(at(t)),
            Run::Clone(t) => Run::Clone(at(t)),
            Run::Default(t) => Run::Default(at(t)),
            Run::Value(t) => Run::Value(at(t)),
            Run::Foreign => Run::Foreign,
        });
        (does, runs.collect())
    }

    /// Whether the signature of `owner` says that it ends anything of its caller's; or it is a `drop`
    /// of what may refer to such.
    fn has_kills(&self, owner: &BodyOwner) -> bool {
        let table = self.table;
        let says =
            |s: Option<&dz_check::FnSig>| s.is_some_and(|s| !s.kills.is_empty() || s.kills_unknown);
        match owner {
            BodyOwner::Fn(sym) => says(match table.get(*sym) {
                Some(ItemSig::Fn(s)) => Some(s),
                _ => None,
            }),
            BodyOwner::Method { owner, name } => {
                says(table.methods_sig(*owner).and_then(|s| s.methods.get(name)))
            }
            BodyOwner::ImplMethod { imp, name } => {
                says(table.impls()[*imp as usize].methods.get(name))
            }
            BodyOwner::Ctor { owner, index } => {
                says(table.struct_sig(*owner).and_then(|s| s.ctors.get(*index)))
            }
            BodyOwner::Closure { .. } => {
                let kills = self.body(owner).and_then(|b| b.closure_kills.as_ref());
                says(kills.map(|k| dz_check::ties::fn_type_sig(&[], &Ty::Void, k)).as_ref())
            }
            BodyOwner::Drop(sym) => table.is_view_struct(*sym),
            BodyOwner::Copy(_)
            | BodyOwner::Const(_)
            | BodyOwner::Static(_)
            | BodyOwner::AssocConst { .. }
            | BodyOwner::FieldDefault { .. }
            | BodyOwner::PayloadDefault { .. }
            | BodyOwner::TraitDefaults { .. } => false,
        }
    }

    pub(super) fn is_right_for_all(&self, default: &Body) -> bool {
        if let Some(known) = locked(&self.right_for_all).get(&default.owner) {
            return *known;
        }
        let is_right = super::check_body(default, self).is_empty();
        locked(&self.right_for_all).insert(default.owner.clone(), is_right);
        is_right
    }

    /// The body `owner` has, a closure's in the one it is written in.
    pub(super) fn body(&self, owner: &BodyOwner) -> Option<&'a Body> {
        match owner {
            BodyOwner::Closure { parent, index } => self.body(parent)?.closures.get(*index),
            _ => self.hir.find(owner),
        }
    }

    fn node(&self, owner: &BodyOwner) -> Arc<Node> {
        if let Some(known) = locked(&self.nodes).get(owner) {
            return known.clone();
        }
        let mut node = Node { does: Does::default(), runs: Vec::new() };
        if let Some(body) = self.body(owner) {
            for steps in self.keep_lowered(body).iter() {
                self.runs_of(body, steps, &mut node.runs);
                if self.opens_a_handle(body, steps) {
                    node.does.add(&Walk::gathered(steps, body, self));
                }
            }
        } else if self.is_foreign(owner) {
            node.runs.push(Run::Foreign);
        }
        // What `std` calls of C for memory, files and the rest writes no global of a library's.
        if self.is_of_std(owner) {
            node.runs.retain(|r| !self.is_c(r));
        }
        let mut seen = HashSet::new();
        node.runs.retain(|r| seen.insert(format!("{r:?}")));
        let node = Arc::new(node);
        locked(&self.nodes).insert(owner.clone(), node.clone());
        node
    }

    /// Whether `owner` is C's, or C++'s: a function, or a method, constructor or operator of one of its types.
    fn is_foreign(&self, owner: &BodyOwner) -> bool {
        let sym = match owner {
            BodyOwner::Fn(sym) => Some(*sym),
            BodyOwner::Method { owner, .. } | BodyOwner::Ctor { owner, .. } => Some(*owner),
            BodyOwner::ImplMethod { imp, .. } => self.table.impls()[*imp as usize].self_ty.named(),
            _ => None,
        };
        sym.is_some_and(|s| self.res.cpp_path(s).is_some())
    }

    /// Whether `run` is a function of C's itself.
    pub fn is_c(&self, run: &Run) -> bool {
        match run {
            Run::Foreign => true,
            Run::Body { owner, .. } => self.is_foreign(owner),
            _ => false,
        }
    }

    /// Whether a value of C's may be a `t`: one of a trait, where a type of C's has an `impl` of it.
    pub fn may_be_c_s(&self, t: &Ty) -> bool {
        let of_trait = match t {
            // What an object of some trait is of has no type here.
            Ty::Error => None,
            Ty::Named { sym, .. } if matches!(self.table.get(*sym), Some(ItemSig::Trait(_))) => {
                Some(*sym)
            }
            _ => return true,
        };
        let is_c = |t: &Ty| t.named().is_none_or(|s| self.res.cpp_path(s).is_some());
        let is_it = |of: SymbolId| match of_trait {
            Some(sym) => of == sym,
            None => !self.is_std(of),
        };
        self.table.impls().iter().any(|i| is_it(i.trait_ref.trait_sym) && is_c(&i.self_ty))
    }

    /// The globals of C's that a view may be into one moment and not the next, as C may write any
    /// of them whenever it runs (spec §15.2, T-1146).
    pub fn c_globals(&self) -> &[SymbolId] {
        self.c_globals.get_or_init(|| {
            let all = self.table.foreign_statics.iter().copied();
            all.filter(|g| crate::rc_writes::ended_by_c(self.table, *g)).collect()
        })
    }

    /// Whether `body` asks a handle, or what may be one, for its value.
    fn opens_a_handle(&self, body: &Body, steps: &Steps) -> bool {
        steps.blocks.iter().flat_map(|b| &b.instrs).any(|i| match &i.op {
            Op::Call { callee: Callee::Written(e), .. } => match &body.expr(*e).kind {
                ExprKind::Call { callee: Hir_::Method { recv, owner, name, .. }, .. } => {
                    name == "ptr"
                        && (Some(*owner) == self.counted.nullable
                            || self.counted.is_handle(body.ty(*recv).peeled()))
                }
                _ => false,
            },
            _ => false,
        })
    }

    /// Whether the call `e` asks a handle for its guard.
    pub fn is_guard_of(&self, body: &Body, e: ExprId, args: &[NameId]) -> bool {
        matches!(&body.expr(e).kind,
            ExprKind::Call { callee: Hir_::Method { recv, name, .. }, .. }
                if name == "guard" && args.len() == 1
                    && self.counted.is_handle(body.ty(*recv).peeled()))
    }

    // --- what a body runs --------------------------------------------------------------

    fn runs_of(&self, body: &Body, steps: &Steps, out: &mut Vec<Run>) {
        for i in steps.blocks.iter().flat_map(|b| &b.instrs) {
            match &i.op {
                Op::Call { callee, args, .. } => out.extend(self.run_by(body, steps, callee, args)),
                Op::End { place, how: Ending::Drop | Ending::DropRest, .. } => {
                    out.push(Run::Drop(self.type_at(steps, place)));
                }
                Op::Write { place, old: Old::Value | Old::Maybe, .. } => {
                    out.push(Run::Drop(self.type_at(steps, place)));
                }
                Op::Write { old: Old::None, .. }
                | Op::End { how: Ending::Gone, .. }
                | Op::Borrow { .. }
                | Op::Read { .. }
                | Op::Make { .. }
                | Op::Use { .. }
                | Op::Parallel { .. } => {}
            }
        }
    }

    pub fn type_at(&self, steps: &Steps, path: &Path) -> Ty {
        let mut at = (steps.names[path.root.index()].ty.clone(), false);
        for step in &path.steps {
            at = types::step_type(self.table, &at.0, at.1, step).unwrap_or((Ty::Error, false));
        }
        at.0
    }

    /// What the call of `callee` with `args` runs.
    pub fn run_by(&self, body: &Body, steps: &Steps, callee: &Callee, args: &[NameId]) -> Vec<Run> {
        let of_first = || args.first().map(|a| steps.names[a.index()].ty.peeled().clone());
        match callee {
            Callee::Written(e) => self.written(body, steps, *e, args),
            Callee::Loop(WALKS) => Vec::new(),
            Callee::Loop(name) => {
                let of_trait = match *name {
                    "passes" | "part" => "ParallelIterate",
                    _ => "Iterate",
                };
                let found = self.res.lookup(self.res.prelude, of_trait).zip(of_first());
                let run = found.map(|(of_trait, of)| Run::Method {
                    of_trait,
                    of,
                    name: (*name).to_owned(),
                    by: Box::default(),
                });
                run.into_iter().collect()
            }
            Callee::Clone => of_first().map(Run::Clone).into_iter().collect(),
            Callee::Default(owner) => {
                vec![Run::Body { owner: owner.clone(), map: Vec::new(), this: None }]
            }
            Callee::DefaultOf(t) => vec![Run::Default(t.clone())],
            // Its body is the callee's own ([`Program::node`] has a body's defaults with it).
            Callee::ParamDefault { .. } => Vec::new(),
            // A constant's value has no handle, and what the compiler writes runs none of the
            // program's.
            Callee::Constant(_) | Callee::Builtin(_) => Vec::new(),
        }
    }

    fn written(&self, body: &Body, steps: &Steps, e: ExprId, args: &[NameId]) -> Vec<Run> {
        let ExprKind::Call { callee, args: written } = &body.expr(e).kind else {
            return Vec::new();
        };
        let table = self.table;
        let is_trait = |s: SymbolId| matches!(table.get(s), Some(ItemSig::Trait(_)));
        let method = |owner: SymbolId, of: &Ty, name: &str| Run::Method {
            of_trait: owner,
            of: of.clone(),
            name: name.to_owned(),
            by: Box::new((written.first().map(|a| body.ty(*a).clone()), Some(body.ty(e).clone()))),
        };
        match callee {
            Hir_::Fn { sym, type_args } => {
                let types: Vec<Ty> = written.iter().map(|a| body.ty(*a).clone()).collect();
                self.function(*sym, type_args, &types)
            }
            Hir_::Method { recv, owner, name, method_args } => {
                let of = body.ty(*recv).peeled();
                if is_trait(*owner) {
                    return vec![method(*owner, of, name)];
                }
                let type_args = match of {
                    Ty::Named { sym, args } => table.args_as(*sym, args, *owner),
                    _ => Vec::new(),
                };
                let mut out = vec![self.of_type(*owner, &type_args, name, method_args)];
                let sig = table.methods_sig(*owner).and_then(|s| s.methods.get(name));
                if sig.is_some_and(|s| s.dispatch != dz_ast::Dispatch::Static) {
                    for (d, args) in table.derived_from(*owner) {
                        out.push(self.of_type(d, &args, name, method_args));
                    }
                }
                out
            }
            Hir_::BaseMethod { recv, owner, name } => {
                let type_args = match body.ty(*recv).peeled() {
                    Ty::Named { sym, args } => table.args_as(*sym, args, *owner),
                    _ => Vec::new(),
                };
                vec![self.of_type(*owner, &type_args, name, &[])]
            }
            Hir_::Assoc { owner, type_args, name, method_args } => {
                vec![self.of_type(*owner, type_args, name, method_args)]
            }
            Hir_::TraitFn { trait_sym, self_ty, name, .. } => {
                vec![method(*trait_sym, self_ty, name)]
            }
            Hir_::Ctor { owner, index } => {
                let made = match body.ty(e) {
                    Ty::Fallible(t) => &**t,
                    t => t,
                };
                let type_args = match made {
                    Ty::Named { args, .. } => args.clone(),
                    _ => Vec::new(),
                };
                let map = self.params(*owner, &type_args);
                let owner = BodyOwner::Ctor { owner: *owner, index: *index };
                vec![Run::Body { owner, map, this: Some(made.clone()) }]
            }
            Hir_::Value(f) => match self.value_of(body, &body.expr(*f).kind) {
                Some(run) => vec![run],
                None => {
                    let ty = args.first().map(|a| steps.names[a.index()].ty.peeled().clone());
                    let mut out = vec![Run::Value(ty.unwrap_or(Ty::Error))];
                    // A pointer that C gave may be to a function of its own.
                    let by_c = |t: &Ty| matches!(t, Ty::Fn { kills: FnKills::Unknown, .. });
                    if by_c(body.ty(*f).peeled_refs()) && !self.is_of_std(&body.owner) {
                        out.push(Run::Foreign);
                    }
                    out
                }
            },
        }
    }

    fn params(&self, sym: SymbolId, args: &[Ty]) -> Vec<(u32, Ty)> {
        let params = self.table.type_params(sym).iter().map(|p| p.param.id);
        params.zip(args.iter().cloned()).collect()
    }

    /// What a call of the function `sym` runs, given values of `args`.
    fn function(&self, sym: SymbolId, type_args: &[Ty], args: &[Ty]) -> Vec<Run> {
        let Some(ItemSig::Fn(sig)) = self.table.get(sym) else { return Vec::new() };
        if !sig.has_body && self.is_std(sym) {
            // The run-time's own calls nothing but what that very call gives it, a thread's body.
            let functions = args.iter().filter(|t| matches!(t, Ty::Fn { .. }));
            return functions.cloned().map(Run::Value).collect();
        }
        if !sig.has_body {
            return vec![Run::Foreign];
        }
        let mut map = self.params(sym, type_args);
        map.extend(sig.generics.iter().map(|p| p.param.id).zip(type_args.iter().cloned()));
        vec![Run::Body { owner: BodyOwner::Fn(sym), map, this: None }]
    }

    pub fn is_std(&self, sym: SymbolId) -> bool {
        self.res.symbol(sym).module == self.res.prelude
    }

    /// Whether the body `owner` is one of `std`'s.
    pub fn is_of_std(&self, owner: &BodyOwner) -> bool {
        match owner {
            BodyOwner::ImplMethod { imp, .. } => {
                self.table.impls()[*imp as usize].module == self.res.prelude
            }
            BodyOwner::Closure { parent, .. } => self.is_of_std(parent),
            BodyOwner::Fn(s)
            | BodyOwner::Copy(s)
            | BodyOwner::Drop(s)
            | BodyOwner::Const(s)
            | BodyOwner::Static(s)
            | BodyOwner::Method { owner: s, .. }
            | BodyOwner::Ctor { owner: s, .. }
            | BodyOwner::AssocConst { owner: s, .. }
            | BodyOwner::FieldDefault { owner: s, .. }
            | BodyOwner::PayloadDefault { owner: s, .. }
            | BodyOwner::TraitDefaults { owner: s, .. } => self.is_std(*s),
        }
    }

    /// Whether the program makes a function value of it.
    pub fn is_a_value(&self, owner: &BodyOwner) -> bool {
        let is_it = |run: &Run| matches!(run, Run::Body { owner: o, .. } if o == owner);
        self.values().iter().any(|(_, run)| is_it(run))
    }

    /// The method `name` that `owner` itself declares.
    fn of_type(&self, owner: SymbolId, args: &[Ty], name: &str, method_args: &[Ty]) -> Run {
        let mut map = self.params(owner, args);
        let sig = self.table.methods_sig(owner).and_then(|s| s.methods.get(name));
        if let Some(sig) = sig {
            map.extend(sig.generics.iter().map(|p| p.param.id).zip(method_args.iter().cloned()));
        }
        let this = Some(Ty::Named { sym: owner, args: args.to_vec() });
        let body = BodyOwner::Method { owner, name: name.to_owned() };
        match sig.is_some_and(|s| !s.has_body) && self.body(&body).is_none() {
            true => Run::Foreign,
            false => Run::Body { owner: body, map, this },
        }
    }

    // --- what is run by a type ---------------------------------------------------------

    /// `name` of `of_trait` on an `of`: the implementation's, the trait's own where that leaves it
    /// out, and every one there is where `of` is not known.
    fn method(
        &self,
        of_trait: SymbolId,
        of: &Ty,
        name: &str,
        first: Option<&Ty>,
        ret: Option<&Ty>,
    ) -> Vec<Run> {
        let table = self.table;
        let default = |this: Option<Ty>| Run::Body {
            owner: BodyOwner::Method { owner: of_trait, name: name.to_owned() },
            map: Vec::new(),
            this,
        };
        let of_impl = |imp: usize, map: Vec<(u32, Ty)>, this: Ty| {
            if !table.impls()[imp].methods.contains_key(name) {
                return default(Some(this));
            }
            let owner = match self.own_body(imp, name) {
                Some(owner) => owner,
                None => BodyOwner::ImplMethod { imp: imp as u32, name: name.to_owned() },
            };
            Run::Body { owner, map, this: Some(this) }
        };
        if let Some((imp, map)) = table.resolve_impl(of_trait, of, name, first, ret) {
            let mut map: Vec<(u32, Ty)> = map.into_iter().collect();
            map.sort_by_key(|(i, _)| *i);
            return vec![of_impl(imp, map, of.clone())];
        }
        let is_object = |s: SymbolId| matches!(table.get(s), Some(ItemSig::Trait(_)));
        if !is_open(of) && !of.named().is_some_and(is_object) {
            // It is the compiler's own, a number's or a tuple's: that of each part.
            let mut out = match of {
                Ty::Ref { inner, .. } | Ty::Slice { elem: inner, .. } | Ty::ConstSlice(inner) => {
                    self.method(of_trait, inner, name, None, None)
                }
                _ => self.parts(of, |of| Run::Method {
                    of_trait,
                    of,
                    name: name.to_owned(),
                    by: Box::default(),
                }),
            };
            out.push(default(Some(of.clone())));
            return out;
        }
        let all = table.impls().iter().enumerate();
        let mut out: Vec<Run> = all
            .filter(|(_, i)| i.trait_ref.trait_sym == of_trait)
            .map(|(n, i)| of_impl(n, Vec::new(), i.self_ty.clone()))
            .collect();
        out.push(default(None));
        out
    }

    /// The owner of a `drop`'s or a `clone`'s body, which is the type's.
    fn own_body(&self, imp: usize, name: &str) -> Option<BodyOwner> {
        let sym = self.table.impls()[imp].self_ty.named()?;
        match name {
            "drop" if self.table.drop_impl(sym) == Some(imp) => Some(BodyOwner::Drop(sym)),
            "clone" if self.table.copy_impl(sym) == Some(imp) => Some(BodyOwner::Copy(sym)),
            _ => None,
        }
    }

    /// The types that the parameters of the implementation `imp` are for a `this`.
    fn params_of_impl(&self, imp: usize, this: &Ty, name: &str) -> Vec<(u32, Ty)> {
        let of_trait = self.table.impls()[imp].trait_ref.trait_sym;
        let found = self.table.resolve_impl(of_trait, this, name, None, None);
        let mut map: Vec<(u32, Ty)> = found.into_iter().flat_map(|(_, map)| map).collect();
        map.sort_by_key(|(i, _)| *i);
        map
    }

    /// The parts of a `t`, each in what `run` is of.
    fn parts(&self, t: &Ty, run: impl Fn(Ty) -> Run) -> Vec<Run> {
        let table = self.table;
        let of = |t: &Ty| vec![run(t.clone())];
        match t {
            Ty::Optional(t) | Ty::Fallible(t) => of(t),
            Ty::Array { elem, .. } => of(elem),
            Ty::Each(e) => of(&e.ty),
            Ty::Tuple(parts) => parts.iter().cloned().map(run).collect(),
            Ty::Variant(sym, index, args) => match table.get(*sym) {
                Some(ItemSig::Union { variants, .. }) => {
                    let found = variants.get(*index);
                    let types = found.map(|v| table.payload_types(*sym, args, v));
                    types.into_iter().flatten().map(run).collect()
                }
                _ => Vec::new(),
            },
            Ty::Named { sym, args } => match table.get(*sym) {
                Some(ItemSig::Struct(s)) => {
                    table.field_types(*sym, args, &s.fields).into_iter().map(run).collect()
                }
                Some(ItemSig::Union { variants, .. }) => {
                    let types = variants.iter().flat_map(|v| table.payload_types(*sym, args, v));
                    types.map(run).collect()
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// What dropping a `t` runs. An `own` pointer lets go of its memory and drops nothing in it
    /// (spec §6.2).
    fn dropped(&self, t: &Ty) -> Vec<Run> {
        let table = self.table;
        if is_open(t) {
            // Any `drop` there is, by the type each is for.
            let all = table.impls().iter().enumerate().filter_map(|(i, imp)| {
                let sym = imp.self_ty.named()?;
                (table.drop_impl(sym) == Some(i)).then(|| Run::Drop(imp.self_ty.clone()))
            });
            return all.collect();
        }
        let Ty::Named { sym, args } = t else { return self.parts(t, Run::Drop) };
        if Some(*sym) == self.counted.weak {
            return Vec::new();
        }
        if Some(*sym) == self.counted.rc {
            // The last handle of a value drops it.
            return args.iter().take(1).cloned().map(Run::Drop).collect();
        }
        if matches!(table.get(*sym), Some(ItemSig::Trait(_))) {
            let all = table.impls().iter().filter(|i| i.trait_ref.trait_sym == *sym);
            return all.map(|i| Run::Drop(i.self_ty.clone())).collect();
        }
        let mut out = self.parts(t, Run::Drop);
        if table.struct_sig(*sym).is_some_and(|s| s.cpp_owned) {
            out.push(Run::Foreign);
        }
        for s in table.with_bases(*sym) {
            if let Some(imp) = table.drop_impl(s) {
                let this = Ty::Named { sym: s, args: table.args_as(*sym, args, s) };
                let map = self.params_of_impl(imp, &this, "drop");
                out.push(Run::Body { owner: BodyOwner::Drop(s), map, this: Some(this) });
            }
        }
        for (d, args) in table.derived_from(*sym) {
            out.push(Run::Drop(Ty::Named { sym: d, args }));
        }
        out
    }

    /// What copying a `t` with `clone` runs. A handle's copy reads nothing of the value.
    fn cloned(&self, t: &Ty) -> Vec<Run> {
        let table = self.table;
        if is_open(t) {
            let all = table.impls().iter().enumerate().filter_map(|(i, imp)| {
                let sym = imp.self_ty.named()?;
                (table.copy_impl(sym) == Some(i)).then(|| Run::Clone(imp.self_ty.clone()))
            });
            return all.collect();
        }
        let Ty::Named { sym, .. } = t else { return self.parts(t, Run::Clone) };
        if self.counted.is_handle(t) {
            return Vec::new();
        }
        match table.copy_impl(*sym) {
            Some(imp) => {
                let map = self.params_of_impl(imp, t, "clone");
                vec![Run::Body { owner: BodyOwner::Copy(*sym), map, this: Some(t.clone()) }]
            }
            None => self.parts(t, Run::Clone),
        }
    }

    /// What the default of a `t` runs: a constructor that takes nothing, or its fields' own.
    fn made(&self, t: &Ty) -> Vec<Run> {
        let table = self.table;
        let of_struct = |sym: SymbolId, args: &[Ty], this: Option<Ty>| {
            let Some(s) = table.struct_sig(sym) else { return Vec::new() };
            let map = self.params(sym, args);
            let run = |owner| Run::Body { owner, map: map.clone(), this: this.clone() };
            if let Some(index) = s.ctors.iter().position(|c| c.required() == 0) {
                return vec![run(BodyOwner::Ctor { owner: sym, index })];
            }
            let fields =
                (0..s.fields.len()).map(|index| BodyOwner::FieldDefault { owner: sym, index });
            fields.map(run).collect()
        };
        if is_open(t) {
            let owners = self.hir.bodies().filter_map(|(_, b)| match &b.owner {
                BodyOwner::FieldDefault { .. } => Some(b.owner.clone()),
                BodyOwner::Ctor { owner, index } => {
                    let c = table.struct_sig(*owner)?.ctors.get(*index)?;
                    (c.required() == 0).then(|| b.owner.clone())
                }
                _ => None,
            });
            return owners.map(|owner| Run::Body { owner, map: Vec::new(), this: None }).collect();
        }
        let mut out = match t {
            Ty::Named { sym, args } => of_struct(*sym, args, Some(t.clone())),
            _ => Vec::new(),
        };
        if !self.counted.is_handle(t) {
            out.extend(self.parts(t, Run::Default));
        }
        out
    }

    // --- function values ---------------------------------------------------------------

    /// What a function named, or a closure written, where a value is wanted runs when called.
    fn value_of(&self, body: &Body, e: &ExprKind) -> Option<Run> {
        match e {
            ExprKind::FnItem { sym, type_args } => self.function(*sym, type_args, &[]).pop(),
            ExprKind::MethodItem { owner, owner_args, name, method_args } => {
                Some(self.of_type(*owner, owner_args, name, method_args))
            }
            ExprKind::Closure { index, .. } => {
                let parent = Box::new(body.owner.clone());
                let owner = BodyOwner::Closure { parent, index: *index };
                Some(Run::Body { owner, map: Vec::new(), this: None })
            }
            _ => None,
        }
    }

    fn values(&self) -> &[(Ty, Run)] {
        self.values.get_or_init(|| {
            let mut out = Vec::new();
            for (_, body) in self.hir.bodies() {
                for b in body.with_closures() {
                    for e in &b.exprs {
                        out.extend(self.value_of(b, &e.kind).map(|run| (e.ty.clone(), run)));
                    }
                }
            }
            out
        })
    }

    /// What calling a function value of type `t` runs: any the program makes of that type.
    fn called(&self, t: &Ty) -> Vec<Run> {
        let Ty::Fn { params, ret, .. } = t else {
            return self.values().iter().map(|(_, run)| run.clone()).collect();
        };
        let may_be = |a: &Ty, b: &Ty| a == b || !is_known(a) || !is_known(b);
        let is_one = |of: &Ty| match of {
            Ty::Fn { params: p, ret: r, .. } => {
                p.len() == params.len()
                    && p.iter().zip(params).all(|(a, b)| may_be(a, b))
                    && may_be(r, ret)
            }
            _ => true,
        };
        let found = self.values().iter().filter(|(of, _)| is_one(of));
        found.map(|(_, run)| run.clone()).collect()
    }

    /// The types of the function values that a call hands to C, in a struct or on their own: C may
    /// keep one, and call it when it is next called.
    fn given_to_c(&self) -> &[Ty] {
        self.given_to_c.get_or_init(|| {
            let mut out = Vec::new();
            for (_, body) in self.hir.bodies() {
                for b in body.with_closures() {
                    for e in &b.exprs {
                        let ExprKind::Call { callee: Hir_::Fn { sym, .. }, args } = &e.kind else {
                            continue;
                        };
                        let is_c = matches!(self.table.get(*sym),
                            Some(ItemSig::Fn(s)) if s.kills_unknown);
                        if is_c {
                            for a in args {
                                self.functions_in(b.ty(*a), 0, &mut out);
                            }
                        }
                    }
                }
            }
            out
        })
    }

    fn functions_in(&self, t: &Ty, depth: usize, out: &mut Vec<Ty>) {
        match t {
            Ty::Fn { .. } if !out.contains(t) => out.push(t.clone()),
            Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } if depth < 6 => {
                self.functions_in(inner, depth + 1, out);
            }
            _ if depth < 6 => {
                for run in self.parts(t, Run::Drop) {
                    if let Run::Drop(t) = run {
                        self.functions_in(&t, depth + 1, out);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The text that a run is known by: two function types that differ only in their clauses are `==`.
/// Where `body` is, which no other of the program's is.
fn place_of(body: &Body) -> usize {
    std::ptr::from_ref(body).addr()
}

fn key_of(run: &Run) -> Arc<str> {
    format!("{run:?}").into()
}

fn is_open(t: &Ty) -> bool {
    super::slots::is_open(t) && !matches!(t, Ty::Each(_))
}

/// Whether `t` is one type here, with no parameter in it.
fn is_known(t: &Ty) -> bool {
    !t.has_params() && !is_open(t)
}

/// The steps of an event as any body reads them: a number of one body's own is any there.
pub fn as_anywhere(hops: &[Hop]) -> Vec<Hop> {
    use crate::steps::Element;
    let mut out = Vec::new();
    for h in hops {
        if out.len() == LONGEST {
            out.push(Hop::Under(0));
            break;
        }
        match h {
            Hop::Element(Element::Name { .. }) => out.push(Hop::Element(Element::Any)),
            Hop::Under(_) | Hop::Within(_) | Hop::Key(..) => {
                out.push(Hop::Under(0));
                break;
            }
            _ => out.push(h.clone()),
        }
    }
    out
}
