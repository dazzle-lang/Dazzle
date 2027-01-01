//! Where each `Rc` handle may have been made, over the whole program (spec §14.5, §22.4,
//! T-0543).
//!
//! Every `Rc<T>(…)` the program writes is a *birthplace*: each value it makes is a value no
//! other birthplace makes. Two handles whose birthplaces have none in common cannot hold one
//! value, so what is written through one is apart from what is read or written through the
//! other: two calls of one `parallel` block may each write through its own.
//!
//! The analysis is flow-insensitive, one pass over each body and a fixpoint over the
//! program, as [`crate::rc_writes`] is. What it follows is a *cell*: a local of a handle
//! type (or a reference to one), a field of a program struct whose declared type is a
//! handle, keyed by the struct that declares it so every instance shares it, and the result
//! of a function or constructor called by name. A handle that goes anywhere else, into a
//! `List`, a tuple, a static, a generic parameter, a function value or a method that may be
//! overridden, goes into the *pool*, and anything read from such a place has every
//! birthplace in the pool. The pool always holds [`UNKNOWN`], which stands for every handle
//! made where the analysis cannot see, so two handles of unknown origin always meet.
//!
//! The rule that keeps it sound: a handle value used anywhere the walk does not record as a
//! flow into a cell is put in the pool, and a cell written anywhere it does not record (a
//! `&mut` to it given away, a closure capturing it, a binding it cannot follow) takes the
//! pool in.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Mutex, MutexGuard, PoisonError};

use dz_check::TypeTable;
use dz_hir::ty::Ty;
use dz_hir::{Body, BodyOwner, Callee, ExprId, ExprKind, Hir, LocalId, StmtKind};
use dz_resolve::{Resolution, SymbolId};

/// The birthplace of handles made where the analysis cannot see: in `std`, or anything not
/// followed. It is always in the pool.
pub const UNKNOWN: u32 = 0;

/// A set of birthplaces.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct BirthSet(Vec<u64>);

impl BirthSet {
    pub fn insert(&mut self, b: u32) -> bool {
        let (word, bit) = ((b / 64) as usize, 1u64 << (b % 64));
        if self.0.len() <= word {
            self.0.resize(word + 1, 0);
        }
        let new = self.0[word] & bit == 0;
        self.0[word] |= bit;
        new
    }

    /// Add `other`, saying whether anything was new.
    pub fn union(&mut self, other: &BirthSet) -> bool {
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
        let mut changed = false;
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            let n = *a | *b;
            changed |= n != *a;
            *a = n;
        }
        changed
    }

    /// Whether the two have a birthplace in common: whether a handle of one may hold the
    /// value a handle of the other holds.
    pub fn meets(&self, other: &BirthSet) -> bool {
        self.0.iter().zip(&other.0).any(|(a, b)| a & b != 0)
    }

    pub fn contains(&self, b: u32) -> bool {
        self.0.get((b / 64) as usize).is_some_and(|w| w >> (b % 64) & 1 == 1)
    }

    pub fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.iter().enumerate().flat_map(|(i, w)| {
            (0..64u32).filter(move |b| w >> b & 1 == 1).map(move |b| i as u32 * 64 + b)
        })
    }
}

/// Something that holds handles, for the fixpoint.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Cell {
    /// A local of a handle type, or of a reference to one: then the handles it points at.
    Local(BodyOwner, LocalId),
    /// A field of a program struct declared as a handle, in every instance: the struct that
    /// declares it and its name.
    Field(SymbolId, String),
    /// What a function or constructor called by name returns.
    Ret(BodyOwner),
    Pool,
}

/// What a handle value may be.
enum Src {
    Birth(u32),
    Cell(Cell),
}

/// Every handle's birthplaces, for the ties walk.
#[derive(Debug, Default)]
pub struct Births {
    cells: HashMap<Cell, BirthSet>,
    /// Each `Rc<T>(…)` call's birthplace.
    born: HashMap<(BodyOwner, ExprId), u32>,
    /// The functions, constructors and methods whose every call is by name, so what is given
    /// to their parameters is known: no function value, override or trait dispatch runs them.
    precise: HashSet<BodyOwner>,
    /// Those of [`Self::precise`] whose result is a handle or a reference to one by their own
    /// signature, not a type parameter's.
    returns: HashSet<BodyOwner>,
    rc: Option<SymbolId>,
    weak: Option<SymbolId>,
    /// [`Self::reached_by_type`]'s answers for structs with no type arguments, asked again at
    /// every call given one.
    by_struct: Mutex<HashMap<SymbolId, BirthSet>>,
}

impl Births {
    pub fn of(hir: &Hir, table: &TypeTable, res: &Resolution) -> Births {
        let prelude = crate::prelude_files(res);
        let rc = res.lookup(res.prelude, "Rc");
        let weak = res.lookup(res.prelude, "Weak");
        let mut program: Vec<&Body> = Vec::new();
        for (_, top) in hir.bodies() {
            if !prelude.contains(&top.file) {
                program.extend(top.with_closures());
            }
        }
        let mut births = Births { rc, weak, ..Births::default() };
        if rc.is_none() {
            return births;
        }
        // What is called otherwise than by name: made into a function value.
        let mut valued: HashSet<BodyOwner> = HashSet::new();
        for body in &program {
            for e in &body.exprs {
                match &e.kind {
                    ExprKind::FnItem { sym, .. } => {
                        valued.insert(BodyOwner::Fn(*sym));
                    }
                    ExprKind::MethodItem { owner, name, .. } => {
                        let owner = table.method_owner(*owner, name).unwrap_or(*owner);
                        valued.insert(BodyOwner::Method { owner, name: name.clone() });
                    }
                    _ => {}
                }
            }
        }
        for body in &program {
            let precise = match &body.owner {
                BodyOwner::Fn(_) | BodyOwner::Ctor { .. } => !valued.contains(&body.owner),
                BodyOwner::Method { owner, name } => {
                    !valued.contains(&body.owner) && static_method(table, *owner, name)
                }
                _ => false,
            };
            if precise {
                births.precise.insert(body.owner.clone());
                if births.tracked(&body.ret) {
                    births.returns.insert(body.owner.clone());
                }
            }
        }
        let mut count = UNKNOWN + 1;
        for body in &program {
            for (i, e) in body.exprs.iter().enumerate() {
                if let ExprKind::Call { callee: Callee::Ctor { owner, .. }, .. } = &e.kind {
                    if Some(*owner) == rc {
                        births.born.insert((body.owner.clone(), ExprId(i as u32)), count);
                        count += 1;
                    }
                }
            }
        }
        let bodies: HashMap<&BodyOwner, &Body> = program.iter().map(|b| (&b.owner, *b)).collect();
        let mut flows = Flows::default();
        flows.seed(Cell::Pool, UNKNOWN);
        for body in &program {
            let mut walk =
                Walk { births: &births, table, res, body, bodies: &bodies, flows: &mut flows };
            walk.body();
        }
        births.cells = flows.solve();
        births
    }

    /// Whether `ty` is a handle: an `Rc` or a `Weak`.
    fn handle(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Named { sym, .. } if Some(*sym) == self.rc || Some(*sym) == self.weak)
    }

    /// Whether `ty` is a reference or a pointer to a handle.
    fn handle_ref(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } if self.handle(inner))
    }

    fn tracked(&self, ty: &Ty) -> bool {
        self.handle(ty) || self.handle_ref(ty)
    }

    fn set(&self, cell: &Cell) -> BirthSet {
        self.cells.get(cell).cloned().unwrap_or_default()
    }

    fn pool(&self) -> BirthSet {
        self.set(&Cell::Pool)
    }

    /// The birthplaces of the handle `local` of `body` holds, or of those it points at.
    pub fn local(&self, body: &Body, local: LocalId) -> BirthSet {
        if !self.tracked(&body.local(local).ty) {
            return self.pool();
        }
        let mut set = self.set(&Cell::Local(body.owner.clone(), local));
        // Nothing found to be put there: nothing the analysis followed, so the unknown.
        if set.iter().next().is_none() {
            set.insert(UNKNOWN);
        }
        set
    }

    /// The birthplaces of what `e` of `body`, a handle or a reference to one, may hold.
    pub fn expr(&self, table: &TypeTable, res: &Resolution, body: &Body, e: ExprId) -> BirthSet {
        let mut srcs = Vec::new();
        sources(self, table, res, body, e, &mut srcs, &mut Vec::new());
        let mut out = BirthSet::default();
        for s in srcs {
            match s {
                Src::Birth(b) => {
                    out.insert(b);
                }
                Src::Cell(c) => {
                    out.union(&self.set(&c));
                }
            }
        }
        out
    }

    /// The birthplaces of every handle an argument `e` of `body` reaches: its own, when it is
    /// one, and those of the handles in what it holds or points at, which are the fields'
    /// that declare them or, held in anything else, the pool's.
    pub fn reached(&self, table: &TypeTable, res: &Resolution, body: &Body, e: ExprId) -> BirthSet {
        let ty = body.ty(e);
        let mut out = BirthSet::default();
        if self.tracked(ty) {
            out.union(&self.expr(table, res, body, e));
        }
        self.reached_by_type(table, ty, true, &mut HashSet::new(), &mut Vec::new(), &mut out);
        out
    }

    /// The handles a value of `ty` holds, by type. `top`: `ty` is the argument's own, whose
    /// handle the caller has counted already. `within` is the structs whose [`Self::by_struct`]
    /// answer is being worked out, so a struct that reaches itself again (`Node` holding an
    /// `Rc<Node>`) is not started afresh (T-0652).
    fn reached_by_type(
        &self,
        table: &TypeTable,
        ty: &Ty,
        top: bool,
        seen: &mut HashSet<SymbolId>,
        within: &mut Vec<SymbolId>,
        out: &mut BirthSet,
    ) {
        match ty {
            Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } => {
                self.reached_by_type(table, inner, top, seen, within, out)
            }
            Ty::OwnPtr { inner, .. } | Ty::Optional(inner) | Ty::Fallible(inner) => {
                self.reached_by_type(table, inner, false, seen, within, out)
            }
            Ty::Array { elem, .. } => self.reached_by_type(table, elem, false, seen, within, out),
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => {
                self.reached_by_type(table, elem, false, seen, within, out)
            }
            Ty::Tuple(parts) => {
                for p in parts {
                    self.reached_by_type(table, p, false, seen, within, out);
                }
            }
            Ty::Named { sym, args } if args.is_empty() && table.struct_sig(*sym).is_some() => {
                let known = self.by_struct().get(sym).cloned();
                if let Some(f) = known {
                    out.union(&f);
                } else if within.contains(sym) {
                    // A cycle back to a struct whose answer is being worked out further up.
                    // Its fields are walked here, in this walk's own `seen`, rather than
                    // started afresh, which would never end: what this walk caches must be
                    // all the struct reaches, so it may not leave out the one it came from.
                    self.reached_in_struct(table, *sym, &[], seen, within, out);
                } else {
                    // A walk of its own, with its own `seen`, so the answer is complete
                    // whatever walk asked for it, and can be cached.
                    within.push(*sym);
                    let mut f = BirthSet::default();
                    self.reached_in_struct(table, *sym, &[], &mut HashSet::new(), within, &mut f);
                    within.pop();
                    self.by_struct().insert(*sym, f.clone());
                    out.union(&f);
                }
            }
            Ty::Named { sym, args } => {
                if self.handle(ty) {
                    // A handle held in something not followed: one of the pool's.
                    if !top {
                        out.union(&self.pool());
                    }
                } else if table.struct_sig(*sym).is_some() {
                    self.reached_in_struct(table, *sym, args, seen, within, out);
                }
                for a in args {
                    self.reached_by_type(table, a, false, seen, within, out);
                }
            }
            other => {
                if !table.handles_reached(other).is_empty() {
                    out.union(&self.pool());
                }
            }
        }
    }

    /// Held for one question of it at a time: two threads may work out the same, and find the same.
    fn by_struct(&self) -> MutexGuard<'_, HashMap<SymbolId, BirthSet>> {
        self.by_struct.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The handles in the fields of a struct `sym` with type arguments `args`.
    fn reached_in_struct(
        &self,
        table: &TypeTable,
        sym: SymbolId,
        args: &[Ty],
        seen: &mut HashSet<SymbolId>,
        within: &mut Vec<SymbolId>,
        out: &mut BirthSet,
    ) {
        let Some(sig) = table.struct_sig(sym) else { return };
        if !seen.insert(sym) {
            return;
        }
        for f in &sig.fields {
            if self.handle(&f.ty) {
                let at = f.declared_in.unwrap_or(sym);
                if let Some(set) = self.cells.get(&Cell::Field(at, f.name.clone())) {
                    out.union(set);
                }
                self.reached_by_type(table, &f.ty, true, seen, within, out);
            } else if f.ty.has_params() {
                // `T` of `Holder<T>`: what the arguments hold is not followed.
                if args.iter().any(|a| !table.handles_reached(a).is_empty()) {
                    if let Some(pool) = self.cells.get(&Cell::Pool) {
                        out.union(pool);
                    }
                }
            } else {
                self.reached_by_type(table, &f.ty, false, seen, within, out);
            }
        }
    }

    /// What decides every answer, for a cache of body findings. A birthplace is numbered by
    /// where it is in the program, so this changes when one is added before another.
    pub fn fingerprint(&self) -> u64 {
        let mut lines: Vec<String> =
            self.cells.iter().map(|(c, s)| format!("{c:?}={s:?}")).collect();
        lines.sort();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        lines.hash(&mut h);
        h.finish()
    }
}

/// Whether `owner`'s method `name` is only ever the one called on it: neither `virtual` nor
/// overridable.
fn static_method(table: &TypeTable, owner: SymbolId, name: &str) -> bool {
    table
        .struct_sig(owner)
        .and_then(|s| s.methods.get(name))
        .is_some_and(|m| m.dispatch == dz_ast::Dispatch::Static)
}

/// What a handle expression `e` may be, as cells and birthplaces. `read` gathers the
/// expressions it read the handle through, which are then not uses of their own.
fn sources(
    births: &Births,
    table: &TypeTable,
    res: &Resolution,
    body: &Body,
    e: ExprId,
    out: &mut Vec<Src>,
    read: &mut Vec<ExprId>,
) {
    read.push(e);
    let pool = || Src::Cell(Cell::Pool);
    match &body.expr(e).kind {
        ExprKind::Move(inner) | ExprKind::Deref(inner) => {
            sources(births, table, res, body, *inner, out, read)
        }
        ExprKind::Ref { place, .. } => sources(births, table, res, body, *place, out, read),
        ExprKind::Local(l) if births.tracked(&body.local(*l).ty) => {
            out.push(Src::Cell(Cell::Local(body.owner.clone(), *l)))
        }
        ExprKind::Field { base, index } => match field_cell(births, table, body, *base, *index) {
            Some(c) => out.push(Src::Cell(c)),
            None => out.push(pool()),
        },
        ExprKind::Call { callee, args } => match callee {
            Callee::Ctor { owner, .. } if Some(*owner) == births.rc => {
                match births.born.get(&(body.owner.clone(), e)) {
                    Some(b) => out.push(Src::Birth(*b)),
                    None => out.push(pool()),
                }
            }
            // `Weak(&rc)` holds what `rc` does.
            Callee::Ctor { owner, .. } if Some(*owner) == births.weak && !args.is_empty() => {
                sources(births, table, res, body, args[0], out, read)
            }
            // `guard`, `clone`: another handle of the receiver's value.
            Callee::Method { recv, owner, .. }
                if handle_method(births, res, body, *recv, *owner) =>
            {
                sources(births, table, res, body, *recv, out, read)
            }
            c => match called(births, table, body, e, c) {
                Some(o) if births.returns.contains(&o) => out.push(Src::Cell(Cell::Ret(o))),
                _ => out.push(pool()),
            },
        },
        _ => out.push(pool()),
    }
}

/// Whether a method called on `recv` is one of `std`'s on a handle, which keeps nothing it
/// is given: `count`, `guard`, `clone`, `is_null`.
fn handle_method(
    births: &Births,
    res: &Resolution,
    body: &Body,
    recv: ExprId,
    owner: SymbolId,
) -> bool {
    births.handle(body.ty(recv).peeled_refs()) && res.symbol(owner).module == res.prelude
}

/// The field cell `base.index` names, when the field is a program struct's declared as a
/// handle.
fn field_cell(
    births: &Births,
    table: &TypeTable,
    body: &Body,
    base: ExprId,
    index: usize,
) -> Option<Cell> {
    let Ty::Named { sym, .. } = body.ty(base).peeled_refs() else { return None };
    let f = table.struct_sig(*sym)?.fields.get(index)?;
    births.handle(&f.ty).then(|| Cell::Field(f.declared_in.unwrap_or(*sym), f.name.clone()))
}

/// The body a call runs, when it is one of [`Births::precise`]: by name, and only that one.
fn called(
    births: &Births,
    table: &TypeTable,
    body: &Body,
    e: ExprId,
    callee: &Callee,
) -> Option<BodyOwner> {
    let owner = match callee {
        Callee::Fn { sym, .. } => BodyOwner::Fn(*sym),
        Callee::Ctor { owner, index } => BodyOwner::Ctor { owner: *owner, index: *index },
        // A function of a type with no receiver is among the precise ones as a method is, so
        // what it is given is followed as well (T-1227).
        Callee::Method { owner, name, .. }
        | Callee::BaseMethod { owner, name, .. }
        | Callee::Assoc { owner, name, .. } => {
            let key = body
                .method_keys
                .iter()
                .find(|(k, _)| *k == e)
                .map_or(name.as_str(), |(_, key)| key.as_str());
            let owner = table.method_owner(*owner, name).unwrap_or(*owner);
            BodyOwner::Method { owner, name: key.to_owned() }
        }
        _ => return None,
    };
    births.precise.contains(&owner).then_some(owner)
}

/// The constraints, for the fixpoint: what each cell holds at least.
#[derive(Default)]
struct Flows {
    /// `(into, from)`: `into` holds everything `from` does.
    edges: Vec<(Cell, Cell)>,
    seeds: Vec<(Cell, u32)>,
}

impl Flows {
    fn seed(&mut self, cell: Cell, b: u32) {
        self.seeds.push((cell, b));
    }

    fn edge(&mut self, into: Cell, from: Cell) {
        if into != from {
            self.edges.push((into, from));
        }
    }

    /// Every cell's birthplaces: what it is seeded with and what flows into it, to a
    /// fixpoint. Sets only grow, bounded by the program's birthplaces.
    fn solve(self) -> HashMap<Cell, BirthSet> {
        let mut index: HashMap<Cell, usize> = HashMap::new();
        let mut cells: Vec<Cell> = Vec::new();
        let mut id = |c: &Cell, index: &mut HashMap<Cell, usize>| {
            *index.entry(c.clone()).or_insert_with(|| {
                cells.push(c.clone());
                cells.len() - 1
            })
        };
        let mut succ: Vec<Vec<usize>> = Vec::new();
        let mut sets: Vec<BirthSet> = Vec::new();
        let grow = |n: usize, succ: &mut Vec<Vec<usize>>, sets: &mut Vec<BirthSet>| {
            if succ.len() < n {
                succ.resize(n, Vec::new());
                sets.resize(n, BirthSet::default());
            }
        };
        for (into, from) in &self.edges {
            let (i, f) = (id(into, &mut index), id(from, &mut index));
            grow(index.len(), &mut succ, &mut sets);
            succ[f].push(i);
        }
        let mut work: Vec<usize> = Vec::new();
        for (c, b) in &self.seeds {
            let i = id(c, &mut index);
            grow(index.len(), &mut succ, &mut sets);
            if sets[i].insert(*b) {
                work.push(i);
            }
        }
        while let Some(f) = work.pop() {
            let from = sets[f].clone();
            for &i in &succ[f] {
                if sets[i].union(&from) {
                    work.push(i);
                }
            }
        }
        cells.into_iter().zip(sets).collect()
    }
}

/// One body's constraints.
struct Walk<'a, 'f> {
    births: &'a Births,
    table: &'a TypeTable,
    res: &'a Resolution,
    body: &'a Body,
    bodies: &'a HashMap<&'a BodyOwner, &'a Body>,
    flows: &'f mut Flows,
}

impl Walk<'_, '_> {
    fn tracked(&self, e: ExprId) -> bool {
        self.births.tracked(self.body.ty(e))
    }

    fn local(&self, l: LocalId) -> Cell {
        Cell::Local(self.body.owner.clone(), l)
    }

    /// `into` holds whatever `e` may be. The expressions read for it are marked used.
    fn flow(&mut self, into: Cell, e: ExprId, used: &mut HashSet<ExprId>) {
        let mut srcs = Vec::new();
        let mut read = Vec::new();
        sources(self.births, self.table, self.res, self.body, e, &mut srcs, &mut read);
        used.extend(read);
        for s in srcs {
            match s {
                Src::Birth(b) => self.flows.seed(into.clone(), b),
                Src::Cell(c) => self.flows.edge(into.clone(), c),
            }
        }
    }

    /// The cell a write to the place `e` lands in.
    fn place_cell(&self, e: ExprId) -> Option<Cell> {
        match &self.body.expr(e).kind {
            ExprKind::Move(inner) => self.place_cell(*inner),
            // A reference local assigned writes what it points at, which its cell stands for.
            ExprKind::Local(l) if self.births.tracked(&self.body.local(*l).ty) => {
                Some(self.local(*l))
            }
            ExprKind::Field { base, index } => {
                field_cell(self.births, self.table, self.body, *base, *index)
            }
            ExprKind::Deref(inner) => self.ref_cell(*inner),
            _ => None,
        }
    }

    /// The cell a write through the reference `e` lands in.
    fn ref_cell(&self, e: ExprId) -> Option<Cell> {
        match &self.body.expr(e).kind {
            ExprKind::Move(inner) => self.ref_cell(*inner),
            ExprKind::Ref { place, .. } => self.place_cell(*place),
            ExprKind::Local(l) if self.births.handle_ref(&self.body.local(*l).ty) => {
                Some(self.local(*l))
            }
            _ => None,
        }
    }

    /// `e` goes where nothing follows it: into the pool, and, a writable reference, what it
    /// points at takes the pool in, since anything may be written through it.
    fn escape(&mut self, e: ExprId, used: &mut HashSet<ExprId>) {
        self.flow(Cell::Pool, e, used);
        let writable = matches!(
            self.body.ty(e),
            Ty::Ref { mutable: true, .. } | Ty::Ptr { mutable: true, .. }
        );
        if writable {
            if let Some(c) = self.ref_cell(e) {
                self.flows.edge(c, Cell::Pool);
            }
        }
    }

    /// A cell anything may read or write: it is in the pool and holds it.
    fn expose(&mut self, cell: Cell) {
        self.flows.edge(Cell::Pool, cell.clone());
        self.flows.edge(cell, Cell::Pool);
    }

    fn body(&mut self) {
        let body = self.body;
        let owner = body.owner.clone();
        let precise = self.births.precise.contains(&owner);
        let mut used: HashSet<ExprId> = HashSet::new();
        // Locals whose every binding is recorded below.
        let mut known: HashSet<LocalId> = HashSet::new();
        // `self` has no entry among the defaults.
        let first = body.params.len().saturating_sub(body.param_defaults.len());
        for (i, p) in body.params.iter().enumerate() {
            let ty = &body.local(*p).ty;
            if !self.births.tracked(ty) {
                continue;
            }
            if precise {
                known.insert(*p);
            }
            let default = i.checked_sub(first).and_then(|i| body.param_defaults.get(i));
            if let Some(Some(d)) = default {
                self.flow(self.local(*p), *d, &mut used);
            }
        }
        // A field's default is every instance's until it is written.
        if let BodyOwner::FieldDefault { owner: s, index } = &owner {
            let field = self.table.struct_sig(*s).and_then(|sig| sig.fields.get(*index));
            if let Some(f) = field.filter(|f| self.births.handle(&f.ty)) {
                let cell = Cell::Field(f.declared_in.unwrap_or(*s), f.name.clone());
                if let Some(v) = self.tail(body.root) {
                    self.flow(cell, v, &mut used);
                }
            }
        }
        // A body whose value is its last expression hands that back as a `return` does.
        if precise && self.births.returns.contains(&owner) {
            if let Some(v) = self.tail(body.root) {
                if self.tracked(v) {
                    self.flow(Cell::Ret(owner.clone()), v, &mut used);
                }
            }
        }
        // The value a block hands on is not followed: it goes to the pool.
        let mut tails: HashSet<ExprId> = HashSet::new();
        for b in &body.blocks {
            if let Some(&s) = b.stmts.last() {
                if let StmtKind::Expr(e) = &body.stmt(s).kind {
                    tails.insert(*e);
                }
            }
        }
        for (i, e) in body.exprs.iter().enumerate() {
            let id = ExprId(i as u32);
            match &e.kind {
                ExprKind::Call { callee, args } => self.call(id, callee, args, &mut used),
                ExprKind::StructLit { ty, fields } => {
                    let sig = self.table.struct_sig(*ty);
                    for (j, f) in fields.iter().enumerate() {
                        let Some(f) = f else { continue };
                        if !self.tracked(*f) {
                            continue;
                        }
                        let decl = sig.and_then(|s| s.fields.get(j));
                        match decl.filter(|d| self.births.handle(&d.ty)) {
                            Some(d) => {
                                let cell =
                                    Cell::Field(d.declared_in.unwrap_or(*ty), d.name.clone());
                                self.flow(cell, *f, &mut used);
                            }
                            None => self.escape(*f, &mut used),
                        }
                    }
                }
                ExprKind::Return(Some(v)) if self.tracked(*v) => {
                    let writable = matches!(
                        self.body.ty(*v),
                        Ty::Ref { mutable: true, .. } | Ty::Ptr { mutable: true, .. }
                    );
                    if precise && !writable {
                        self.flow(Cell::Ret(owner.clone()), *v, &mut used);
                    } else {
                        // A writable reference handed back may be written through anywhere.
                        if precise {
                            self.flow(Cell::Ret(owner.clone()), *v, &mut used);
                        }
                        self.escape(*v, &mut used);
                        if let Some(c) = self.ref_cell(*v) {
                            self.expose(c);
                        }
                    }
                }
                ExprKind::Guarded { guard, init, .. } => {
                    self.flow(self.local(*guard), *init, &mut used);
                    known.insert(*guard);
                }
                ExprKind::IfLet { binding, operand, .. } => {
                    if self.births.tracked(&body.local(*binding).ty) && self.tracked(*operand) {
                        self.flow(self.local(*binding), *operand, &mut used);
                        known.insert(*binding);
                    }
                }
                // A closure's captures are read and written from its own body, which no flow
                // here follows.
                ExprKind::Closure { env, .. } => {
                    for c in env {
                        let cell = self.ref_cell(*c).or_else(|| self.place_cell(*c));
                        if let Some(cell) = cell {
                            self.expose(cell);
                        }
                    }
                }
                // Its arms bind what they take apart where the walk does not follow.
                ExprKind::Switch { subject, .. } if self.tracked(*subject) => {
                    let cell = self.ref_cell(*subject).or_else(|| self.place_cell(*subject));
                    if let Some(cell) = cell {
                        self.expose(cell);
                    }
                }
                // Only read: the value is not kept.
                ExprKind::Binary { lhs, rhs, .. } => {
                    used.insert(*lhs);
                    used.insert(*rhs);
                }
                ExprKind::Unary { operand, .. } => {
                    used.insert(*operand);
                }
                ExprKind::Formatted { args, .. } => used.extend(args.iter().copied()),
                ExprKind::Len(x) => {
                    used.insert(*x);
                }
                _ => {}
            }
        }
        for s in &body.stmts {
            match &s.kind {
                StmtKind::Let { local: Some(l), init }
                    if self.births.tracked(&body.local(*l).ty) =>
                {
                    known.insert(*l);
                    let Some(init) = init else { continue };
                    self.flow(self.local(*l), *init, &mut used);
                    // `let r = &mut x`: what is written through `r` is written to `x`.
                    if matches!(
                        body.local(*l).ty,
                        Ty::Ref { mutable: true, .. } | Ty::Ptr { mutable: true, .. }
                    ) {
                        match self.ref_cell(*init) {
                            Some(c) => self.flows.edge(c, self.local(*l)),
                            None => self.flows.edge(Cell::Pool, self.local(*l)),
                        }
                    }
                }
                StmtKind::Assign { target, op: dz_hir::AssignOp::Assign, value, .. } => {
                    used.insert(*target);
                    if !self.tracked(*value) {
                        continue;
                    }
                    match self.place_cell(*target) {
                        Some(c) => {
                            self.flow(c.clone(), *value, &mut used);
                            // A reference bound anew: what is written through it is written
                            // where it now points.
                            if matches!(
                                body.ty(*value),
                                Ty::Ref { mutable: true, .. } | Ty::Ptr { mutable: true, .. }
                            ) {
                                match self.ref_cell(*value) {
                                    Some(to) => self.flows.edge(to, c),
                                    None => self.flows.edge(Cell::Pool, c),
                                }
                            }
                        }
                        None => self.escape(*value, &mut used),
                    }
                }
                StmtKind::Parallel { calls, results, .. } => {
                    for (c, r) in calls.iter().zip(results) {
                        let Some(r) = r else { continue };
                        if self.births.tracked(&body.local(*r).ty) {
                            self.flow(self.local(*r), *c, &mut used);
                            known.insert(*r);
                        }
                    }
                }
                StmtKind::Expr(e) if !tails.contains(e) => {
                    used.insert(*e);
                }
                _ => {}
            }
        }
        // Any other use of a handle keeps it where nothing follows it.
        for i in 0..body.exprs.len() {
            let id = ExprId(i as u32);
            if !used.contains(&id) && self.tracked(id) {
                self.escape(id, &mut used);
            }
        }
        // A local bound where the walk does not see, by a pattern, a `for`, a closure's
        // parameter, or a parameter of a function not only called by name, may hold any
        // handle; a reference so bound may be written through to anywhere.
        for (i, l) in body.locals.iter().enumerate() {
            let id = LocalId(i as u32);
            if known.contains(&id) || !self.births.tracked(&l.ty) {
                continue;
            }
            self.flows.edge(self.local(id), Cell::Pool);
            if self.births.handle_ref(&l.ty) {
                self.flows.edge(Cell::Pool, self.local(id));
            }
        }
    }

    /// A call's arguments: into the parameters of a body called by name, or the pool.
    fn call(&mut self, e: ExprId, callee: &Callee, args: &[ExprId], used: &mut HashSet<ExprId>) {
        if let Callee::Method { recv, owner, .. } = callee {
            if handle_method(self.births, self.res, self.body, *recv, *owner) {
                used.insert(*recv);
                // The receiver is read through, not kept: mark what it is read through.
                let mut read = Vec::new();
                sources(
                    self.births,
                    self.table,
                    self.res,
                    self.body,
                    *recv,
                    &mut Vec::new(),
                    &mut read,
                );
                used.extend(read);
            }
        }
        let target = called(self.births, self.table, self.body, e, callee)
            .and_then(|o| self.bodies.get(&o).copied());
        // A method's and a constructor's `self` is no argument: counted as one, each argument
        // went to the parameter before its own (T-1227).
        let first = target.map_or(0, |b| {
            usize::from(b.params.first().is_some_and(|p| b.local(*p).name == "self"))
        });
        for (j, a) in args.iter().enumerate() {
            if !self.tracked(*a) {
                continue;
            }
            let param = target.and_then(|b| Some((b, *b.params.get(j + first)?)));
            match param {
                Some((b, p)) if self.births.tracked(&b.local(p).ty) => {
                    let cell = Cell::Local(b.owner.clone(), p);
                    self.flow(cell.clone(), *a, used);
                    // Through `&mut`, what the callee writes is the argument's.
                    if matches!(
                        b.local(p).ty,
                        Ty::Ref { mutable: true, .. } | Ty::Ptr { mutable: true, .. }
                    ) {
                        match self.ref_cell(*a) {
                            Some(c) => self.flows.edge(c, cell),
                            None => self.flows.edge(Cell::Pool, cell),
                        }
                    }
                }
                _ => self.escape(*a, used),
            }
        }
    }

    /// The value a block ends with, when its last statement is an expression.
    fn tail(&self, b: dz_hir::BlockId) -> Option<ExprId> {
        let s = *self.body.block(b).stmts.last()?;
        match &self.body.stmt(s).kind {
            StmtKind::Expr(e) => Some(*e),
            _ => None,
        }
    }
}
