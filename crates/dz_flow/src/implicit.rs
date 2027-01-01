//! The code a body runs that no call in it names (T-0943, T-0959).
//!
//! Lowering adds calls: a `for` steps its iterator, a literal builds the fields it leaves out, a
//! `.clone()` copies the elements of an array one by one. An analysis that follows only `Call`
//! nodes misses them, and each that missed one was unsound there, so they are listed here once,
//! for [`crate::rc_writes`], which asks what they write through an `Rc`, and [`crate::no_heap`],
//! which asks what they allocate. The other list is [`crate::drop_points`]: where values die, and
//! so which `drop`s run.
//!
//! - A `for` over an `Iterate`: [`loop_methods`]. A container's `iter()` is a call the checker
//!   writes in the tree.
//! - A default: `let x: T`, a field a literal leaves out, a field a constructor does, what
//!   `resize` puts in new places: [`Defaults`].
//! - A `.clone()`: `Body::is_clone`, on whatever the type holds that has one of its own.
//!
//! An operator on a type with its own is a call in the tree, and arrays, tuples and optionals have
//! no comparison (spec §11.2), so there is none to list.

use dz_check::{ItemSig, TypeTable};
use dz_hir::ty::Ty;
use dz_hir::{self as hir, Body, BodyOwner, ExprId, Hir, StmtId};
use dz_resolve::{Resolution, SymbolId};

use crate::opening::SeenDefaults;

/// The methods a `for` calls on what it walks, and that value's type, where it is an iterator
/// (spec §10.4); a `parallel for` splits it first (§22.3).
pub fn loop_methods(body: &Body, s: StmtId) -> Option<(&Ty, &'static [&'static str])> {
    let hir::StmtKind::For { subject, parallel, .. } = &body.stmt(s).kind else { return None };
    let ty = body.ty(*subject).peeled_refs();
    let named = matches!(ty, Ty::Named { .. } | Ty::Param(_) | Ty::Assoc(_));
    named.then_some((
        ty,
        if *parallel {
            &["valid", "get", "advance", "passes", "part"]
        } else {
            &["valid", "get", "advance"]
        },
    ))
}

/// What building a type at its default runs (spec §6.2): its constructor that takes no
/// arguments, or each field's default, and for a type parameter, whatever its type says.
#[derive(Default)]
pub struct Built {
    pub bodies: Vec<BodyOwner>,
    /// The arguments of the type each of `bodies` is of, in its order.
    pub args: Vec<Vec<Ty>>,
    pub params: Vec<u32>,
    /// The structs and unions built, the program's own.
    pub types: Vec<Ty>,
}

impl Built {
    fn run(&mut self, owner: BodyOwner, args: Vec<Ty>) {
        self.bodies.push(owner);
        self.args.push(args);
    }
}

/// Answers what a default runs. `has` says whether a body is there: a field's default has one
/// where it is written.
pub struct Defaults<'a> {
    pub table: &'a TypeTable,
    pub res: &'a Resolution,
    pub has: &'a dyn Fn(&BodyOwner) -> bool,
}

impl Defaults<'_> {
    /// What building a `ty` at its default runs, as the backend builds it.
    pub fn built(&self, ty: &Ty, out: &mut Built, depth: usize) {
        // A type cannot hold itself inline; the bound only keeps a mistake from looping.
        if depth > 32 {
            return;
        }
        match ty {
            Ty::Param(p) => out.params.push(p.id),
            Ty::Array { elem, .. } => self.built(elem, out, depth + 1),
            Ty::Tuple(parts) => parts.iter().for_each(|p| self.built(p, out, depth + 1)),
            Ty::Named { sym, args } => match self.table.get(*sym) {
                Some(ItemSig::Struct(s)) => {
                    let symbol = self.res.symbol(*sym);
                    let std = symbol.module == self.res.prelude;
                    if std && matches!(&*symbol.name, "Box" | "Rc" | "Weak") {
                        return;
                    }
                    out.types.push(ty.clone());
                    if let Some(index) = s.ctors.iter().position(|c| c.required() == 0) {
                        // `std`'s containers start empty, with no memory (`made_empty`).
                        if std {
                            return;
                        }
                        out.run(BodyOwner::Ctor { owner: *sym, index }, args.clone());
                        return;
                    }
                    for index in 0..s.fields.len() {
                        self.field(*sym, args, index, out, depth + 1);
                    }
                }
                Some(ItemSig::Union { variants, .. }) => {
                    let Some(v) = variants.first() else { return };
                    out.types.push(ty.clone());
                    if let Some(c) = v.carries {
                        self.built(&Ty::plain(c), out, depth + 1);
                    }
                    for index in 0..v.fields.len() {
                        self.payload(*sym, args, 0, index, out, depth + 1);
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// The same for field `index` of a literal of `sym` that leaves it out. Whether it is
    /// built where the literal is placed: not one with no default of its own, which the backend
    /// builds by its type.
    pub fn field(
        &self,
        sym: SymbolId,
        args: &[Ty],
        index: usize,
        out: &mut Built,
        depth: usize,
    ) -> bool {
        let Some(s) = self.table.struct_sig(sym) else { return false };
        let Some(f) = s.fields.get(index) else { return false };
        let from = f.declared_in.unwrap_or(sym);
        let owner = BodyOwner::FieldDefault { owner: from, index };
        if (self.has)(&owner) {
            out.run(owner, self.table.args_as(sym, args, from));
            return true;
        }
        if let Some(t) = self.table.field_types(sym, args, &s.fields).get(index) {
            self.built(t, out, depth);
        }
        false
    }

    /// The same for a payload field a variant's literal leaves out.
    pub fn payload(
        &self,
        sym: SymbolId,
        args: &[Ty],
        variant: usize,
        index: usize,
        out: &mut Built,
        depth: usize,
    ) -> bool {
        let owner = BodyOwner::PayloadDefault { owner: sym, variant, index };
        if (self.has)(&owner) {
            out.run(owner, args.to_vec());
            return true;
        }
        let Some(ItemSig::Union { variants, .. }) = self.table.get(sym) else { return false };
        let Some(v) = variants.get(variant) else { return false };
        if let Some(t) = self.table.payload_types(sym, args, v).get(index) {
            self.built(t, out, depth);
        }
        false
    }

    /// Everything the expression `e` builds at its default itself, what it calls aside.
    pub fn at_expr(&self, body: &Body, e: ExprId, out: &mut Built) {
        if let Some(t) = default_of(body, e) {
            self.built(t, out, 0);
        }
        let node = body.expr(e);
        let Ty::Named { sym, args } = node.ty.peeled() else { return };
        let left_out = |given: &[Option<ExprId>]| -> Vec<usize> {
            given.iter().enumerate().filter(|(_, g)| g.is_none()).map(|(i, _)| i).collect()
        };
        match &node.kind {
            hir::ExprKind::StructLit { fields, .. } => {
                for index in left_out(fields) {
                    self.field(*sym, args, index, out, 0);
                }
            }
            hir::ExprKind::UnionVariant { payload, index: v, whole: false, .. } => {
                for index in left_out(payload) {
                    self.payload(*sym, args, *v, index, out, 0);
                }
            }
            _ => {}
        }
    }

    /// What the statement `s` does: `let x: T`.
    pub fn at_stmt(&self, body: &Body, s: StmtId, out: &mut Built) {
        if let hir::StmtKind::Let { local: Some(l), init: None } = &body.stmt(s).kind {
            self.built(&body.local(*l).ty, out, 0);
        }
    }

    /// What a constructor runs before its own statements: the default of each field.
    pub fn at_ctor(&self, owner: SymbolId, out: &mut Built) {
        let args: Vec<Ty> =
            self.table.type_params(owner).iter().map(|g| Ty::Param(g.param.clone())).collect();
        self.at_ctor_of(owner, &args, out);
    }

    /// The same for the type at `args`.
    pub fn at_ctor_of(&self, owner: SymbolId, args: &[Ty], out: &mut Built) {
        let Some(s) = self.table.struct_sig(owner) else { return };
        for index in 0..s.fields.len() {
            self.field(owner, args, index, out, 0);
        }
    }

    /// What the constructor `body` runs of its fields' defaults: not those its opening statements
    /// build, nor those its base's constructor does (spec §6.2, §7.3).
    pub fn left_by_ctor(
        &self,
        hir: &Hir,
        body: &Body,
        owner: SymbolId,
        args: &[Ty],
        out: &mut Built,
    ) {
        let Some(s) = self.table.struct_sig(owner) else { return };
        let first = if body.base_init.is_some() { s.inherited } else { 0 };
        let opening =
            SeenDefaults { table: self.table, res: self.res, hir }.opening(body, owner, args);
        for index in (first..s.fields.len()).filter(|i| opening.iter().all(|o| o.0 != *i)) {
            self.field(owner, args, index, out, 0);
        }
    }
}

/// The type an expression is built at its default as: `let x: T`, and what a container
/// constructs in memory of its own.
pub fn default_of(body: &Body, e: ExprId) -> Option<&Ty> {
    let node = body.expr(e);
    match &node.kind {
        hir::ExprKind::Defaults => Some(&node.ty),
        hir::ExprKind::Builtin { name, args } if name == "construct" && args.len() == 1 => {
            Some(body.ty(args[0]))
        }
        _ => None,
    }
}
