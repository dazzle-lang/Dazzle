//! Where the value of each handle may have been made (spec §14.5, D-0164), over the whole program:
//! each `Rc<T>(…)` is a birthplace, and two handles with none in common keep no one value.
//!
//! What a handle goes through is a [`Cell`]: a local, a parameter and a result of a body, and a
//! field, one for all the values of its struct. Each instruction that puts a handle from one in
//! another is an arrow between them, both ways where it is a reference to the handle that goes.
//! A handle that goes anywhere else is in the pool, and one from anywhere else may be any there.
//! Anywhere else is the case that nothing here has a line for.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dz_check::ItemSig;
use dz_hir::ty::Ty;
use dz_hir::{Body, BodyOwner, Callee as Hir, ExprId, ExprKind};
use dz_resolve::SymbolId;

use super::program::Program;
use crate::share;
use crate::steps::{
    types, Callee, Given, Instr, Made, NameId, NameKind, Op, Part, Path, Step, Steps, Terminator,
};

/// Some birthplaces, in order; none for any there may be.
pub type Births = Option<Arc<Vec<u32>>>;

/// Whether one value may be of both.
pub fn may_meet(a: &Births, b: &Births) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.iter().any(|n| b.binary_search(n).is_ok()),
        _ => true,
    }
}

/// The birthplace of what is made out of sight, in `std` say. It is in the pool.
const UNSEEN: u32 = 0;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Cell {
    Pool,
    Name(BodyOwner, u32),
    Result(BodyOwner),
    Field(SymbolId, Arc<str>),
}

/// What was found: the birthplaces of each cell.
pub struct Birthplaces {
    cells: HashMap<Cell, usize>,
    sets: Vec<Births>,
}

impl Birthplaces {
    /// Those of the handle that the name `n` of the body `owner` is, or refers to.
    pub fn of(&self, owner: &BodyOwner, n: NameId) -> Births {
        self.at(&Cell::Name(owner.clone(), n.0))
    }

    fn at(&self, c: &Cell) -> Births {
        self.cells.get(c).and_then(|i| self.sets[*i].clone())
    }

    /// Those of the handle that the field `name` of a `sym` is; or, with none, of one kept where
    /// nothing tells them apart.
    pub fn kept(&self, field: Option<(SymbolId, &str)>) -> Births {
        match field.map(|(sym, name)| Cell::Field(sym, name.into())) {
            Some(c) if self.cells.contains_key(&c) => self.at(&c),
            _ => self.at(&Cell::Pool),
        }
    }
}

struct Finder<'p, 'a> {
    program: &'p Program<'a>,
    lowered: Vec<(&'a Body, Arc<Steps>)>,
    /// The body's own part of each owner's.
    of: HashMap<BodyOwner, usize>,
    cells: HashMap<Cell, usize>,
    /// The cells that have all that is in each.
    arrows: Vec<Vec<usize>>,
    made: Vec<Vec<u32>>,
    next: u32,
    /// The parameters: one that nothing gives a handle is of what nothing here calls.
    params: Vec<usize>,
    /// The fields that something puts a value in, a `null` too.
    filled: HashSet<usize>,
}

pub fn find(program: &Program<'_>) -> Birthplaces {
    let bodies: Vec<&Body> = (program.hir.bodies().flat_map(|(_, body)| body.with_closures()))
        .filter(|b| !program.is_of_std(&b.owner))
        .collect();
    let parts = share::on_each(&bodies, |b| b.exprs.len(), |b| program.keep_lowered(b));
    let lowered: Vec<_> = (bodies.iter().zip(&parts))
        .flat_map(|(b, parts)| parts.iter().map(|s| (*b, s.clone())))
        .collect();
    let of = (lowered.iter().enumerate())
        .filter(|(_, (_, s))| s.part == Part::Body)
        .map(|(i, (b, _))| (b.owner.clone(), i))
        .collect();
    let mut f = Finder {
        program,
        lowered: Vec::new(),
        of,
        cells: HashMap::new(),
        arrows: Vec::new(),
        made: Vec::new(),
        next: UNSEEN + 1,
        params: Vec::new(),
        filled: HashSet::new(),
    };
    let pool = f.cell(Cell::Pool);
    f.made[pool].push(UNSEEN);
    f.lowered = lowered;
    for i in 0..f.lowered.len() {
        f.body(i);
    }
    f.spread()
}

impl Finder<'_, '_> {
    fn cell(&mut self, c: Cell) -> usize {
        if let Some(i) = self.cells.get(&c) {
            return *i;
        }
        self.arrows.push(Vec::new());
        self.made.push(Vec::new());
        self.cells.insert(c, self.arrows.len() - 1);
        self.arrows.len() - 1
    }

    /// What is in `from` may be in `to`; and the other way about, where a `ty` refers to it.
    fn goes(&mut self, from: Cell, to: Cell, ty: &Ty) {
        let is_field = matches!(to, Cell::Field(..));
        let (from, to) = (self.cell(from), self.cell(to));
        if is_field {
            self.filled.insert(to);
        }
        self.arrows[from].push(to);
        if matches!(ty, Ty::Ref { .. }) {
            self.arrows[to].push(from);
        }
    }

    /// It is given to what may do anything with it.
    fn lost(&mut self, c: Cell, ty: &Ty) {
        self.goes(c, Cell::Pool, ty);
    }

    /// Whether a `t` is a handle, or a reference to one, or there may be one of these.
    fn is_one(&self, t: &Ty) -> bool {
        match t {
            Ty::Ref { inner, .. } | Ty::Optional(inner) | Ty::Fallible(inner) => self.is_one(inner),
            _ => self.program.counted.is_handle(t),
        }
    }

    fn body(&mut self, at: usize) {
        let lowered = std::mem::take(&mut self.lowered);
        let (body, steps) = &lowered[at];
        let owner = &body.owner;
        let own = |n: NameId| Cell::Name(owner.clone(), n.0);
        let ty = |n: NameId| &steps.names[n.index()].ty;
        let is_called_unseen = self.is_called_unseen(owner);
        for (i, name) in steps.names.iter().enumerate() {
            if matches!(name.kind, NameKind::Static(_)) && self.is_one(&name.ty) {
                let i = NameId(i as u32);
                self.lost(own(i), &Ty::Ref { mutable: true, inner: Arc::new(Ty::Void) });
            }
        }
        if steps.part == Part::Body {
            for (i, p) in steps.params.iter().enumerate() {
                if self.is_one(ty(*p)) {
                    let at = self.cell(own(*p));
                    self.params.push(at);
                }
                if self.is_one(ty(*p)) && i >= body.captures && is_called_unseen {
                    self.lost(own(*p), ty(*p));
                    self.goes(Cell::Pool, own(*p), ty(*p));
                }
            }
        }
        for block in &steps.blocks {
            for i in &block.instrs {
                self.instr(body, steps, i, &lowered);
            }
            if let Terminator::Return(Some(n)) = &block.end {
                if self.is_one(ty(*n)) {
                    // A default says what it is by its value.
                    let is_default = matches!(owner, BodyOwner::FieldDefault { .. });
                    let to = match steps.part {
                        Part::Body if is_default || self.is_one(&body.ret) => {
                            Cell::Result(owner.clone())
                        }
                        _ => Cell::Pool,
                    };
                    let is_pool = to == Cell::Pool;
                    self.goes(own(*n), to.clone(), ty(*n));
                    if is_called_unseen && !is_pool {
                        self.lost(to, ty(*n));
                    }
                }
            }
        }
        self.lowered = lowered;
    }

    /// Whether anything but a call that names it may call the body: a trait's, a `virtual` one's,
    /// a function value's.
    fn is_called_unseen(&self, owner: &BodyOwner) -> bool {
        let table = self.program.table;
        match owner {
            BodyOwner::Closure { .. }
            | BodyOwner::ImplMethod { .. }
            | BodyOwner::TraitDefaults { .. }
            | BodyOwner::Copy(_)
            | BodyOwner::Drop(_) => true,
            BodyOwner::Method { owner: of, name } => {
                let sig = table.methods_sig(*of).and_then(|s| s.methods.get(name));
                matches!(table.get(*of), Some(ItemSig::Trait(_)))
                    || sig.is_none_or(|s| s.dispatch != dz_ast::Dispatch::Static)
                    || self.program.is_a_value(owner)
            }
            BodyOwner::Fn(_) => self.program.is_a_value(owner),
            BodyOwner::Ctor { .. }
            | BodyOwner::Const(_)
            | BodyOwner::Static(_)
            | BodyOwner::AssocConst { .. }
            | BodyOwner::FieldDefault { .. }
            | BodyOwner::PayloadDefault { .. } => false,
        }
    }

    /// The cell of the handle at `path`.
    fn at(&self, body: &Body, steps: &Steps, path: &Path) -> Cell {
        let table = self.program.table;
        let name = &steps.names[path.root.index()];
        let mut at = (name.ty.clone(), false);
        let mut cell = Cell::Name(body.owner.clone(), path.root.0);
        for step in &path.steps {
            match step {
                Step::Deref | Step::Some | Step::Ok => {}
                Step::Field(field) => {
                    cell = match &at.0 {
                        Ty::Named { sym, .. } => self.field(*sym, field),
                        _ => Cell::Pool,
                    };
                }
                _ => cell = Cell::Pool,
            }
            at = types::step_type(table, &at.0, at.1, step).unwrap_or((Ty::Error, false));
        }
        cell
    }

    /// The field `name` of `sym`, in the struct that declares it.
    fn field(&self, sym: SymbolId, name: &Arc<str>) -> Cell {
        let program = self.program;
        let mut found = Cell::Pool;
        for s in program.table.with_bases(sym) {
            let Some(sig) = program.table.struct_sig(s) else { break };
            let Some(f) = sig.fields.iter().find(|f| *f.name == **name) else { break };
            let is_seen = !program.is_std(s) && !sig.is_union && !f.in_union && self.is_one(&f.ty);
            found = if is_seen { Cell::Field(s, name.clone()) } else { Cell::Pool };
        }
        found
    }

    fn instr(&mut self, body: &Body, steps: &Steps, i: &Instr, all: &[(&Body, Arc<Steps>)]) {
        let own = |n: NameId| Cell::Name(body.owner.clone(), n.0);
        let ty = |n: NameId| &steps.names[n.index()].ty;
        let refers = Ty::Ref { mutable: true, inner: Arc::new(Ty::Void) };
        match &i.op {
            Op::Borrow { to, place, .. } => {
                if self.is_one(&self.program.type_at(steps, place)) {
                    let at = self.at(body, steps, place);
                    let to = if self.is_one(ty(*to)) { own(*to) } else { Cell::Pool };
                    self.goes(at, to, &refers);
                }
            }
            Op::Read { to, place, .. } => {
                if self.is_one(&self.program.type_at(steps, place)) {
                    let at = self.at(body, steps, place);
                    let into = if self.is_one(ty(*to)) { own(*to) } else { Cell::Pool };
                    self.goes(at, into, ty(*to));
                }
            }
            Op::Write { place, value, .. } => {
                if self.is_one(ty(*value)) {
                    let at = self.at(body, steps, place);
                    let is_kept = self.is_one(&self.program.type_at(steps, place));
                    let at = if is_kept { at } else { Cell::Pool };
                    self.goes(own(*value), at, ty(*value));
                }
            }
            Op::Make { to, what, parts } => {
                for (n, (step, given)) in parts.iter().enumerate() {
                    let Given::Value(v) = given else { continue };
                    if let (Made::Struct, Some(step), false) = (what, step, self.is_one(ty(*v))) {
                        let path = Path { root: *to, steps: vec![step.clone()] };
                        let at = self.at(body, steps, &path);
                        if matches!(at, Cell::Field(..)) {
                            let at = self.cell(at);
                            self.filled.insert(at);
                        }
                    }
                    if !self.is_one(ty(*v)) {
                        // It is made of a pointer: whose, no cell says.
                        if self.is_one(ty(*to)) {
                            self.goes(Cell::Pool, own(*to), &refers);
                        }
                        continue;
                    }
                    let into = match (what, step) {
                        // What it is worked out of is only read.
                        (Made::Operator | Made::Len | Made::Count, _) => continue,
                        (Made::Closure(index), _) => {
                            let parent = Box::new(body.owner.clone());
                            let closure = BodyOwner::Closure { parent, index: *index };
                            let param = self.of.get(&closure).map(|i| all[*i].1.params.get(n));
                            match param.flatten() {
                                Some(p) => Cell::Name(closure, p.0),
                                None => Cell::Pool,
                            }
                        }
                        (Made::Struct | Made::Some | Made::Ok, Some(step)) => {
                            let path = Path { root: *to, steps: vec![step.clone()] };
                            self.at(body, steps, &path)
                        }
                        (Made::Convert, _) if self.is_one(ty(*to)) => own(*to),
                        _ => Cell::Pool,
                    };
                    self.goes(own(*v), into, ty(*v));
                }
            }
            Op::Call { to, callee, args, .. } => self.call(body, steps, *to, callee, args, all),
            Op::End { .. } | Op::Use { .. } | Op::Parallel { .. } => {}
        }
    }

    fn call(
        &mut self,
        body: &Body,
        steps: &Steps,
        to: Option<NameId>,
        callee: &Callee,
        args: &[NameId],
        all: &[(&Body, Arc<Steps>)],
    ) {
        let own = |n: NameId| Cell::Name(body.owner.clone(), n.0);
        let ty = |n: NameId| &steps.names[n.index()].ty;
        let to = to.filter(|t| self.is_one(ty(*t)));
        let given: Vec<NameId> = args.iter().copied().filter(|a| self.is_one(ty(*a))).collect();
        if to.is_none() && given.is_empty() {
            return;
        }
        // The same value, by another handle.
        let is_copy = match callee {
            Callee::Clone => true,
            Callee::Written(e) => self.is_of_handles(body, *e),
            _ => false,
        };
        if is_copy {
            if let Some(to) = to {
                for a in given {
                    self.goes(own(a), own(to), &Ty::Void);
                }
            }
            return;
        }
        match callee {
            // A `null`.
            Callee::Constant(_) | Callee::DefaultOf(_) => return,
            Callee::Default(owner) if self.of.contains_key(owner) => {
                if let Some(to) = to {
                    self.goes(Cell::Result(owner.clone()), own(to), &Ty::Void);
                }
                return;
            }
            Callee::Written(e) => {
                if self.makes_one(body, *e) {
                    if let Some(to) = to {
                        let at = self.cell(own(to));
                        self.made[at].push(self.next);
                        self.next += 1;
                    }
                    // A handle that is the value of another.
                    for a in given {
                        self.lost(own(a), ty(a));
                    }
                    return;
                }
                if let Some(owner) = self.called(body, *e) {
                    let (to_body, to_steps) = &all[self.of[&owner]];
                    if to_steps.params.len() == args.len() {
                        for (a, p) in args.iter().zip(&to_steps.params) {
                            if !self.is_one(ty(*a)) {
                                continue;
                            }
                            // One that takes any type knows of no handle, and keeps none of a cell.
                            let is_told = self.is_one(&to_steps.names[p.index()].ty);
                            let at = match is_told {
                                true => Cell::Name(owner.clone(), p.0),
                                false => Cell::Pool,
                            };
                            self.goes(own(*a), at, ty(*a));
                        }
                        if let Some(to) = to {
                            let from = match self.is_one(&to_body.ret) {
                                true => Cell::Result(owner),
                                false => Cell::Pool,
                            };
                            self.goes(from, own(to), ty(to));
                        }
                        return;
                    }
                }
            }
            _ => {}
        }
        for a in given {
            self.lost(own(a), ty(a));
        }
        if let Some(to) = to {
            self.goes(Cell::Pool, own(to), ty(to));
        }
    }

    /// Whether the call is of what an `Rc`, a `Weak` or any [`Nullable`] has: it gives the same
    /// value's handle, or nothing of it.
    fn is_of_handles(&self, body: &Body, e: ExprId) -> bool {
        let ExprKind::Call { callee, .. } = &body.expr(e).kind else { return false };
        let counted = &self.program.counted;
        match callee {
            Hir::Method { owner, .. } | Hir::Assoc { owner, .. } => {
                [counted.rc, counted.weak, counted.nullable].contains(&Some(*owner))
            }
            Hir::Ctor { owner, .. } => counted.weak == Some(*owner),
            _ => false,
        }
    }

    /// Whether the call is an `Rc<T>(…)`.
    fn makes_one(&self, body: &Body, e: ExprId) -> bool {
        matches!(&body.expr(e).kind, ExprKind::Call { callee: Hir::Ctor { owner, .. }, .. }
            if self.program.counted.rc == Some(*owner))
    }

    /// The body that a call names, where it is that one alone and is there to be read.
    fn called(&self, body: &Body, e: ExprId) -> Option<BodyOwner> {
        let ExprKind::Call { callee, .. } = &body.expr(e).kind else { return None };
        let table = self.program.table;
        let found = match callee {
            Hir::Fn { sym, .. } => BodyOwner::Fn(*sym),
            Hir::Method { owner, name, .. } => {
                let sig = table.methods_sig(*owner)?.methods.get(name)?;
                let is_one = sig.dispatch == dz_ast::Dispatch::Static
                    && !matches!(table.get(*owner), Some(ItemSig::Trait(_)));
                is_one.then(|| BodyOwner::Method { owner: *owner, name: name.clone() })?
            }
            Hir::BaseMethod { owner, name, .. } | Hir::Assoc { owner, name, .. } => {
                BodyOwner::Method { owner: *owner, name: name.clone() }
            }
            Hir::Ctor { owner, index } => BodyOwner::Ctor { owner: *owner, index: *index },
            Hir::TraitFn { .. } | Hir::Value(_) => return None,
        };
        self.of.contains_key(&found).then_some(found)
    }

    /// Each cell with what any way of arrows brings to it.
    fn spread(self) -> Birthplaces {
        let words = self.next as usize / 64 + 1;
        let mut bits = vec![vec![0u64; words]; self.arrows.len()];
        let mut todo = Vec::new();
        for (i, made) in self.made.iter().enumerate() {
            for n in made {
                bits[i][*n as usize / 64] |= 1 << (n % 64);
            }
            if !made.is_empty() {
                todo.push(i);
            }
        }
        self.follow(&mut bits, todo);
        // Whoever will call it may give it any there is.
        let unfilled = |i: &usize| bits[*i].iter().all(|w| *w == 0);
        let any: Vec<usize> = self.params.iter().copied().filter(unfilled).collect();
        for i in &any {
            for n in 0..self.next {
                bits[*i][n as usize / 64] |= 1 << (n % 64);
            }
        }
        self.follow(&mut bits, any);
        let mut sets: Vec<Births> = (bits.iter())
            .map(|b| {
                let has = |n: &u32| b[*n as usize / 64] & (1 << (n % 64)) != 0;
                Some(Arc::new((0..self.next).filter(has).collect()))
            })
            .collect();
        // Nothing is put in a field with none but `null`, where anything is. Of all else with none
        // nothing is known.
        for (i, set) in sets.iter_mut().enumerate() {
            let is_empty = set.as_ref().is_some_and(|b| b.is_empty());
            if is_empty && !self.filled.contains(&i) {
                *set = None;
            }
        }
        Birthplaces { cells: self.cells, sets }
    }

    fn follow(&self, bits: &mut [Vec<u64>], mut todo: Vec<usize>) {
        while let Some(i) = todo.pop() {
            let from = bits[i].clone();
            for &to in &self.arrows[i] {
                let mut is_new = false;
                for (has, gets) in bits[to].iter_mut().zip(&from) {
                    is_new |= gets & !*has != 0;
                    *has |= gets;
                }
                if is_new {
                    todo.push(to);
                }
            }
        }
    }
}
