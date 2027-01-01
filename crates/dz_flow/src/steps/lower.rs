//! A body's start and end, and what every other file here lowers with: names, blocks, and the
//! instruction written where the lowering is.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dz_check::{FnSig, ItemSig, TypeTable};
use dz_hir::ty::Ty;
use dz_hir::{self as hir, Body, BodyOwner, ExprId, Hir, LocalId, StmtId};
use dz_resolve::{Resolution, SymbolId};
use dz_span::Span;

use super::ties::known::Known;
use super::types::{self, is_pointer};
use super::{
    settle, tidy, Block, BlockId, Callee, Element, Ending, Given, Instr, Made, Name, NameId,
    NameKind, Old, Op, Origin, Part, Path, Step, Steps, Terminator, Why,
};

/// Lowers `body`, or a part of it.
pub(super) fn run(
    body: &Body,
    part: Part,
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
) -> Steps {
    let mut l = Lower::new(body, part, hir, table, res);
    match part {
        Part::Body => l.body(),
        Part::ParamDefault(i) => {
            if let Some(e) = body.param_defaults.get(i).copied().flatten() {
                l.param_default(i, e);
            }
        }
    }
    l.captures_last_as_the_function();
    let mut out = l.out;
    settle::settle(&mut out, table);
    tidy::tidy(&mut out);
    out
}

/// Where a value goes.
#[derive(Clone)]
pub(super) enum Dest {
    /// Nowhere: it ends at once.
    None,
    /// Into this name, which holds nothing yet, as this type.
    Into(NameId, Ty),
    /// To the body's caller.
    Return,
}

/// What a scope does as it is left.
#[derive(Clone, Copy)]
pub(super) enum Exit {
    End(NameId),
    /// An array a loop takes the elements of: those it did not take.
    Rest(NameId),
    Defer(StmtId),
}

pub(super) struct Loop {
    pub id: Option<u32>,
    /// Where `break` and `continue` go.
    pub after: BlockId,
    pub next: BlockId,
    /// How many temporaries the statement had made where the loop began.
    pub temps: usize,
}

pub(super) struct Scope {
    pub exits: Vec<Exit>,
    /// How many temporaries the statement around had made as it opened: they are older than
    /// what it holds, and end after.
    pub temps: usize,
    pub lp: Option<Loop>,
}

/// A place, and whether it is a view's memory rather than where a view is kept (`types.rs`).
#[derive(Clone, Debug)]
pub(super) struct Place {
    pub path: Path,
    pub memory: bool,
}

pub(super) struct Lower<'a> {
    pub hir: &'a Hir,
    pub table: &'a TypeTable,
    pub res: &'a Resolution,
    pub body: &'a Body,
    pub out: Steps,
    /// Each local's name, once it has one.
    pub locals: Vec<Option<NameId>>,
    statics: HashMap<SymbolId, NameId>,
    /// `self`, where the HIR's local is typed as the value it refers to.
    self_ref: Option<LocalId>,
    /// A pack pattern's element: the part of the pack it is.
    pub parts: HashMap<LocalId, Place>,
    /// The block being written, `None` where nothing gets.
    pub block: Option<BlockId>,
    /// Whether something goes to each block.
    reached: Vec<bool>,
    pub scopes: Vec<Scope>,
    /// The values the statement has made that nothing named holds, in order: they end with it,
    /// the last first.
    pub temps: Vec<NameId>,
    /// The scope of the innermost statement: what `&make()` makes lives as long.
    pub stmt_scope: usize,
    /// Values already made, that a place is about to be reached through.
    pub roots: HashMap<ExprId, Place>,
    /// The fields a constructor's opening statements build, by the statement's target.
    pub opening: HashSet<ExprId>,
    pub ctor_self: Option<NameId>,
    /// What the body returns, as its caller has it on success.
    pub ret: Ty,
    pub fallible: bool,
    pub unsafe_depth: u32,
    /// Inside a formatting macro's block, whose calls are its own.
    pub in_format: bool,
    /// The calls being lowered, the innermost last: whose parameter a default is.
    pub calls: Vec<ExprId>,
    pub at: (Span, Origin),
    /// Where each closure written so far in the function, or in the pass of a `parallel for` that this is in,
    /// keeps what it captured.
    pub captures: Vec<NameId>,
    /// The `defer`s being written out here.
    pub deferring: Vec<StmtId>,
    /// The signature each call is of: asked for by whoever needs its type, and by the call.
    pub sigs: RefCell<HashMap<ExprId, Option<Rc<FnSig>>>>,
    pub known: Rc<Known>,
}

impl<'a> Lower<'a> {
    fn new(
        body: &'a Body,
        part: Part,
        hir: &'a Hir,
        table: &'a TypeTable,
        res: &'a Resolution,
    ) -> Self {
        let out = Steps {
            owner: body.owner.clone(),
            part,
            names: Vec::new(),
            blocks: vec![Block::default()],
            entry: BlockId(0),
            params: Vec::new(),
            unknown: Vec::new(),
        };
        Lower {
            hir,
            table,
            res,
            body,
            out,
            locals: vec![None; body.locals.len()],
            statics: HashMap::new(),
            self_ref: None,
            parts: HashMap::new(),
            block: Some(BlockId(0)),
            reached: vec![true],
            scopes: Vec::new(),
            temps: Vec::new(),
            stmt_scope: 0,
            roots: HashMap::new(),
            opening: HashSet::new(),
            ctor_self: None,
            ret: body.ret.clone(),
            fallible: body.fallible,
            unsafe_depth: 0,
            in_format: false,
            calls: Vec::new(),
            at: (body.span, Origin::Body),
            captures: Vec::new(),
            deferring: Vec::new(),
            sigs: RefCell::new(HashMap::new()),
            known: Known::of(table),
        }
    }

    // --- a body ------------------------------------------------------------------------

    fn body(&mut self) {
        let body = self.body;
        self.unsafe_depth = u32::from(self.is_unsafe_fn());
        self.open(None);
        let ctor = matches!(body.owner, BodyOwner::Ctor { .. });
        for (i, &p) in body.params.iter().enumerate() {
            let local = body.local(p);
            if ctor && local.name == "self" {
                continue;
            }
            let mut ty = local.ty.clone();
            if i == 0 && local.name == "self" && !matches!(ty, Ty::Ref { .. }) {
                ty = Ty::reference(local.mutable, ty);
                self.self_ref = Some(p);
            }
            let n = self.name(NameKind::Param(p), ty, local.span);
            self.locals[p.index()] = Some(n);
            self.out.params.push(n);
            self.holds(n);
        }
        if ctor {
            self.constructor();
            return;
        }
        // A constant's body, and a static's, is its value, whatever type it says it returns.
        let value =
            dz_check::lift::is_value(&body.owner) || matches!(body.owner, BodyOwner::Static(_));
        if value && matches!(self.ret, Ty::Void) {
            if let Some(e) = dz_check::storage::single_expr(body) {
                self.ret = body.ty(e).clone();
            }
        }
        if matches!(self.ret, Ty::Void) && !self.fallible {
            self.stmts(body.root, &Dest::None);
            if self.block.is_some() {
                self.finish_return();
            }
        } else {
            self.stmts(body.root, &Dest::Return);
        }
        self.scopes.pop();
    }

    /// Each way out of the function ends what its closures captured: one may have been written before a closure that
    /// a loop makes before it is taken.
    fn captures_last_as_the_function(&mut self) {
        for b in &mut self.out.blocks {
            if !matches!(b.end, Terminator::Return(_)) {
                continue;
            }
            let (span, from) = (b.instrs.last()).map_or(self.at, |i| (i.span, i.from));
            for n in &self.captures {
                let op = Op::End { place: Path::of(*n), how: Ending::Gone, maybe: false };
                b.instrs.push(Instr { op, span, from, is_unsafe: false, index: None });
            }
        }
        let all = std::mem::take(&mut self.captures);
        self.captures_from((BlockId(0), 0), &all);
    }

    /// Where the closures `all` keep what they captured is there from instruction `at` on.
    pub fn captures_from(&mut self, (block, at): (BlockId, usize), all: &[NameId]) {
        let (span, from) = self.at;
        let made = all.iter().map(|n| {
            let op = Op::Make { to: *n, what: Made::Tuple, parts: Vec::new() };
            Instr { op, span, from, is_unsafe: false, index: None }
        });
        self.out.blocks[block.index()].instrs.splice(at..at, made);
    }

    fn is_unsafe_fn(&self) -> bool {
        let methods = |owner| self.table.methods_sig(owner);
        match &self.body.owner {
            BodyOwner::Fn(sym) => {
                matches!(self.table.get(*sym), Some(ItemSig::Fn(s)) if s.is_unsafe)
            }
            BodyOwner::Method { owner, name } | BodyOwner::TraitDefaults { owner, name } => {
                methods(*owner).and_then(|s| s.methods.get(name)).is_some_and(|s| s.is_unsafe)
            }
            BodyOwner::ImplMethod { imp, name } => (self.table.impls().get(*imp as usize))
                .and_then(|i| i.methods.get(name))
                .is_some_and(|s| s.is_unsafe),
            BodyOwner::Ctor { owner, index } => {
                methods(*owner).and_then(|s| s.ctors.get(*index)).is_some_and(|s| s.is_unsafe)
            }
            _ => false,
        }
    }

    /// A constructor's `self` is a value it builds, its fields at their defaults first, then
    /// its base's from what `super(…)` made, and returns. A field one of its opening
    /// statements sets, where the default would run code, is built by that statement instead.
    fn constructor(&mut self) {
        let body = self.body;
        let me = body.params.iter().copied().find(|p| body.local(*p).name == "self");
        let Some(me) = me else {
            self.stmts(body.root, &Dest::None);
            self.scopes.pop();
            return;
        };
        let ty = body.local(me).ty.peeled_refs().clone();
        let this = self.name(NameKind::Local(me), ty.clone(), body.local(me).span);
        self.locals[me.index()] = Some(this);
        self.ctor_self = Some(this);
        self.ret = ty.clone();
        let sig = ty.named().and_then(|s| self.table.struct_sig(s));
        let inherited = match (sig, body.base_init) {
            (Some(s), Some(_)) => s.inherited,
            _ => 0,
        };
        let opening = self.ctor_opening(&ty);
        let mut later: Vec<usize> = (0..inherited).collect();
        later.extend(opening.iter().map(|(i, _)| *i));
        self.opening = opening.into_iter().map(|(_, target)| target).collect();
        let mut parts = self.defaults_of_fields(&ty, &later);
        if let Some(init) = body.base_init {
            // The base is made after the defaults, and is the first of its fields whole: its
            // `drop`, where it has one, is the new value's to run.
            parts.drain(..inherited.min(parts.len()));
            let base = body.ty(init).clone();
            let b = self.bare(base);
            let v = self.value_to(init, Some(b));
            self.store(b, v);
            parts.push((None, Given::Value(b)));
        }
        self.op(Op::Make { to: this, what: Made::Struct, parts });
        if body.base_init.is_some() {
            self.flush(0);
        }
        self.stmts(body.root, &Dest::None);
        if self.block.is_some() {
            self.finish_return();
        }
        self.scopes.pop();
    }

    /// `body.param_defaults[i]`, as its parameter takes it, computed in a function of its own
    /// and handed back.
    fn param_default(&mut self, i: usize, e: ExprId) {
        let body = self.body;
        self.open(None);
        let first = body.params.len().saturating_sub(body.param_defaults.len());
        self.ret = match body.params.get(first + i) {
            Some(p) => body.local(*p).ty.clone(),
            None => body.ty(e).clone(),
        };
        self.fallible = false;
        self.return_value(Some(e));
        self.scopes.pop();
    }

    // --- names -------------------------------------------------------------------------

    pub fn name(&mut self, kind: NameKind, ty: Ty, span: Span) -> NameId {
        let outlives =
            matches!(kind, NameKind::Static(_) | NameKind::Const(_) | NameKind::Literal(_));
        let owns = !outlives && types::owns(self.table, &ty);
        self.out.names.push(Name { kind, ty, span, owns, kept: false, handed: false });
        NameId(self.out.names.len() as u32 - 1)
    }

    pub fn ty(&self, e: ExprId) -> &'a Ty {
        self.body.ty(e)
    }

    pub fn name_ty(&self, n: NameId) -> &Ty {
        &self.out.names[n.index()].ty
    }

    /// The name of the body's local `l`, which its declaration makes.
    pub fn local(&mut self, l: LocalId) -> NameId {
        if let Some(n) = self.locals[l.index()] {
            return n;
        }
        let local = self.body.local(l);
        let n = self.name(NameKind::Local(l), local.ty.clone(), local.span);
        self.locals[l.index()] = Some(n);
        n
    }

    /// The place `l` names.
    pub fn local_place(&mut self, l: LocalId) -> Place {
        if let Some(p) = self.parts.get(&l) {
            return p.clone();
        }
        let path = Path::of(self.local(l));
        if self.self_ref != Some(l) {
            return Place { path, memory: false };
        }
        // `self` in the body is what the reference it is given refers to; of a view, that is
        // the memory it views.
        let local = self.body.local(l);
        let memory = !local.mutable && types::is_view(&local.ty);
        Place { path: path.then(Step::Deref), memory }
    }

    pub fn static_name(&mut self, sym: SymbolId, ty: &Ty) -> NameId {
        if let Some(n) = self.statics.get(&sym) {
            return *n;
        }
        let n = self.name(NameKind::Static(sym), ty.clone(), self.at.0);
        self.statics.insert(sym, n);
        n
    }

    pub fn literal(&mut self, ty: &Ty, value: Option<i128>) -> NameId {
        self.name(NameKind::Literal(value), ty.clone(), self.at.0)
    }

    /// The name of a value there is none of: an expression that gives none.
    pub fn nothing(&mut self) -> NameId {
        self.literal(&Ty::Void, None)
    }

    /// A name for a value about to be made, which the statement ends unless something takes it.
    pub fn temp(&mut self, ty: Ty) -> NameId {
        let n = self.bare(ty);
        self.ends_with_statement(n);
        n
    }

    /// The same, whose end is whoever asked's to say.
    ///
    /// The storage of one that owns nothing lasts as long as the block it is made in, which says
    /// so for every one: `settle.rs` takes out the ends of those nothing refers to.
    pub fn bare(&mut self, ty: Ty) -> NameId {
        let n = self.name(NameKind::Temp, ty, self.at.0);
        if !self.out.names[n.index()].owns {
            if let Some(s) = self.scopes.last_mut() {
                s.exits.push(Exit::End(n));
            }
        }
        n
    }

    pub fn ends_with_statement(&mut self, n: NameId) {
        if self.out.names[n.index()].owns {
            self.temps.push(n);
        }
    }

    pub fn want(&mut self, want: Option<NameId>, ty: &Ty) -> NameId {
        match want {
            Some(n) => n,
            None => self.temp(ty.clone()),
        }
    }

    pub fn is_literal(&self, n: NameId) -> bool {
        matches!(self.out.names[n.index()].kind, NameKind::Literal(_))
    }

    // --- instructions ------------------------------------------------------------------

    pub fn op(&mut self, op: Op) {
        let Some(b) = self.block else { return };
        let (span, from) = self.at;
        let is_unsafe = self.unsafe_depth > 0;
        self.out.blocks[b.index()].instrs.push(Instr { op, span, from, is_unsafe, index: None });
    }

    pub fn call(&mut self, to: Option<NameId>, callee: Callee, args: Vec<NameId>, why: Why) {
        self.op(Op::Call { to, callee, args, why });
    }

    /// The call just written is of the element `index`, if it was written.
    pub fn is_of_element(&mut self, index: Option<Element>) {
        let Some(b) = self.block else { return };
        if let Some(Element::Name { name, .. }) = index {
            self.out.names[name.index()].kept = true;
        }
        if let Some(last) = self.out.blocks[b.index()].instrs.last_mut() {
            last.index = index;
        }
    }

    /// `n` made as `what`, of `parts` in order, none of which has a place in it.
    pub fn make(&mut self, to: NameId, what: Made, parts: &[NameId]) {
        let parts = parts.iter().map(|p| (None, Given::Value(*p))).collect();
        self.op(Op::Make { to, what, parts });
    }

    /// A reference to `place`, of type `ty`.
    pub fn borrow(&mut self, want: Option<NameId>, ty: Ty, place: Path, mutable: bool) -> NameId {
        let mut place = place;
        if self.is_literal(place.root) && place.is_own() {
            // `&5`: a literal has no storage until something refers to it.
            let of = self.name_ty(place.root).clone();
            let kept = self.temp(of);
            self.store(kept, place.root);
            place.root = kept;
        }
        let to = self.want(want, &ty);
        self.op(Op::Borrow { to, place, mutable });
        to
    }

    pub fn read(&mut self, want: Option<NameId>, ty: &Ty, place: Path, moved: bool) -> NameId {
        let to = self.want(want, ty);
        self.op(Op::Read { to, place, moved });
        to
    }

    /// `value` is what `to` holds, unless it was made there.
    pub fn store(&mut self, to: NameId, value: NameId) {
        if to != value {
            self.op(Op::Write { place: Path::of(to), value, old: Old::None });
        }
    }

    /// `value` is read and kept nowhere. Not said of what no reference can tell.
    pub fn used(&mut self, name: NameId) {
        if !self.is_literal(name) {
            self.op(Op::Use { name });
        }
    }

    /// Something no step can name, and why; stage by stage these are to go.
    pub fn unknown(&mut self, why: &'static str) {
        if self.block.is_some() {
            self.out.unknown.push((why, self.at.0));
        }
    }

    /// Does `f` with the instructions it writes said to come from `from`.
    pub fn at<R>(&mut self, span: Span, from: Origin, f: impl FnOnce(&mut Self) -> R) -> R {
        let outer = std::mem::replace(&mut self.at, (span, from));
        let r = f(self);
        self.at = outer;
        r
    }

    // --- blocks ------------------------------------------------------------------------

    pub fn new_block(&mut self) -> BlockId {
        self.out.blocks.push(Block::default());
        self.reached.push(false);
        BlockId(self.out.blocks.len() as u32 - 1)
    }

    /// Ends the block being written, if there is one.
    pub fn end(&mut self, t: Terminator) {
        let Some(b) = self.block.take() else { return };
        for to in t.targets() {
            self.reached[to.index()] = true;
        }
        self.out.blocks[b.index()].end = t;
    }

    pub fn go(&mut self, to: BlockId) {
        self.end(Terminator::Jump(to));
    }

    /// Goes on in `b`, which everything that goes to it already has, or it is a loop's.
    pub fn start(&mut self, b: BlockId) {
        self.block = self.reached[b.index()].then_some(b);
    }

    // --- types -------------------------------------------------------------------------

    pub fn owns(&self, t: &Ty) -> bool {
        types::owns(self.table, t)
    }

    /// Whether a copy of a `t` and a move of it are the same.
    pub fn plain(&self, t: &Ty) -> bool {
        match t {
            Ty::Named { .. }
            | Ty::Param(_)
            | Ty::Assoc(_)
            | Ty::Optional(_)
            | Ty::Array { .. }
            | Ty::Variant(..)
            | Ty::SelfTy => self.table.plain(t),
            // A pattern over a pack, and a tuple that holds one, as what it repeats.
            Ty::Each(e) => self.plain(&e.ty),
            Ty::Tuple(parts) => parts.iter().all(|p| self.plain(p)),
            Ty::OwnPtr { .. } | Ty::Fallible(_) => false,
            _ => true,
        }
    }

    pub fn type_after(&self, t: &Ty, step: &Step) -> Ty {
        types::step_type(self.table, t, false, step).map_or(Ty::Error, |(t, _)| t)
    }

    /// `std`'s `Error`.
    pub fn error_ty(&self) -> Ty {
        self.res.lookup(self.res.prelude, "Error").map_or(Ty::Error, Ty::plain)
    }

    /// Whether `l` is a number nothing changes after it is set.
    pub fn is_unchanging(&self, l: LocalId) -> bool {
        let local = self.body.local(l);
        matches!(local.ty, Ty::Int(_)) && !local.mutable && !self.parts.contains_key(&l)
    }

    /// Which element the index `e` is, where that can be told, and nothing has to run to.
    pub fn known_index(&mut self, e: ExprId) -> Option<Element> {
        match &self.body.expr(e).kind {
            hir::ExprKind::Int(v) => Some(Element::Literal(*v)),
            hir::ExprKind::Local(l) if self.is_unchanging(*l) => {
                Some(Element::Name { name: self.local(*l), plus: 0 })
            }
            hir::ExprKind::Binary { op, lhs, rhs } => {
                let hir::ExprKind::Int(by) = self.body.expr(*rhs).kind else { return None };
                let by = match op {
                    hir::BinaryOp::Add => by,
                    hir::BinaryOp::Sub => -by,
                    _ => return None,
                };
                match self.known_index(*lhs)? {
                    Element::Literal(v) => Some(Element::Literal(v + by)),
                    Element::Name { name, plus } => Some(Element::Name { name, plus: plus + by }),
                    Element::Any => None,
                }
            }
            _ => None,
        }
    }

    /// `p`, a place of type `t`, reached through every reference and pointer, and what is there.
    pub fn through(&self, mut p: Place, t: &Ty) -> (Place, Ty) {
        let mut t = t.clone();
        while is_pointer(&t) {
            (p, t) = self.through_one(p, &t);
        }
        (p, t)
    }

    /// The same through one of them.
    pub fn through_one(&self, p: Place, t: &Ty) -> (Place, Ty) {
        match t {
            // The `&T` it refers to is what is in it: there is no other place to go to.
            Ty::Ref { inner, .. } if types::ref_to_ref(self.table, t) => (p, (**inner).clone()),
            Ty::Ref { mutable, inner } => {
                let memory = !mutable && types::is_view(inner);
                (Place { path: p.path.then(Step::Deref), memory }, (**inner).clone())
            }
            Ty::Ptr { inner, .. } => {
                (Place { path: p.path.then(Step::Raw), memory: false }, (**inner).clone())
            }
            Ty::OwnPtr { inner, .. } => {
                (Place { path: p.path.then(Step::Owned), memory: false }, (**inner).clone())
            }
            t => (p, t.clone()),
        }
    }
}
