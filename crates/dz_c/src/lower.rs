//! A body lowered to [`ir`](crate::ir) (T-0338).
//!
//! **Values and places.** An expression of a reference type, `&T` or `&mut T`, lowers to a
//! pointer: the HIR already says where a reference is made (`Ref`) and where one is read
//! through (`Deref`), and a field of a reference is reached with `->`.
//!
//! **Lifting.** Anything that is an expression in Dazzle but a statement in C — a block, an
//! `if` used as a value, a move, a call whose receiver must be in a local — writes its work
//! as statements before the statement being built and leaves a named local as its value.
//! When a later operand lifts work, the earlier ones are put in locals first, so the order
//! the program was written in is kept.
//!
//! **Drops.** Each block is a scope with the locals it must drop. Its end drops them in
//! reverse; `return` drops every scope, `break` and `continue` those inside the loop. A
//! moved-from value is reset to zero, which every drop treats as empty, so a drop runs
//! whatever happened before it and no flags are needed.

use std::collections::HashMap;

use dz_check::ItemSig;
use dz_hir::ty::{FloatTy, IntTy, Ty};
use dz_hir::{
    self as hir, AssignOp, BinaryOp, BlockId, Body, BodyOwner, ExprId, ExprKind, LocalId, StmtId,
    StmtKind, UnaryOp,
};
use dz_resolve::{SymbolId, SymbolKind};

use crate::ir::{print_block, Expr, Stmt};
use crate::types::{field_name, int_name, sanitize, unsigned_of};
use crate::Gen;

pub struct Lowered {
    pub proto: String,
    pub def: String,
}

/// The element a `for` pass reaches: `item` of type `ty`, which the pass `owned` when it is
/// a value `get` handed out or an element a consuming loop takes, and `moved` when taking it
/// leaves its place empty.
struct Pass {
    item: Expr,
    ty: Ty,
    owned: bool,
    moved: bool,
}

/// Where a value goes: nowhere, into a named local, or out of the function.
#[derive(Clone)]
enum Dest {
    None,
    /// A local of the given type.
    Var(String, Ty),
    Return,
}

struct Scope {
    /// What the scope drops when it ends, in the order declared: each a pointer to the
    /// value and its drop function.
    drops: Vec<(Expr, String)>,
    /// A loop's id, for `break` and `continue` (`LoopLabel::id`), and its labels if a jump
    /// from further in has needed them.
    lp: Option<LoopInfo>,
}

struct LoopInfo {
    id: Option<u32>,
    brk: String,
    cont: String,
    brk_used: bool,
    cont_used: bool,
    /// `stmt_drops` below this belong to statements around the loop, which a `break` or
    /// `continue` does not leave.
    temps: usize,
    /// How many C `switch`es were open around the loop: a `break` inside one more than that
    /// would leave the `switch`, so it is a `goto`.
    switches: usize,
}

struct Lower<'g, 'a> {
    g: &'g mut Gen<'a>,
    body: &'g Body,
    names: Vec<String>,
    out: Vec<Vec<Stmt>>,
    scopes: Vec<Scope>,
    /// Temporaries made in the statement being lowered that must be dropped when it ends.
    stmt_drops: Vec<(Expr, String)>,
    /// `stmt_drops` below this belong to the statement around the branch being lowered
    /// (`f(make(), if c { a } else { b })`): the branch's own statements leave them be.
    stmt_mark: usize,
    /// The span of the call being lowered, which a `#location` default names.
    call_span: Option<dz_span::Span>,
    temp: usize,
    /// The C return type of the function, a result struct for a `!->` one.
    ret_c: String,
    /// A method's `self`, which is a pointer to the object (`self_behind_pointer`).
    self_ptr: Option<LocalId>,
    last_line: u32,
    file_name: String,
    /// A loop's labels, carried out of the closure that lowered its body.
    out_loop_labels: Option<LoopInfo>,
    /// A constructor's value, the object it built, which every `return` in it returns.
    ctor_ret: Option<Expr>,
    /// The `if let` being lowered already has the scope its handle's guard lives in.
    in_guard_scope: bool,
    /// The defaults of the call whose arguments are being lowered, for an argument it left
    /// out before one passed by name: the callee's body, the trait's, and the name each
    /// default's function takes.
    call_defaults: Option<CallDefaults>,
    /// Each `defer`'s statement, lowered; a scope's entry `DEFER` and its index runs it.
    defers: Vec<Vec<Stmt>>,
    /// The C `switch`es open around what is being lowered.
    c_switches: usize,
}

/// The mark of a scope entry that is a `defer`, not a drop: no C function begins so.
const DEFER: &str = "\u{1}defer";

#[derive(Clone)]
struct CallDefaults {
    callee: Option<(Body, String)>,
    from_trait: Option<(Body, String)>,
}

pub fn lower(g: &mut Gen<'_>, body: &Body, name: &str) -> Lowered {
    let names = local_names(body);
    let file_name = g
        .map
        .try_get(body.file)
        .map(|f| f.path().display().to_string().replace('\\', "/"))
        .unwrap_or_default();
    let mut l = Lower {
        g,
        body,
        names,
        out: vec![Vec::new()],
        scopes: Vec::new(),
        stmt_drops: Vec::new(),
        stmt_mark: 0,
        call_span: None,
        temp: 0,
        ret_c: String::new(),
        last_line: 0,
        file_name,
        out_loop_labels: None,
        ctor_ret: None,
        in_guard_scope: false,
        call_defaults: None,
        defers: Vec::new(),
        c_switches: 0,
        self_ptr: None,
    };
    l.function(name)
}

/// One C name per local: its own name, made unique within the body.
fn local_names(body: &Body) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    body.locals
        .iter()
        .map(|local| {
            let base = sanitize(&local.name);
            let n = seen.entry(base.clone()).or_insert(0);
            *n += 1;
            if *n == 1 && base != "self" {
                base
            } else if base == "self" && *n == 1 {
                "self".to_owned()
            } else {
                format!("{base}_{}", *n - 1)
            }
        })
        .collect()
}

impl<'g, 'a> Lower<'g, 'a> {
    // --- output --------------------------------------------------------------------------

    fn push(&mut self, s: Stmt) {
        self.out.last_mut().expect("an open statement list").push(s);
    }

    fn fresh(&mut self, prefix: &str) -> String {
        self.temp += 1;
        format!("{prefix}_{}", self.temp)
    }

    /// Lowers `f`'s statements into a list of their own.
    fn nested(&mut self, f: impl FnOnce(&mut Self)) -> Vec<Stmt> {
        self.out.push(Vec::new());
        let mark = std::mem::replace(&mut self.stmt_mark, self.stmt_drops.len());
        f(self);
        self.flush_stmt_drops();
        self.stmt_mark = mark;
        self.out.pop().expect("the list just pushed")
    }

    /// `T name = value;`, returning the name.
    fn temp_of(&mut self, ty: &Ty, value: Expr) -> Expr {
        let c = self.g.c_ty(ty);
        let name = self.fresh("t");
        self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(value) });
        Expr::raw(name)
    }

    fn line_of(&mut self, span: dz_span::Span) {
        if !self.g.line_directives || self.file_name.is_empty() {
            return;
        }
        let Some(f) = self.g.map.try_get(self.body.file) else { return };
        let line = f.location(span.start as usize).line;
        if line != self.last_line {
            self.last_line = line;
            let file = self.file_name.clone();
            self.push(Stmt::Line(line, file));
        }
    }

    fn ty(&self, e: ExprId) -> &'g Ty {
        &self.body.expr(e).ty
    }

    fn unsupported(&mut self, what: impl Into<String>) -> Expr {
        self.g.unsupported(what.into());
        Expr::raw("0")
    }

    // --- the function ----------------------------------------------------------------------

    fn function(&mut self, name: &str) -> Lowered {
        let body = self.body;
        // A default, a constant or a static is a body whose value is its root (spec §7.1, §4.3).
        let value_body = matches!(
            body.owner,
            BodyOwner::FieldDefault { .. }
                | BodyOwner::PayloadDefault { .. }
                | BodyOwner::Const(_)
                | BodyOwner::Static(_)
                | BodyOwner::AssocConst { .. }
        ) || self.g.value_fns.contains(name);
        // A constructor returns the value it built (spec §7.2).
        let ctor_value = match body.owner {
            BodyOwner::Ctor { .. } => body
                .params
                .iter()
                .map(|p| body.local(*p))
                .find(|l| l.name == "self")
                .map(|l| l.ty.peeled_refs().clone()),
            _ => None,
        };
        let ret = if value_body {
            body_value_ty(body)
        } else {
            let ret = ctor_value.unwrap_or_else(|| body.ret.clone());
            if body.fallible {
                Ty::Fallible(ret.into())
            } else {
                ret
            }
        };
        self.ret_c = self.g.c_ty(&ret);
        let mut params = Vec::new();
        self.scopes.push(Scope { drops: Vec::new(), lp: None });
        let is_ctor = matches!(body.owner, BodyOwner::Ctor { .. });
        let self_behind = self_behind_pointer(body);
        for &p in &body.params {
            let local = body.local(p);
            if is_ctor && local.name == "self" {
                continue;
            }
            if self_behind && Some(&p) == body.params.first() && !matches!(local.ty, Ty::Ref { .. })
            {
                // A destructor's or copy constructor's `self` is the object in place: a
                // pointer here, read as `*self`, and never dropped by the body.
                let c = self.g.c_ty(&local.ty);
                params.push(format!("{c}* self"));
                self.names[p.index()] = "self".to_owned();
                self.self_ptr = Some(p);
                continue;
            }
            let c = self.g.c_ty(&local.ty);
            params.push(format!("{c} {}", self.names[p.index()]));
            // A parameter taken by value is the callee's to drop (spec §6.5).
            if let Some(glue) = self.g.drop_glue(&local.ty) {
                let n = self.names[p.index()].clone();
                self.scopes.last_mut().unwrap().drops.push((Expr::raw(n).addr(), glue));
            }
        }
        let params = if params.is_empty() { "void".to_owned() } else { params.join(", ") };
        let proto = format!("{} {name}({params})", self.ret_c);

        // A constructor builds `self` at its type's default and returns it (spec §7.2).
        let ctor_self = if is_ctor {
            body.params.iter().copied().find(|p| body.local(*p).name == "self")
        } else {
            None
        };
        if let Some(s) = ctor_self {
            let local = body.local(s);
            let (value_ty, by_ref) = match &local.ty {
                Ty::Ref { inner, .. } => ((**inner).clone(), true),
                t => (t.clone(), false),
            };
            let c = self.g.c_ty(&value_ty);
            let init = self.g.default_value(&value_ty);
            if by_ref {
                self.push(Stmt::Decl {
                    ty: c.clone(),
                    name: "self_value".into(),
                    init: Some(init),
                });
                let ptr = self.g.c_ty(&local.ty);
                self.push(Stmt::Decl {
                    ty: ptr,
                    name: self.names[s.index()].clone(),
                    init: Some(Expr::raw("&self_value")),
                });
            } else {
                self.push(Stmt::Decl {
                    ty: c,
                    name: self.names[s.index()].clone(),
                    init: Some(init),
                });
            }
        }

        // `: Base(args)` runs before the body: the base's constructor builds a value whose
        // fields become the inherited ones, in place of their defaults (spec §7.3).
        if let (Some(s), Some(init)) = (ctor_self, body.base_init) {
            let target = if matches!(body.local(s).ty, Ty::Ref { .. }) {
                Expr::raw("self_value")
            } else {
                Expr::raw(self.names[s.index()].clone())
            };
            let bt = self.ty(init).clone();
            let v = self.expr(init);
            let t = self.temp_of(&bt, v);
            if let Ty::Named { sym: bsym, args: bargs } = bt.peeled().clone() {
                if let Some(bsig) = self.g.table.struct_sig(bsym).cloned() {
                    let tys = self.g.table.field_types(bsym, &bargs, &bsig.fields);
                    for (f, ft) in bsig.fields.iter().zip(&tys) {
                        let place = target.clone().field(field_name(&f.name));
                        if let Some(glue) = self.g.drop_glue(ft) {
                            self.push(Stmt::Expr(Expr::call(glue, vec![place.clone().addr()])));
                        }
                        let value = t.clone().field(field_name(&f.name));
                        self.push(Stmt::Assign { place, op: "=", value });
                    }
                }
            }
            self.flush_stmt_drops();
        }

        let root = body.root;
        if let Some(s) = ctor_self {
            let by_ref = matches!(body.local(s).ty, Ty::Ref { .. });
            let v = if by_ref {
                Expr::raw("self_value")
            } else {
                Expr::raw(self.names[s.index()].clone())
            };
            self.ctor_ret = Some(v);
            self.block_stmts(root, Dest::None);
            // What the body declared, and the parameters it took by value, are dropped
            // before the object is handed back, as at any `return` (spec §6.6).
            let diverged = self.out.last().and_then(|o| o.last()).is_some_and(|s| {
                matches!(s, Stmt::Return(_) | Stmt::Break | Stmt::Continue | Stmt::Goto(_))
            });
            if !diverged {
                self.finish_return();
            }
        } else if matches!(body.ret, Ty::Void) && !body.fallible && !value_body {
            self.block_stmts(root, Dest::None);
            self.drop_scopes_from(0);
        } else {
            self.block_stmts(root, Dest::Return);
        }
        self.scopes.pop();

        let stmts = self.out.pop().unwrap_or_default();
        let mut def = format!("{proto} {{\n");
        print_block(&stmts, 1, &mut def);
        def.push_str("}\n");
        Lowered { proto, def }
    }

    // --- blocks and statements -------------------------------------------------------------

    /// The statements of block `id` in a scope of their own, its value going to `dest`.
    fn block_into(&mut self, id: BlockId, dest: Dest) {
        let stmts = self.nested(|l| {
            l.scopes.push(Scope { drops: Vec::new(), lp: None });
            l.block_stmts(id, dest);
            l.end_scope();
        });
        self.push(Stmt::Block(stmts));
    }

    /// Ends the innermost scope, dropping what it holds unless its end is unreachable.
    fn end_scope(&mut self) {
        let scope = self.scopes.pop().expect("a scope to end");
        let diverged = self.out.last().and_then(|o| o.last()).is_some_and(|s| {
            matches!(s, Stmt::Return(_) | Stmt::Break | Stmt::Continue | Stmt::Goto(_))
        });
        if !diverged {
            for (place, glue) in scope.drops.iter().rev() {
                let s = self.drop_stmt(place, glue);
                self.push(s);
            }
        }
    }

    /// What dropping one entry of a scope runs: its drop function on its place, or, for a
    /// `defer`, the deferred statement (spec §10.5).
    fn drop_stmt(&self, place: &Expr, glue: &str) -> Stmt {
        match glue.strip_prefix(DEFER) {
            Some(k) => Stmt::Block(self.defers[k.parse::<usize>().unwrap_or(0)].clone()),
            None => Stmt::Expr(Expr::call(glue.to_owned(), vec![place.clone()])),
        }
    }

    /// Drops every scope from `depth` out, innermost first, without ending them: what a
    /// `return`, `break` or `continue` runs before it jumps.
    fn drop_scopes_from(&mut self, depth: usize) {
        let mut calls = Vec::new();
        for scope in self.scopes[depth..].iter().rev() {
            for (place, glue) in scope.drops.iter().rev() {
                calls.push(self.drop_stmt(place, glue));
            }
        }
        for c in calls {
            self.push(c);
        }
    }

    /// The statements of block `id` in the current scope; a final expression's value goes
    /// to `dest`.
    fn block_stmts(&mut self, id: BlockId, dest: Dest) {
        let block = self.body.block(id);
        let n = block.stmts.len();
        for (i, &s) in block.stmts.iter().enumerate() {
            let last = i + 1 == n;
            if last && !matches!(dest, Dest::None) {
                if let StmtKind::Expr(e) = &self.body.stmt(s).kind {
                    if !matches!(self.ty(*e), Ty::Never) {
                        let void = matches!(self.ty(*e), Ty::Void);
                        self.line_of(self.body.stmt(s).span);
                        self.value_into(*e, dest.clone());
                        self.flush_stmt_drops();
                        // A `void` body's last expression that does not return itself, as
                        // `f() or return` does not when `f` succeeds: the body ends here.
                        if void && matches!(dest, Dest::Return) && !self.ends_in_jump() {
                            self.finish_return();
                        }
                        return;
                    }
                }
            }
            self.stmt(s);
        }
        // A function whose body ends without a value: only reachable if it never returns.
        if matches!(dest, Dest::Return)
            && !self.ends_in_jump()
            && self.body.fallible
            && matches!(self.body.ret, Ty::Void)
        {
            self.drop_scopes_from(0);
            let ok = Expr::Compound(self.ret_c.clone(), vec![Expr::raw(".ok = true")]);
            self.push(Stmt::Return(Some(ok)));
        } else if matches!(dest, Dest::Return)
            && !self.ends_in_jump()
            && !matches!(self.body.ret, Ty::Void)
        {
            // The checker proved every path returns (spec §6.8), as a `switch` whose every
            // arm does; C cannot see it.
            self.push(Stmt::Expr(Expr::call("dz_unreachable", vec![])));
        }
    }

    fn ends_in_jump(&self) -> bool {
        self.out.last().and_then(|o| o.last()).is_some_and(|s| {
            matches!(s, Stmt::Return(_) | Stmt::Break | Stmt::Continue | Stmt::Goto(_))
        })
    }

    /// Drops the temporaries the statement just lowered made.
    fn flush_stmt_drops(&mut self) {
        let drops = self.stmt_drops.split_off(self.stmt_mark.min(self.stmt_drops.len()));
        if self.ends_in_jump() {
            return;
        }
        for (place, glue) in drops.into_iter().rev() {
            self.push(Stmt::Expr(Expr::call(glue, vec![place])));
        }
    }

    fn stmt(&mut self, id: StmtId) {
        let s = self.body.stmt(id);
        self.line_of(s.span);
        match &s.kind {
            StmtKind::Let { local, init } => self.let_stmt(*local, *init),
            StmtKind::LetTuple { locals, init } => {
                let ty = self.ty(*init).clone();
                let v = self.expr(*init);
                let t = self.temp_of(&ty, v);
                // `let (a, b) = list[i]` destructures through the reference `index` gives.
                let through = matches!(ty, Ty::Ref { .. } | Ty::Ptr { .. });
                let parts = match ty.peeled_refs() {
                    Ty::Tuple(ts) => ts.clone(),
                    _ => Vec::new(),
                };
                for (i, l) in locals.iter().enumerate() {
                    let Some(l) = l else { continue };
                    let lt = self.body.local(*l).ty.clone();
                    let c = self.g.c_ty(&lt);
                    let name = self.names[l.index()].clone();
                    let part = if through {
                        t.clone().arrow(format!("v{i}"))
                    } else {
                        t.clone().field(format!("v{i}"))
                    };
                    // A part bound by reference where the tuple holds it by value.
                    let by_ref = matches!(lt, Ty::Ref { .. })
                        && !matches!(parts.get(i), Some(Ty::Ref { .. }))
                        && !is_view(&lt)
                        && self.g.trait_object(&lt).is_none();
                    let init = if by_ref { part.addr() } else { part };
                    self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(init) });
                    if let Some(glue) = self.g.drop_glue(&lt) {
                        self.scopes.last_mut().unwrap().drops.push((Expr::raw(name).addr(), glue));
                    }
                }
            }
            StmtKind::Assign { target, op, value, bind } => {
                self.assign(*target, *op, *value, *bind)
            }
            StmtKind::Expr(e) => self.expr_stmt(*e),
            StmtKind::While { cond, body, label, .. } => {
                let id = label.as_ref().map(|l| l.id);
                let info = self.new_loop(id);
                let cond = *cond;
                let body = *body;
                let stmts = self.nested(|l| {
                    l.scopes.push(Scope { drops: Vec::new(), lp: Some(info) });
                    let c = l.expr(cond);
                    // The condition's value is kept before its temporaries are dropped:
                    // `while item.label().len() > n` reads the `String` it then drops.
                    let c = if l.stmt_drops.len() > l.stmt_mark && !c.is_simple() {
                        l.temp_of(&Ty::Bool, c)
                    } else {
                        c
                    };
                    l.flush_stmt_drops();
                    l.push(Stmt::If {
                        cond: Expr::Unary("!", Box::new(c)),
                        then: vec![Stmt::Break],
                        els: Vec::new(),
                    });
                    l.block_into(body, Dest::None);
                    let scope = l.scopes.pop().unwrap();
                    l.out_loop_labels = Some(scope.lp.unwrap());
                });
                let info = self.out_loop_labels.take().unwrap();
                self.push(Stmt::Loop {
                    body: stmts,
                    brk: info.brk_used.then_some(info.brk),
                    cont: info.cont_used.then_some(info.cont),
                });
            }
            StmtKind::For { bindings, subject, body, shape, label, .. } => {
                // `parallel for` runs its passes in order on one thread here: each pass
                // writes only its own element (spec §22.3), so the result is the same.
                // Threads come when a program on the way to the measurement needs them.
                // The loop sits in a scope of its own, which drops the temporaries its subject
                // made once the loop is over (`for x in make_list()`).
                self.scopes.push(Scope { drops: Vec::new(), lp: None });
                self.for_loop(bindings, *subject, *body, *shape, label.as_ref().map(|l| l.id));
                self.end_scope();
            }
            // `defer s` runs `s` where the scope ends, however it ends, in reverse order with
            // the scope's drops (spec §10.5): lowered once, emitted at every exit.
            StmtKind::Defer(inner) => {
                let inner = *inner;
                let stmts = self.nested(|l| {
                    l.scopes.push(Scope { drops: Vec::new(), lp: None });
                    l.stmt(inner);
                    l.end_scope();
                });
                let k = self.defers.len();
                self.defers.push(stmts);
                self.scopes.last_mut().unwrap().drops.push((Expr::raw("0"), format!("{DEFER}{k}")));
            }
            StmtKind::Parallel { .. } => {
                self.unsupported("`parallel { … }`");
            }
            StmtKind::Item(_) | StmtKind::Error => {}
        }
        self.flush_stmt_drops();
    }

    fn new_loop(&mut self, id: Option<u32>) -> LoopInfo {
        let n = self.fresh("loop");
        LoopInfo {
            id,
            brk: format!("{n}_break"),
            cont: format!("{n}_continue"),
            brk_used: false,
            cont_used: false,
            temps: self.stmt_mark,
            switches: self.c_switches,
        }
    }

    fn let_stmt(&mut self, local: Option<LocalId>, init: Option<ExprId>) {
        let Some(l) = local else {
            if let Some(e) = init {
                self.expr_stmt(e);
            }
            return;
        };
        let lt = self.body.local(l).ty.clone();
        let c = self.g.c_ty(&lt);
        let name = self.names[l.index()].clone();
        match init {
            Some(e) => {
                if self.is_control(e) {
                    self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
                    self.value_into(e, Dest::Var(name.clone(), lt.clone()));
                } else {
                    let v = self.expr(e);
                    let et = self.ty(e).clone();
                    let v = self.coerce(v, &et, &lt);
                    self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(v) });
                }
            }
            // `let x: T` runs the constructor with no arguments, when `T` has one
            // (spec §7.2).
            None => {
                let v = match self.no_argument_ctor(&lt) {
                    Some(f) => Expr::call(f, vec![]),
                    None => self.g.default_value(&lt),
                };
                self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(v) });
            }
        }
        if let Some(glue) = self.g.drop_glue(&lt) {
            self.scopes.last_mut().unwrap().drops.push((Expr::raw(name).addr(), glue));
        }
    }

    /// Is `e` control flow, which writes its value into a destination rather than being one?
    fn is_control(&self, e: ExprId) -> bool {
        matches!(
            self.body.expr(e).kind,
            ExprKind::Block(_)
                | ExprKind::If { .. }
                | ExprKind::IfLet { .. }
                | ExprKind::Switch { .. }
                | ExprKind::Or { .. }
                | ExprKind::Formatted { .. }
        )
    }

    fn expr_stmt(&mut self, e: ExprId) {
        if self.is_control(e) {
            self.value_into(e, Dest::None);
            return;
        }
        let ty = self.ty(e).clone();
        let v = self.expr(e);
        if matches!(ty, Ty::Never) || self.ends_in_jump() {
            if !matches!(v, Expr::Raw(ref s) if s == "0") {
                self.push(Stmt::Expr(v));
            }
            return;
        }
        match self.g.drop_glue(&ty) {
            // A value nobody keeps is dropped at once.
            Some(glue) => {
                let t = self.temp_of(&ty, v);
                self.push(Stmt::Expr(Expr::call(glue, vec![t.addr()])));
            }
            None => {
                if !v.is_simple() {
                    let v = if matches!(ty, Ty::Void) { v } else { Expr::cast("void", v) };
                    self.push(Stmt::Expr(v));
                }
            }
        }
    }

    fn assign(&mut self, target: ExprId, op: AssignOp, value: ExprId, bind: bool) {
        let target_ty = self.ty(target).clone();
        // Assigning to a `&mut T` writes what it refers to, unless a view struct's constructor
        // is binding its reference field (spec §5.2, §6.7).
        let through = matches!(target_ty, Ty::Ref { .. })
            && !matches!(self.ty(value), Ty::Ref { .. })
            && !bind;
        let ty = if through { target_ty.peeled_refs().clone() } else { target_ty };
        let v = if self.is_control(value) {
            let c = self.g.c_ty(self.ty(value));
            let name = self.fresh("t");
            self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
            let vt = self.ty(value).clone();
            self.value_into(value, Dest::Var(name.clone(), vt));
            Expr::raw(name)
        } else {
            self.expr(value)
        };
        // The value is evaluated before the place it goes to, for `+=` as for `=`.
        let v = if !v.is_simple() {
            let vt = self.ty(value).clone();
            self.temp_of(&vt, v)
        } else {
            v
        };
        let vt = self.ty(value).clone();
        let v = if op == AssignOp::Assign { self.coerce(v, &vt, &ty) } else { v };
        let place = self.place(target);
        let place = if through { place.deref() } else { place };
        match op {
            AssignOp::Assign => {
                // The old value is dropped before the new one takes its place (spec §6.6).
                if let Some(glue) = self.g.drop_glue(&ty) {
                    let p = if place.is_simple() {
                        place.clone()
                    } else {
                        self.pointer_temp(&ty, place.clone()).deref()
                    };
                    self.push(Stmt::Expr(Expr::call(glue, vec![p.clone().addr()])));
                    self.push(Stmt::Assign { place: p, op: "=", value: v });
                } else {
                    self.push(Stmt::Assign { place, op: "=", value: v });
                }
            }
            _ => {
                let bop = match op {
                    AssignOp::Add => BinaryOp::Add,
                    AssignOp::Sub => BinaryOp::Sub,
                    AssignOp::Mul => BinaryOp::Mul,
                    AssignOp::Div => BinaryOp::Div,
                    AssignOp::Rem => BinaryOp::Rem,
                    AssignOp::Assign => unreachable!(),
                };
                let p =
                    if place.is_simple() { place } else { self.pointer_temp(&ty, place).deref() };
                let value = self.arith(bop, &ty, p.clone(), v);
                self.push(Stmt::Assign { place: p, op: "=", value });
            }
        }
    }

    /// The C function of `t`'s constructor that takes no arguments, if it declares one.
    fn no_argument_ctor(&mut self, t: &Ty) -> Option<String> {
        let Ty::Named { sym, args } = t else { return None };
        let index =
            self.g.table.struct_sig(*sym)?.ctors.iter().position(|c| c.params.is_empty())?;
        let member = BodyOwner::Ctor { owner: *sym, index };
        self.g.member_name(*sym, args, &member, &format!("new{index}"))
    }

    fn pointer_temp(&mut self, ty: &Ty, place: Expr) -> Expr {
        let c = self.g.c_ty(ty);
        let name = self.fresh("p");
        self.push(Stmt::Decl { ty: format!("{c}*"), name: name.clone(), init: Some(place.addr()) });
        Expr::raw(name)
    }

    fn for_loop(
        &mut self,
        bindings: &[Option<LocalId>],
        subject: ExprId,
        body: BlockId,
        shape: hir::ForShape,
        id: Option<u32>,
    ) {
        let subject_ty = self.ty(subject).clone();
        let info = self.new_loop(id);

        // `for i in a..b` counts, with nothing built.
        if let (Ty::Range(elem), ExprKind::Range { start, end, inclusive }, hir::ForShape::Single) =
            (subject_ty.peeled_refs(), &self.body.expr(subject).kind, shape)
        {
            let elem = (**elem).clone();
            let (start, end, inclusive) = (*start, *end, *inclusive);
            let c = self.g.c_ty(&elem);
            let start = match start {
                Some(s) => self.expr(s),
                None => Expr::raw("0"),
            };
            let start = self.temp_of(&elem, start);
            let end = match end {
                Some(e) => self.expr(e),
                None => {
                    self.unsupported("a `for` over a range with no end");
                    return;
                }
            };
            let end = self.temp_of(&elem, end);
            let var = match bindings.first().copied().flatten() {
                Some(l) => self.names[l.index()].clone(),
                None => self.fresh("i"),
            };
            self.keep_subject_temps();
            let stmts = self.nested(|l| {
                l.scopes.push(Scope { drops: Vec::new(), lp: Some(info) });
                l.block_into(body, Dest::None);
                let scope = l.scopes.pop().unwrap();
                l.out_loop_labels = Some(scope.lp.unwrap());
            });
            let info = self.out_loop_labels.take().unwrap();
            let cmp = if inclusive { "<=" } else { "<" };
            self.push(Stmt::For {
                init: Box::new(Stmt::Decl { ty: c, name: var.clone(), init: Some(start) }),
                cond: Expr::binary(cmp, Expr::raw(var.clone()), end),
                step: Expr::raw(format!("{var}++")),
                body: stmts,
                brk: info.brk_used.then_some(info.brk),
                cont: info.cont_used.then_some(info.cont),
            });
            return;
        }

        // Anything else is a loop head and the element each pass reaches; the bindings then
        // take it as the shape says (spec §10.4).
        let consuming = shape == hir::ForShape::Consuming;
        let (init, cond, step, pass) = match subject_ty.peeled_refs() {
            Ty::Range(elem) => {
                // A range held in a variable, or counted with `indexed()`: the value is held
                // once and its end read on every pass, as written.
                let elem = (**elem).clone();
                let c = self.g.c_ty(&elem);
                let v = self.expr(subject);
                let v = if matches!(subject_ty, Ty::Ref { .. }) { v.deref() } else { v };
                let r = if v.is_simple() { v } else { self.temp_of(subject_ty.peeled_refs(), v) };
                let r = r.text();
                let n = self.fresh("n");
                let pass =
                    Pass { item: Expr::raw(n.clone()), ty: elem, owned: false, moved: false };
                (
                    Stmt::Decl {
                        ty: c,
                        name: n.clone(),
                        init: Some(Expr::raw(format!("{r}.start"))),
                    },
                    Expr::raw(format!("({r}.inclusive ? {n} <= {r}.end : {n} < {r}.end)")),
                    Expr::raw(format!("{n}++")),
                    pass,
                )
            }
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) | Ty::Array { elem, .. } => {
                let elem = (**elem).clone();
                let is_array = matches!(subject_ty.peeled_refs(), Ty::Array { .. });
                let s = self.expr(subject);
                let s =
                    if matches!(subject_ty, Ty::Ref { .. }) && is_array { s.deref() } else { s };
                // The subject is evaluated once.
                let s = if s.is_simple() {
                    s
                } else if is_array && is_lvalue(&s) {
                    let p = self.pointer_temp(subject_ty.peeled_refs(), s);
                    p.deref()
                } else {
                    self.temp_of(subject_ty.peeled_refs(), s)
                };
                let (data, len) = match subject_ty.peeled_refs() {
                    Ty::Array { len, .. } => (s.clone().field("v"), Expr::raw(format!("{len}"))),
                    _ => (s.clone().field("ptr"), s.clone().field("len")),
                };
                let idx = self.fresh("i");
                let at = Expr::Index(Box::new(data), Box::new(Expr::raw(idx.clone())));
                // A consuming loop moves each element out, leaving it empty, so the array's
                // own drop after the loop drops only what a `break` left (spec §10.4).
                let pass = Pass { item: at, ty: elem, owned: consuming, moved: consuming };
                (
                    Stmt::Decl {
                        ty: "size_t".into(),
                        name: idx.clone(),
                        init: Some(Expr::raw("0")),
                    },
                    Expr::binary("<", Expr::raw(idx.clone()), len),
                    Expr::raw(format!("{idx}++")),
                    pass,
                )
            }
            Ty::Named { .. } => {
                // An `Iterate`: the loop's own copy of the iterator, since `advance` changes
                // it (spec §10.4).
                let iterated = subject_ty.peeled_refs().clone();
                let Some((valid, get, advance)) = self.g.iterate_fns(&iterated) else {
                    self.unsupported(format!(
                        "a `for` over a type that is not an iterator ({})",
                        self.g.mangle(&iterated)
                    ));
                    return;
                };
                let Some(item_ty) = self.g.requested_body(&get).map(|b| b.ret) else {
                    self.unsupported(format!("a `for` over {}", self.g.mangle(&iterated)));
                    return;
                };
                let s = self.expr(subject);
                let s = if matches!(subject_ty, Ty::Ref { .. }) { s.deref() } else { s };
                let c = self.g.c_ty(&iterated);
                let it = self.fresh("it");
                let it_ptr = Expr::raw(it.clone()).addr();
                // What `get` hands out by value is the pass's own.
                let owned = !matches!(item_ty, Ty::Ref { .. });
                let item = Expr::call(get, vec![it_ptr.clone()]);
                let pass = Pass { item, ty: item_ty, owned, moved: false };
                (
                    Stmt::Decl { ty: c, name: it, init: Some(s) },
                    Expr::call(valid, vec![it_ptr.clone()]),
                    Expr::call(advance, vec![it_ptr]),
                    pass,
                )
            }
            t => {
                let t = format!("{t:?}");
                self.unsupported(format!(
                    "a `for` over {}",
                    t.split(['{', '(']).next().unwrap_or("").trim()
                ));
                return;
            }
        };

        let count = (shape == hir::ForShape::Indexed).then(|| self.fresh("count"));
        if let Some(n) = &count {
            self.push(Stmt::Decl {
                ty: "size_t".into(),
                name: n.clone(),
                init: Some(Expr::raw("0")),
            });
        }
        self.keep_subject_temps();
        let stmts = self.nested(|l| {
            l.scopes.push(Scope { drops: Vec::new(), lp: Some(info) });
            // A pass's bindings are a scope inside the loop's, so a `break` or `continue`
            // drops them as it drops the body's locals.
            l.scopes.push(Scope { drops: Vec::new(), lp: None });
            l.bind_pass(bindings, shape, pass, count.as_deref());
            l.block_into(body, Dest::None);
            l.end_scope();
            let scope = l.scopes.pop().unwrap();
            l.out_loop_labels = Some(scope.lp.unwrap());
        });
        let info = self.out_loop_labels.take().unwrap();
        self.push(Stmt::For {
            init: Box::new(init),
            cond,
            step,
            body: stmts,
            brk: info.brk_used.then_some(info.brk),
            cont: info.cont_used.then_some(info.cont),
        });
    }

    /// The top of a pass: the count `indexed()` keeps, taken first so a `continue` cannot
    /// skip it, then the element bound as the loop's shape says, a tuple taken apart into one
    /// binding per part (spec §10.4).
    fn bind_pass(
        &mut self,
        bindings: &[Option<LocalId>],
        shape: hir::ForShape,
        pass: Pass,
        count: Option<&str>,
    ) {
        let elements = match (shape, count) {
            (hir::ForShape::Indexed, Some(n)) => {
                let next = Expr::raw(format!("{n}++"));
                match bindings.first().copied().flatten() {
                    Some(b) => {
                        let name = self.names[b.index()].clone();
                        self.push(Stmt::Decl { ty: "size_t".into(), name, init: Some(next) });
                    }
                    None => self.push(Stmt::Expr(next)),
                }
                &bindings[1.min(bindings.len())..]
            }
            _ => bindings,
        };
        if shape != hir::ForShape::Tuple {
            match elements.first().copied().flatten() {
                Some(b) => self.bind_element(b, pass),
                None => self.discard_element(pass),
            }
            return;
        }
        let (parts, through) = match &pass.ty {
            Ty::Tuple(ts) => (ts.clone(), false),
            Ty::Ref { inner, .. } => match &**inner {
                Ty::Tuple(ts) => (ts.clone(), true),
                _ => (Vec::new(), true),
            },
            _ => (Vec::new(), false),
        };
        // The tuple is held once; a part of one the pass owns is the pass's too.
        let held = if is_lvalue(&pass.item) {
            pass.item
        } else {
            let c = self.g.c_ty(&pass.ty);
            let t = self.fresh("t");
            self.push(Stmt::Decl { ty: c, name: t.clone(), init: Some(pass.item) });
            Expr::raw(t)
        };
        for (i, part_ty) in parts.into_iter().enumerate() {
            let item = if through {
                held.clone().arrow(format!("v{i}"))
            } else {
                held.clone().field(format!("v{i}"))
            };
            let part = Pass {
                item,
                ty: part_ty,
                owned: pass.owned && !through,
                moved: pass.moved && !through,
            };
            match elements.get(i).copied().flatten() {
                Some(b) => self.bind_element(b, part),
                None => self.discard_element(part),
            }
        }
    }

    /// One binding of a pass. Its type says how it holds the element: a `&T` or `&mut T`
    /// points at it, anything else is a copy, or, when the pass owns the element, takes it.
    fn bind_element(&mut self, b: LocalId, pass: Pass) {
        let bt = self.body.local(b).ty.clone();
        let c = self.g.c_ty(&bt);
        let name = self.names[b.index()].clone();
        let by_ref = matches!(bt, Ty::Ref { .. });
        let lent = matches!(pass.ty, Ty::Ref { .. });
        // A reference to a view or a trait object is that value in C, not a pointer to it.
        let pointer = |l: &mut Self, t: &Ty| match t {
            Ty::Ref { inner, .. } => !is_view(inner) && l.g.trait_object(t).is_none(),
            _ => false,
        };
        let init = match (pointer(self, &bt), pointer(self, &pass.ty)) {
            (true, false) => pass.item.clone().addr(),
            (false, true) => pass.item.clone().deref(),
            _ => pass.item.clone(),
        };
        self.push(Stmt::Decl { ty: c.clone(), name: name.clone(), init: Some(init) });
        if by_ref || lent || !pass.owned {
            return;
        }
        let Some(glue) = self.g.drop_glue(&bt) else { return };
        if pass.moved && is_lvalue(&pass.item) {
            self.push(Stmt::Expr(Expr::call(
                "memset",
                vec![pass.item.addr(), Expr::raw("0"), Expr::raw(format!("sizeof({c})"))],
            )));
        }
        self.scopes.last_mut().unwrap().drops.push((Expr::raw(name).addr(), glue));
    }

    /// An element no binding takes: `get` still runs, and what it hands out by value is
    /// dropped at once.
    fn discard_element(&mut self, pass: Pass) {
        if is_lvalue(&pass.item) && !pass.owned {
            return;
        }
        match (pass.owned && !pass.moved, self.g.drop_glue(&pass.ty)) {
            (true, Some(glue)) => {
                let t = self.temp_of(&pass.ty, pass.item);
                self.push(Stmt::Expr(Expr::call(glue, vec![t.addr()])));
            }
            _ if !is_lvalue(&pass.item) => self.push(Stmt::Expr(pass.item)),
            _ => {}
        }
    }

    /// Moves the temporaries a loop's subject made into the scope around the loop, so they
    /// live until it ends rather than until its first statement.
    fn keep_subject_temps(&mut self) {
        let temps = self.stmt_drops.split_off(self.stmt_mark.min(self.stmt_drops.len()));
        self.scopes.last_mut().expect("the loop's scope").drops.extend(temps);
    }

    /// The loop a `break` or `continue` with `label` leaves: its scope's depth.
    fn loop_depth(&self, label: Option<u32>) -> Option<usize> {
        self.scopes.iter().rposition(|s| match (&s.lp, label) {
            (Some(_), None) => true,
            (Some(info), Some(id)) => info.id == Some(id),
            (None, _) => false,
        })
    }

    /// `break` or `continue`: the scopes inside the loop dropped, then the jump.
    fn jump(&mut self, label: Option<u32>, is_break: bool) {
        let Some(depth) = self.loop_depth(label) else {
            self.unsupported("`break` outside a loop");
            return;
        };
        let temps = self.scopes[depth].lp.as_ref().map_or(0, |info| info.temps);
        self.drop_temps_on_exit(temps);
        // The loop's own scope holds the bindings of one pass; a `continue` drops them too.
        self.drop_scopes_from(depth + 1);
        let innermost = self.scopes[depth + 1..].iter().all(|s| s.lp.is_none());
        let c_switches = self.c_switches;
        let info = self.scopes[depth].lp.as_mut().unwrap();
        if innermost && (!is_break || info.switches == c_switches) {
            self.out.last_mut().unwrap().push(if is_break { Stmt::Break } else { Stmt::Continue });
        } else if is_break {
            info.brk_used = true;
            let l = info.brk.clone();
            self.push(Stmt::Goto(l));
        } else {
            info.cont_used = true;
            let l = info.cont.clone();
            self.push(Stmt::Goto(l));
        }
    }

    /// Before a jump out of the statements being lowered (a `return`, a `break`): drops the
    /// temporaries from `from` up. Those below the current branch's mark stay listed, since
    /// the path that does not jump still drops them where their statement ends.
    fn drop_temps_on_exit(&mut self, from: usize) {
        let from = from.min(self.stmt_drops.len());
        let drops: Vec<_> = self.stmt_drops[from..].to_vec();
        for (place, glue) in drops.into_iter().rev() {
            self.push(Stmt::Expr(Expr::call(glue, vec![place])));
        }
        self.stmt_drops.truncate(self.stmt_mark.max(from).min(self.stmt_drops.len()));
    }

    fn return_value(&mut self, value: Option<ExprId>) {
        match value {
            Some(v) if !matches!(self.ty(v), Ty::Void) => {
                let vty = self.ty(v).clone();
                let x = if self.is_control(v) {
                    let c = self.g.c_ty(&vty);
                    let name = self.fresh("r");
                    self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
                    self.value_into(v, Dest::Var(name.clone(), vty.clone()));
                    Expr::raw(name)
                } else {
                    self.returned(v)
                };
                let ret = self.body.ret.clone();
                let is_error = matches!(vty, Ty::Builtin(_))
                    || matches!(&vty, Ty::Fallible(i) if matches!(**i, Ty::Never));
                let x = if is_error { x } else { self.coerce(x, &vty, &ret) };
                let x = if self.body.fallible {
                    if is_error {
                        // `return error(…)`.
                        Expr::Compound(
                            self.ret_c.clone(),
                            vec![
                                Expr::raw(format!(".error = {}", x.text())),
                                Expr::raw(".ok = false"),
                            ],
                        )
                    } else {
                        Expr::Compound(
                            self.ret_c.clone(),
                            vec![
                                Expr::raw(format!(".value = {}", x.text())),
                                Expr::raw(".ok = true"),
                            ],
                        )
                    }
                } else {
                    x
                };
                let has_drops =
                    !self.stmt_drops.is_empty() || self.scopes.iter().any(|s| !s.drops.is_empty());
                let x = if has_drops && !x.is_simple() {
                    let rc = self.ret_c.clone();
                    let name = self.fresh("r");
                    self.push(Stmt::Decl { ty: rc, name: name.clone(), init: Some(x) });
                    Expr::raw(name)
                } else {
                    x
                };
                self.drop_temps_on_exit(0);
                self.drop_scopes_from(0);
                self.push(Stmt::Return(Some(x)));
            }
            Some(v) => {
                let e = self.expr(v);
                if !e.is_simple() {
                    self.push(Stmt::Expr(e));
                }
                self.finish_return();
            }
            None => self.finish_return(),
        }
    }

    fn finish_return(&mut self) {
        self.drop_temps_on_exit(0);
        self.drop_scopes_from(0);
        if let Some(v) = self.ctor_ret.clone() {
            self.push(Stmt::Return(Some(v)));
        } else if self.body.fallible {
            let ok = Expr::Compound(self.ret_c.clone(), vec![Expr::raw(".ok = true")]);
            self.push(Stmt::Return(Some(ok)));
        } else {
            self.push(Stmt::Return(None));
        }
    }

    // --- values into destinations ------------------------------------------------------------

    /// `v`, of type `from`, where a `to` is wanted: a value becomes an optional holding it
    /// (spec §5.6), which C++ did by a converting constructor.
    fn coerce(&mut self, v: Expr, from: &Ty, to: &Ty) -> Expr {
        match to {
            // `T` into `T?`, including where `T` is itself optional: `List<String?>::pop`.
            Ty::Optional(inner)
                if !matches!(from, Ty::Optional(_) | Ty::Never | Ty::Error)
                    || self.g.mangle(from) == self.g.mangle(inner) =>
            {
                let v = self.coerce(v, from, inner);
                let c = self.g.c_ty(to);
                Expr::Compound(
                    c,
                    vec![Expr::raw(".has = true"), Expr::raw(format!(".value = {}", v.text()))],
                )
            }
            // An array, or a reference to one, where a slice is wanted (spec §5.3).
            _ if matches!(to.peeled_refs(), Ty::Slice { .. } | Ty::ConstSlice(_))
                && matches!(from.peeled_refs(), Ty::Array { .. }) =>
            {
                let Ty::Array { len, .. } = from.peeled_refs().clone() else { unreachable!() };
                let arr = if matches!(from, Ty::Ref { .. } | Ty::Ptr { .. }) {
                    v.deref()
                } else if is_lvalue(&v) {
                    v
                } else {
                    // A temporary array lives to the end of the statement, as the call does.
                    self.temp_of(from, v)
                };
                let c = self.g.c_ty(to.peeled_refs());
                Expr::Compound(c, vec![arr.field("v"), Expr::raw(format!("{len}"))])
            }
            // `Rc<Button>` where an `Rc<UiElement>` is wanted (spec §14.5, 18.64): the same
            // words, the value's pointer now the base's, which is the same address since a
            // base's fields come first. Moved across whole, its count with it.
            Ty::Named { sym, args }
                if args.len() == 1
                    && self.g.res.symbol(*sym).module == self.g.res.prelude
                    && matches!(self.g.res.symbol(*sym).name.as_str(), "Rc" | "Weak" | "Box")
                    && matches!(from, Ty::Named { sym: f, args: fa } if f == sym && fa.len() == 1)
                    && self.g.mangle(from) != self.g.mangle(to) =>
            {
                let (fc, tc) = (self.g.c_ty(from), self.g.c_ty(to));
                let name = format!("dz_up__{fc}__{tc}");
                if self.g.helpers.insert(name.clone()) {
                    self.g.helper_protos.push_str(&format!("static {tc} {name}({fc} v);\n"));
                    self.g.helper_defs.push_str(&format!(

                        "static {tc} {name}({fc} v) {{\n    {tc} r;\n    memcpy(&r, &v, sizeof r);\n    return r;\n}}\n\n"
                    ));
                }
                Expr::call(name, vec![v])
            }
            // A pointer to an implementation where a trait object is wanted (spec §7.6).
            _ if self.g.trait_object(to).is_some()
                && self.g.trait_object(from).is_none()
                && matches!(from, Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. }) =>
            {
                self.cast(v, from, to)
            }
            // A reference read where its value is wanted, `let x = xs[i]` (spec §5.2).
            Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. } => match from {
                // A derived struct where its base is wanted: the base's fields come first in
                // it, so the pointer is the base's, cast (spec §7.3).
                Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. }
                    if matches!(
                        (pointee(from), pointee(to)),
                        (Ty::Named { .. }, Ty::Named { .. })
                    ) && self.g.trait_object(to).is_none()
                        && self.g.trait_object(from).is_none()
                        && self.g.mangle(pointee(from)) != self.g.mangle(pointee(to)) =>
                {
                    let c = self.g.c_ty(to);
                    Expr::Cast(c, Box::new(v))
                }
                // A `&str` or `&[]T` is the view itself, but a raw pointer to one points at
                // it: `memcpy(&mut keys[i], …)` with `str` keys (spec §5.2).
                Ty::Ref { inner, .. }
                    if is_view(inner) && matches!(to, Ty::Ptr { .. } | Ty::OwnPtr { .. }) =>
                {
                    if is_lvalue(&v) {
                        v.addr()
                    } else {
                        self.temp_of(from, v).addr()
                    }
                }
                Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. } => v,
                // A value lent where a reference is wanted, `a == b` calling `eq(&self,
                // rhs: &Self)`: its address, kept in a temporary if it has none.
                _ if matches!(to, Ty::Ref { .. })
                    && !is_view(to.peeled_refs())
                    && self.g.mangle(to.peeled_refs()) == self.g.mangle(from) =>
                {
                    if is_lvalue(&v) {
                        v.addr()
                    } else {
                        self.temp_of(from, v).addr()
                    }
                }
                _ => v,
            },
            _ => match from {
                Ty::Ref { inner, .. }
                    if !is_view(inner) && self.g.mangle(inner) == self.g.mangle(to) =>
                {
                    v.deref()
                }
                _ => v,
            },
        }
    }

    /// A value being returned. A local returned is moved out, as C++ moves it implicitly:
    /// the checker leaves the `move` unwritten there (spec §6.4).
    fn returned(&mut self, e: ExprId) -> Expr {
        let ty = self.ty(e).clone();
        if matches!(self.body.expr(e).kind, ExprKind::Local(_))
            && !self.body.is_clone(e)
            && self.g.drop_glue(&ty).is_some()
        {
            let p = self.expr(e);
            let t = self.temp_of(&ty, p.clone());
            self.push(Stmt::Expr(Expr::call(
                "memset",
                vec![p.addr(), Expr::raw("0"), Expr::raw(format!("sizeof({})", t.text()))],
            )));
            return t;
        }
        self.expr(e)
    }

    /// `Owner::NAME`, a constant declared in a type, as `ty` (spec §7.3).
    fn assoc_const(&mut self, owner: SymbolId, name: &str, ty: &Ty) -> Expr {
        match self.g.assoc_const_fn(owner, name) {
            Some((f, value_ty)) => self.coerce(Expr::call(f, vec![]), &value_ty, ty),
            None => self.unsupported(format!("the associated constant `{name}`")),
        }
    }

    /// `hash`, `cmp` and `eq` of the prelude's traits on a value the language implements them
    /// for itself: a number, `bool`, `char`, text or an enum, which is a named integer
    /// (spec §7.4, §11.2, §14.2). `None` for anything else, or another method.
    fn primitive_trait_call(
        &mut self,
        recv: ExprId,
        recv_ty: &Ty,
        name: &str,
        args: &[ExprId],
    ) -> Option<Expr> {
        let text = matches!(recv_ty, Ty::Str | Ty::ConstStr);
        let enum_ = matches!(recv_ty, Ty::Named { sym, .. } if self.g.is_enum(*sym));
        let scalar = matches!(recv_ty, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char) || enum_;
        if !(text || scalar) || !matches!(name, "hash" | "cmp" | "eq") {
            return None;
        }
        if name == "eq" && matches!(recv_ty, Ty::Int(_) | Ty::Float(_)) {
            return None;
        }
        let operands: Vec<ExprId> = std::iter::once(recv).chain(args.iter().copied()).collect();
        let vals = self.args_in_order(&operands);
        let mut vals: Vec<Expr> = vals
            .into_iter()
            .zip(&operands)
            .map(|(v, &e)| {
                let t = self.ty(e).clone();
                self.referred(v, t).0
            })
            .collect();
        if name == "hash" {
            let a = vals.swap_remove(0);
            return Some(if text {
                Expr::call("dz_hash_str", vec![a])
            } else {
                Expr::call("dz_hash_mix", vec![Expr::Cast("uint64_t".into(), Box::new(a))])
            });
        }
        if vals.len() != 2 {
            return None;
        }
        let b = vals.pop().unwrap();
        let a = vals.pop().unwrap();
        if name == "eq" {
            return Some(if text {
                Expr::call("dz_str_eq", vec![a, b])
            } else {
                Expr::binary("==", a, b)
            });
        }
        // `cmp`: -1, 0 or 1, which is the prelude's `Ordering`; each operand read once.
        let (a, b) = if text {
            let c = Expr::call("dz_str_cmp", vec![a, b]);
            (c, Expr::raw("0"))
        } else {
            let at = self.ty(recv).peeled_refs().clone();
            let a = if a.is_simple() { a } else { self.temp_of(&at, a) };
            let b = if b.is_simple() { b } else { self.temp_of(&at, b) };
            (a, b)
        };
        let (a, b) = if text {
            let c = self.temp_of(&Ty::Int(dz_hir::ty::IntTy::I32), a);
            (c, b)
        } else {
            (a, b)
        };
        let less = Expr::binary("<", a.clone(), b.clone());
        let greater = Expr::binary("<", b, a);
        Some(Expr::binary("-", greater, less))
    }

    /// A value of `t` as what it refers to, when `t` is a reference held as a pointer: a
    /// view and a trait object are held by value already.
    fn referred(&mut self, v: Expr, t: Ty) -> (Expr, Ty) {
        match &t {
            Ty::Ref { inner, .. } if !is_view(inner) && self.g.trait_object(&t).is_none() => {
                (v.deref(), (**inner).clone())
            }
            _ => (v, t),
        }
    }

    /// Do two values of `t` compare with C's `==`?
    fn plain_eq(&self, t: &Ty) -> bool {
        match t {
            Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char => true,
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => self.g.trait_object(t).is_none(),
            Ty::Named { sym, .. } => self.g.is_enum(*sym),
            _ => false,
        }
    }

    /// Is pointer `o`, of type `t`, not null? A trait object's handle is null when its
    /// object is.
    fn non_null(&self, o: Expr, t: &Ty) -> Expr {
        let o = if self.g.trait_object(t).is_some() { o.field("data") } else { o };
        Expr::binary("!=", o, Expr::raw("NULL"))
    }

    fn put(&mut self, dest: &Dest, v: Expr, ty: &Ty) {
        match dest {
            Dest::None => {
                if let Some(glue) = self.g.drop_glue(ty) {
                    let t = self.temp_of(ty, v);
                    self.push(Stmt::Expr(Expr::call(glue, vec![t.addr()])));
                } else if !v.is_simple() {
                    self.push(Stmt::Expr(v));
                }
            }
            Dest::Var(n, t) => {
                let v = self.coerce(v, ty, t);
                self.push(Stmt::Assign { place: Expr::raw(n.clone()), op: "=", value: v })
            }
            Dest::Return => {
                let ret = self.body.ret.clone();
                let v = self.coerce(v, ty, &ret);
                let x = if self.body.fallible {
                    Expr::Compound(
                        self.ret_c.clone(),
                        vec![Expr::raw(format!(".value = {}", v.text())), Expr::raw(".ok = true")],
                    )
                } else {
                    v
                };
                let has_drops =
                    !self.stmt_drops.is_empty() || self.scopes.iter().any(|s| !s.drops.is_empty());
                let x = if has_drops && !x.is_simple() {
                    let rc = self.ret_c.clone();
                    let name = self.fresh("r");
                    self.push(Stmt::Decl { ty: rc, name: name.clone(), init: Some(x) });
                    Expr::raw(name)
                } else {
                    x
                };
                self.drop_temps_on_exit(0);
                self.drop_scopes_from(0);
                self.push(Stmt::Return(Some(x)));
            }
        }
    }

    /// Lowers `e`, whose value goes to `dest`.
    fn value_into(&mut self, e: ExprId, dest: Dest) {
        let ty = self.ty(e).clone();
        match &self.body.expr(e).kind {
            ExprKind::Block(b) => self.block_into(*b, dest),
            ExprKind::If { cond, then, else_branch } => {
                let (cond, then, else_branch) = (*cond, *then, *else_branch);
                let c = self.expr(cond);
                let t = self.nested(|l| l.block_into(then, dest.clone()));
                let f = match else_branch {
                    Some(b) => self.nested(|l| l.block_into(b, dest.clone())),
                    None => Vec::new(),
                };
                self.push(Stmt::If { cond: c, then: t, els: f });
            }
            ExprKind::IfLet { binding, operand, then, else_branch } => {
                let (binding, operand, then, else_branch) =
                    (*binding, *operand, *then, *else_branch);
                // A handle's guard lives as long as the `if let`: the two get a scope of their
                // own, which drops the guard where the `if let` ends (spec §14.5).
                if matches!(self.body.expr(operand).kind, ExprKind::Guarded { .. })
                    && !self.in_guard_scope
                {
                    let stmts = self.nested(|l| {
                        l.scopes.push(Scope { drops: Vec::new(), lp: None });
                        l.in_guard_scope = true;
                        l.value_into(e, dest.clone());
                        l.in_guard_scope = false;
                        l.end_scope();
                    });
                    self.push(Stmt::Block(stmts));
                    return;
                }
                self.in_guard_scope = false;
                let oty = self.ty(operand).clone();
                let o = self.expr(operand);
                // An optional made here, not a place's, is the `if let`'s own: a binding by
                // value takes what it holds, and drops it where the `if let` ends.
                let made = !is_lvalue(&o);
                // A place is held by its address, so a binding by reference refers into it
                // rather than into a copy: `if let &mut kept = STATIC`.
                let o = if o.is_simple() {
                    o
                } else if !made {
                    self.pointer_temp(&oty, o).deref()
                } else {
                    self.temp_of(&oty, o)
                };
                let (test, value) = match &oty {
                    // `if let &x = opt`: the binding points at the value where the optional
                    // holds it.
                    Ty::Optional(inner) => {
                        let bt = self.body.local(binding).ty.clone();
                        let v = o.clone().field("value");
                        let points = matches!(&bt, Ty::Ref { inner: b, .. } if !is_view(b))
                            && self.g.trait_object(&bt).is_none()
                            && !matches!(**inner, Ty::Ref { .. });
                        (o.clone().field("has"), if points { v.addr() } else { v })
                    }
                    // A pointer, or a handle's target: a binding that is not a reference
                    // copies what it points at (`if let v = rc_of_i32`).
                    Ty::Ptr { .. } | Ty::OwnPtr { .. } => {
                        let bt = self.body.local(binding).ty.clone();
                        let copies =
                            !matches!(bt, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. })
                                && self.g.trait_object(&oty).is_none();
                        let v = if copies { o.clone().deref() } else { o.clone() };
                        (self.non_null(o.clone(), &oty), v)
                    }
                    // Through a reference: the binding is the value's address when it is a
                    // reference itself, the value otherwise.
                    Ty::Ref { inner, .. } if matches!(**inner, Ty::Optional(_)) => {
                        let d = o.clone().deref();
                        let v = d.clone().field("value");
                        let by_ref = matches!(self.body.local(binding).ty, Ty::Ref { .. });
                        (d.field("has"), if by_ref { v.addr() } else { v })
                    }
                    other => {
                        let what = format!("`if let` on {other:?}");
                        self.unsupported(what);
                        return;
                    }
                };
                let bt = self.body.local(binding).ty.clone();
                let bc = self.g.c_ty(&bt);
                let name = self.names[binding.index()].clone();
                let drop = match (&oty, &bt) {
                    (Ty::Optional(_), Ty::Ref { .. }) => None,
                    (Ty::Optional(_), _) if made => self.g.drop_glue(&bt),
                    _ => None,
                };
                let t = self.nested(|l| {
                    l.scopes.push(Scope { drops: Vec::new(), lp: None });
                    l.push(Stmt::Decl { ty: bc, name: name.clone(), init: Some(value) });
                    if let Some(glue) = drop {
                        l.scopes.last_mut().unwrap().drops.push((Expr::raw(name).addr(), glue));
                    }
                    l.block_into(then, dest.clone());
                    l.end_scope();
                });
                let f = match else_branch {
                    Some(b) => self.nested(|l| l.block_into(b, dest.clone())),
                    None => Vec::new(),
                };
                self.push(Stmt::If { cond: test, then: t, els: f });
            }
            ExprKind::Switch { subject, arms, default } => {
                self.switch(*subject, arms, *default, dest)
            }
            ExprKind::Or { operand, clause } => self.or_expr(*operand, clause, &ty, dest),
            ExprKind::Formatted { args, params, body } => {
                let (args, params, body) = (args.clone(), params.clone(), *body);
                let vals = self.args_in_order(&args);
                for (p, v) in params.iter().zip(vals) {
                    let pt = self.body.local(*p).ty.clone();
                    let c = self.g.c_ty(&pt);
                    let name = self.names[p.index()].clone();
                    self.push(Stmt::Decl { ty: c, name, init: Some(v) });
                }
                self.block_into(body, dest);
            }
            _ => {
                let v = if matches!(dest, Dest::Return) { self.returned(e) } else { self.expr(e) };
                if matches!(ty, Ty::Never | Ty::Void) {
                    if !v.is_simple() {
                        self.push(Stmt::Expr(v));
                    }
                    if matches!(dest, Dest::Return) && matches!(ty, Ty::Void) {
                        self.finish_return();
                    }
                    return;
                }
                self.put(&dest, v, &ty);
            }
        }
    }

    fn switch(&mut self, subject: ExprId, arms: &[hir::Arm], default: Option<BlockId>, dest: Dest) {
        let sty = self.ty(subject).clone();
        let s = self.expr(subject);
        let s = if s.is_simple() { s } else { self.temp_of(&sty, s) };
        let peeled = sty.peeled_refs().clone();
        let by_pointer = matches!(sty, Ty::Ref { .. });
        let is_union = matches!(&peeled, Ty::Named { sym, .. } if matches!(self.g.table.get(*sym), Some(ItemSig::Union { .. })));
        let is_str = matches!(peeled, Ty::Str | Ty::ConstStr);
        // C's `case` takes an integer constant only: a `const` is a function in C, so a
        // `switch` with one among its cases is a chain of comparisons too.
        let literal = |l: &Self, v: ExprId| match &l.body.expr(v).kind {
            ExprKind::Int(_) | ExprKind::Char(_) | ExprKind::Bool(_) => true,
            ExprKind::Unary { op: UnaryOp::Neg, operand } => {
                matches!(l.body.expr(*operand).kind, ExprKind::Int(_))
            }
            _ => false,
        };
        let all_literal = arms.iter().all(|a| a.values.iter().all(|&v| literal(self, v)));
        if is_str || !all_literal {
            let subject = if by_pointer && !is_str { s.clone().deref() } else { s.clone() };
            // A chain of comparisons: C's `switch` takes integers only.
            let mut chain: Vec<Stmt> = match default {
                Some(b) => self.nested(|l| l.block_into(b, dest.clone())),
                None => Vec::new(),
            };
            for arm in arms.iter().rev() {
                let mut test: Option<Expr> = None;
                for &v in &arm.values {
                    let x = self.expr(v);
                    let eq = if is_str {
                        Expr::call("dz_str_eq", vec![subject.clone(), x])
                    } else {
                        Expr::binary("==", subject.clone(), x)
                    };
                    test = Some(match test {
                        Some(t) => Expr::binary("||", t, eq),
                        None => eq,
                    });
                }
                let body = arm.body;
                let then = self.nested(|l| l.block_into(body, dest.clone()));
                chain =
                    vec![Stmt::If { cond: test.unwrap_or(Expr::raw("false")), then, els: chain }];
            }
            for st in chain {
                self.push(st);
            }
            return;
        }
        let tag = if is_union {
            if by_pointer {
                s.clone().arrow("tag")
            } else {
                s.clone().field("tag")
            }
        } else if by_pointer {
            s.clone().deref()
        } else {
            s.clone()
        };
        let mut cases = Vec::new();
        self.c_switches += 1;
        for arm in arms {
            let values: Vec<Expr> = if arm.values.is_empty() {
                match &peeled {
                    Ty::Named { sym, .. } if self.g.is_enum(*sym) => {
                        let sym = *sym;
                        arm.variants.iter().map(|&i| self.g.enum_value(sym, i)).collect()
                    }
                    _ => arm.variants.iter().map(|i| Expr::raw(format!("{i}"))).collect(),
                }
            } else {
                arm.values.iter().map(|&v| self.expr(v)).collect()
            };
            let body = arm.body;
            let binding = arm.binding;
            let variant = arm.variants.first().copied();
            let s2 = s.clone();
            let stmts = self.nested(|l| {
                if let (Some(b), Some(vi)) = (binding, variant) {
                    let bt = l.body.local(b).ty.clone();
                    let c = l.g.c_ty(&bt);
                    let u = if by_pointer { s2.arrow("u") } else { s2.field("u") };
                    let payload = u.field(format!("v{vi}"));
                    let init = if matches!(bt, Ty::Ref { .. } | Ty::Ptr { .. }) {
                        payload.addr()
                    } else {
                        payload
                    };
                    let name = l.names[b.index()].clone();
                    l.push(Stmt::Decl { ty: c, name, init: Some(init) });
                }
                l.block_into(body, dest.clone());
            });
            cases.push((values, stmts));
        }
        let default = default.map(|b| self.nested(|l| l.block_into(b, dest.clone())));
        self.c_switches -= 1;
        self.push(Stmt::Switch { subject: tag, cases, default });
    }

    fn or_expr(&mut self, operand: ExprId, clause: &hir::OrClause, ty: &Ty, dest: Dest) {
        let oty = self.ty(operand).clone();
        let o = self.expr(operand);
        let o = if o.is_simple() { o } else { self.temp_of(&oty, o) };
        let (ok, value, error) = match &oty {
            Ty::Optional(_) => (o.clone().field("has"), o.clone().field("value"), None),
            Ty::Fallible(_) => {
                (o.clone().field("ok"), o.clone().field("value"), Some(o.clone().field("error")))
            }
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => (self.non_null(o.clone(), &oty), o.clone(), None),
            other => {
                let what = format!("`or` on {other:?}");
                self.unsupported(what);
                return;
            }
        };
        let good = self.nested(|l| {
            if !matches!(ty, Ty::Void) {
                l.put(&dest, value, ty);
            }
        });
        let bad = self.nested(|l| match clause {
            hir::OrClause::Value(v) => {
                let v = *v;
                if matches!(l.ty(v), Ty::Never)
                    || matches!(
                        l.body.expr(v).kind,
                        ExprKind::Return(_) | ExprKind::Break(_) | ExprKind::Continue(_)
                    )
                {
                    // `or return` on a `!->` call passes its error on (spec §9.4).
                    if let (ExprKind::Return(None), Some(err)) = (&l.body.expr(v).kind, &error) {
                        if l.body.fallible {
                            l.drop_temps_on_exit(0);
                            l.drop_scopes_from(0);
                            let r = Expr::Compound(
                                l.ret_c.clone(),
                                vec![
                                    Expr::raw(format!(".error = {}", err.text())),
                                    Expr::raw(".ok = false"),
                                ],
                            );
                            l.push(Stmt::Return(Some(r)));
                            return;
                        }
                    }
                    l.value_into(v, Dest::None);
                } else {
                    l.value_into(v, dest.clone());
                }
            }
            hir::OrClause::Block { binding, body } => {
                if let (Some(b), Some(err)) = (binding, &error) {
                    let name = l.names[b.index()].clone();
                    l.push(Stmt::Decl { ty: "dz_Error".into(), name, init: Some(err.clone()) });
                }
                l.block_into(*body, dest.clone());
            }
            hir::OrClause::Ignore => {}
            hir::OrClause::Unreachable => {
                l.push(Stmt::Expr(Expr::call("dz_unreachable", vec![])));
            }
        });
        self.push(Stmt::If { cond: ok, then: good, els: bad });
    }

    // --- expressions -----------------------------------------------------------------------

    /// The arguments of a call, in order: each evaluated before the next lifts anything.
    fn args_in_order(&mut self, args: &[ExprId]) -> Vec<Expr> {
        let mut vals: Vec<Expr> = Vec::new();
        for &a in args {
            let before = self.out.last().map_or(0, Vec::len);
            let v = if self.is_control(a) {
                let c = self.g.c_ty(self.ty(a));
                let name = self.fresh("t");
                self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
                let at = self.ty(a).clone();
                self.value_into(a, Dest::Var(name.clone(), at));
                Expr::raw(name)
            } else {
                self.expr(a)
            };
            let lifted = self.out.last().map_or(0, Vec::len) > before;
            if lifted && !vals.is_empty() {
                // Something before this argument may read what its lifted work changes: the
                // earlier arguments are put in locals first, above that work.
                let mut lifted_stmts: Vec<Stmt> =
                    self.out.last_mut().unwrap().drain(before..).collect();
                for (i, earlier) in vals.iter_mut().enumerate() {
                    if !earlier.is_simple() {
                        let ety = self.ty(args[i]).clone();
                        let c = self.g.c_ty(&ety);
                        let name = self.fresh("a");
                        self.push(Stmt::Decl {
                            ty: c,
                            name: name.clone(),
                            init: Some(earlier.clone()),
                        });
                        *earlier = Expr::raw(name);
                    }
                }
                self.out.last_mut().unwrap().append(&mut lifted_stmts);
            }
            vals.push(v);
        }
        // C leaves the order of a call's arguments and an operator's operands open, and TCC
        // and gcc take them right to left: an argument with a call in it, before a later one
        // with a call, is evaluated into a local first, so they run left to right.
        // A value read from memory is held too (`pair(x, bump(&mut x))` reads `x` first), when
        // it is a number or a pointer, which a copy cannot change the meaning of.
        if let Some(last) = vals.iter().rposition(Expr::has_call) {
            for i in 0..last {
                let scalar = matches!(
                    self.ty(args[i]),
                    Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Ptr { .. }
                );
                if vals[i].has_call() || (scalar && !is_constant(&vals[i])) {
                    let ty = self.ty(args[i]).clone();
                    let v = std::mem::replace(&mut vals[i], Expr::raw("0"));
                    vals[i] = self.hold(v, &ty);
                }
            }
        }
        vals
    }

    /// `v`, of type `ty`, in a local of its own. A reference read as the value it refers
    /// to (`*index_mut(…)`) keeps the pointer and reads through it.
    fn hold(&mut self, v: Expr, ty: &Ty) -> Expr {
        match v {
            Expr::Deref(inner) if matches!(ty, Ty::Ref { .. }) && !is_view(ty.peeled_refs()) => {
                self.temp_of(ty, *inner).deref()
            }
            v => self.temp_of(ty, v),
        }
    }

    /// `e` as a place: something whose address can be taken.
    fn place(&mut self, e: ExprId) -> Expr {
        let v = self.expr(e);
        if is_lvalue(&v) {
            v
        } else {
            let ty = self.ty(e).clone();
            let t = self.temp_of(&ty, v);
            if let Some(glue) = self.g.drop_glue(&ty) {
                self.stmt_drops.push((t.clone().addr(), glue));
            }
            t
        }
    }

    /// A pointer to the value of `e`, which is of type `T` (a place, or a temporary) or of
    /// type `&T` (already a pointer).
    fn pointer_to(&mut self, e: ExprId) -> Expr {
        match self.ty(e) {
            Ty::Ref { inner, .. }
                if !matches!(
                    **inner,
                    Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr
                ) =>
            {
                self.expr(e)
            }
            _ => self.place(e).addr(),
        }
    }

    fn expr(&mut self, e: ExprId) -> Expr {
        // `x.clone()` is `x` marked as copied (spec §6.3): its copy, made from where it is.
        if self.body.is_clone(e) {
            let ty = self.ty(e).clone();
            if let Some(glue) = self.g.copy_glue(&ty) {
                let v = self.expr_value(e);
                let p = if is_lvalue(&v) { v } else { self.temp_of(&ty, v) };
                return Expr::call(glue, vec![p.addr()]);
            }
        }
        self.expr_value(e)
    }

    fn expr_value(&mut self, e: ExprId) -> Expr {
        let ex = self.body.expr(e);
        let ty = ex.ty.clone();
        match &ex.kind {
            ExprKind::Error => self.unsupported("an expression the checker refused"),
            ExprKind::Int(v) => int_literal(*v, &ty),
            ExprKind::Float(v) => float_literal(*v, &ty),
            ExprKind::Bool(b) => Expr::raw(if *b { "true" } else { "false" }),
            ExprKind::Char(c) => Expr::raw(format!("{}u", *c as u32)),
            ExprKind::Str(s) => {
                if matches!(ty, Ty::CStr | Ty::ConstCStr | Ty::RawCStr) {
                    let n = self.g.string_literal(s);
                    return Expr::raw(n);
                }
                let n = self.g.string_literal(s);
                Expr::raw(format!("dz_str_of({n}, {})", s.len()))
            }
            ExprKind::Null => self.g.null_of(&ty),
            ExprKind::NoneOpt => {
                let c = self.g.c_ty(&ty);
                Expr::Compound(c, vec![Expr::raw("false")])
            }
            ExprKind::Local(l) if self.self_ptr == Some(*l) => Expr::raw("self").deref(),
            ExprKind::Local(l) => Expr::raw(self.names[l.index()].clone()),
            ExprKind::Const(sym) => {
                let sym = *sym;
                // A C header's constant, an enumerator or a macro: its own name (spec §15.2).
                if self.g.ws.module(self.g.res.symbol(sym).module).foreign.is_some() {
                    if let Some(path) = self.g.res.cpp_path(sym) {
                        if !path.trim_start_matches("::").contains("::") {
                            let v = Expr::raw(path.trim_start_matches("::").to_owned());
                            // A number is a value, not a place: cast, `&` takes a temporary.
                            // A struct macro is a compound literal, which is a place in C.
                            if matches!(ty, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char) {
                                let c = self.g.c_ty(&ty);
                                return Expr::Cast(c, Box::new(v));
                            }
                            return v;
                        }
                    }
                }
                match self.g.const_fn(sym) {
                    Some(f) => Expr::call(f, vec![]),
                    None => {
                        self.unsupported(format!("the constant {}", self.g.res.symbol(sym).name))
                    }
                }
            }
            ExprKind::Static(sym) => {
                let sym = *sym;
                match self.g.static_place(sym, &ty) {
                    Some(get) => Expr::call(get, vec![]).deref(),
                    None => {
                        self.unsupported(format!("the static `{}`", self.g.res.symbol(sym).name))
                    }
                }
            }
            ExprKind::AssocConst { owner, name } => {
                let (owner, name) = (*owner, name.clone());
                self.assoc_const(owner, &name, &ty)
            }
            ExprKind::FnItem { sym, type_args } => {
                let (sym, args) = (*sym, type_args.clone());
                match self.g.fn_name(sym, &args) {
                    Some(f) => Expr::raw(f),
                    None => self.unsupported("a function used as a value"),
                }
            }
            ExprKind::MethodItem { .. } => self.unsupported("a method used as a value"),
            ExprKind::Field { base, index } => {
                let (base, index) = (*base, *index);
                self.field(base, index)
            }
            ExprKind::TupleIndex { base, index } => {
                let (base, index) = (*base, *index);
                let bty = self.ty(base).clone();
                let b = self.expr(base);
                if matches!(bty, Ty::Ref { .. } | Ty::Ptr { .. }) {
                    b.arrow(format!("v{index}"))
                } else {
                    b.field(format!("v{index}"))
                }
            }
            ExprKind::Index { base, index } => {
                let (base, index) = (*base, *index);
                self.index(base, index)
            }
            ExprKind::SliceRange { base, start, end } => {
                let (base, start, end) = (*base, *start, *end);
                self.slice_range(base, start, end, &ty)
            }
            ExprKind::Deref(inner) => {
                let inner = *inner;
                let it = self.ty(inner).clone();
                let v = self.expr(inner);
                match &it {
                    Ty::Ref { inner: target, .. }
                        if matches!(
                            **target,
                            Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr
                        ) =>
                    {
                        v
                    }
                    _ => v.deref(),
                }
            }
            ExprKind::Ref { place, .. } => {
                let place = *place;
                let pty = self.ty(place).clone();
                // A slice and a string are views already: a reference to one is the view.
                if matches!(pty, Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr) {
                    return self.expr(place);
                }
                // `&mut xs[i]` on a container: its `index_mut` lends the reference already.
                if matches!(pty, Ty::Ref { .. })
                    && self.g.mangle(pty.peeled_refs()) == self.g.mangle(ty.peeled_refs())
                {
                    return self.expr(place);
                }
                self.place(place).addr()
            }
            ExprKind::Unary { op, operand } => {
                let (op, operand) = (*op, *operand);
                let v = self.expr(operand);
                match op {
                    UnaryOp::Not => Expr::Unary("!", Box::new(v)),
                    UnaryOp::BitNot => Expr::cast(self.g.c_ty(&ty), Expr::Unary("~", Box::new(v))),
                    UnaryOp::Neg => match &ty {
                        Ty::Int(i) if i.is_signed() => {
                            let u = unsigned_of(*i);
                            Expr::cast(
                                int_name(*i),
                                Expr::binary("-", Expr::raw(format!("({u})0")), Expr::cast(u, v)),
                            )
                        }
                        _ => Expr::Unary("-", Box::new(v)),
                    },
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let (op, lhs, rhs) = (*op, *lhs, *rhs);
                self.binary(op, lhs, rhs, &ty)
            }
            ExprKind::Cast { operand, .. } => {
                let operand = *operand;
                let from = self.ty(operand).clone();
                let v = self.expr(operand);
                // `xs[i] as i32` on a container whose `Index` gives a reference: the value.
                let (v, from) = self.referred(v, from);
                self.cast(v, &from, &ty)
            }
            ExprKind::Range { start, end, inclusive } => {
                let (start, end, inclusive) = (*start, *end, *inclusive);
                let c = self.g.c_ty(&ty);
                let s = start.map_or(Expr::raw("0"), |s| self.expr(s));
                let e = end.map_or(Expr::raw("0"), |e| self.expr(e));
                let inclusive = Expr::raw(if inclusive { "1" } else { "0" });
                Expr::Compound(c, vec![s, e, inclusive])
            }
            ExprKind::StructLit { ty: sym, fields } => {
                let (sym, fields) = (*sym, fields.clone());
                self.struct_lit(sym, &fields, &ty)
            }
            ExprKind::Tuple(parts) => {
                let parts = parts.clone();
                let c = self.g.c_ty(&ty);
                let vals = self.args_in_order(&parts);
                let vals = self.settle_typed(&parts, vals);
                Expr::Compound(c, vals)
            }
            ExprKind::ArrayLit(parts) => {
                let parts = parts.clone();
                let c = self.g.c_ty(&ty);
                let vals = self.args_in_order(&parts);
                let vals = self.settle_typed(&parts, vals);
                let inner: Vec<String> = vals.iter().map(Expr::text).collect();
                // Typed as a slice, a variadic call's arguments: an array of its own, viewed;
                // none is no array, since C has none of length zero.
                if let Ty::Slice { elem, .. } | Ty::ConstSlice(elem) = &ty {
                    if inner.is_empty() {
                        return Expr::Compound(c, vec![Expr::raw("NULL"), Expr::raw("0")]);
                    }
                    let ec = self.g.c_ty(elem);
                    let a = self.fresh("va");
                    let n = inner.len();
                    self.push(Stmt::Decl {
                        ty: ec,
                        name: format!("{a}[{n}]"),
                        init: Some(Expr::raw(format!("{{ {} }}", inner.join(", ")))),
                    });
                    return Expr::Compound(c, vec![Expr::raw(a), Expr::raw(format!("{n}"))]);
                }
                Expr::Compound(c, vec![Expr::raw(format!("{{ {} }}", inner.join(", ")))])
            }
            ExprKind::EnumVariant { owner, index } => {
                let (owner, index) = (*owner, *index);
                self.g.enum_value(owner, index)
            }
            ExprKind::UnionVariant { owner, index, payload } => {
                let (owner, index, payload) = (*owner, *index, payload.clone());
                self.union_lit(owner, index, &payload, &ty)
            }
            ExprKind::Call { callee, args } => {
                let (callee, args) = (callee.clone(), args.clone());
                // The call's own span, for a `#location` default it leaves out (spec §7.2).
                let span = self.body.expr(e).span;
                let outer = self.call_span.replace(span);
                let v = self.call(e, &callee, &args, &ty);
                self.call_span = outer;
                v
            }
            ExprKind::Move(inner) => {
                let inner = *inner;
                let ity = self.ty(inner).clone();
                if self.g.drop_glue(&ity).is_none() {
                    return self.expr(inner);
                }
                let p = self.expr(inner);
                if !is_lvalue(&p) {
                    return p;
                }
                // A move takes the value and leaves the place empty (spec §6.4).
                let t = self.temp_of(&ity, p.clone());
                self.push(Stmt::Expr(Expr::call(
                    "memset",
                    vec![p.addr(), Expr::raw("0"), Expr::raw(format!("sizeof({})", t.text()))],
                )));
                t
            }
            ExprKind::Block(_)
            | ExprKind::If { .. }
            | ExprKind::IfLet { .. }
            | ExprKind::Switch { .. }
            | ExprKind::Or { .. }
            | ExprKind::Formatted { .. } => {
                if matches!(ty, Ty::Void | Ty::Never) {
                    self.value_into(e, Dest::None);
                    return Expr::raw("0");
                }
                let c = self.g.c_ty(&ty);
                let name = self.fresh("t");
                self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
                self.value_into(e, Dest::Var(name.clone(), ty.clone()));
                Expr::raw(name)
            }
            // `or` or `if let` on a `Nullable` handle: the guard is a local of the current
            // scope, so it lives until that scope ends, past whatever reads the pointer
            // (spec §14.5).
            ExprKind::Guarded { guard, init, value } => {
                let (guard, init, value) = (*guard, *init, *value);
                let gty = self.body.local(guard).ty.clone();
                let c = self.g.c_ty(&gty);
                let name = self.names[guard.index()].clone();
                let v = self.expr(init);
                self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(v) });
                if let Some(glue) = self.g.drop_glue(&gty) {
                    self.scopes.last_mut().unwrap().drops.push((Expr::raw(name).addr(), glue));
                }
                self.expr(value)
            }
            ExprKind::Return(v) => {
                let v = *v;
                self.return_value(v);
                Expr::raw("0")
            }
            ExprKind::Break(label) => {
                let label = *label;
                self.jump(label, true);
                Expr::raw("0")
            }
            ExprKind::Continue(label) => {
                let label = *label;
                self.jump(label, false);
                Expr::raw("0")
            }
            ExprKind::Len(inner) => {
                let inner = *inner;
                match self.ty(inner).peeled_refs() {
                    Ty::Array { len, .. } => Expr::raw(format!("{len}")),
                    _ => self.expr(inner).field("len"),
                }
            }
            ExprKind::DataPtr(inner) => {
                let inner = *inner;
                let it = self.ty(inner).clone();
                let v = self.expr(inner);
                match it.peeled_refs() {
                    Ty::Array { .. } => {
                        if matches!(it, Ty::Ref { .. }) {
                            v.arrow("v")
                        } else {
                            v.field("v")
                        }
                    }
                    _ => v.field("ptr"),
                }
            }
            ExprKind::TypeQuery { ty: t, query } => {
                let (t, query) = (t.clone(), *query);
                self.type_query(&t, query)
            }
            ExprKind::Reflect { .. } => self.unsupported("`typeof`"),
            ExprKind::Builtin { name, args } => {
                let (name, args) = (name.clone(), args.clone());
                self.builtin(&name, &args, ex.span)
            }
            ExprKind::Intrinsic { name, .. } => {
                let name = name.clone();
                match name.as_str() {
                    "location" => self.location(ex.span),
                    // Every container is on the heap: the prototype leaves placement out
                    // (T-0338), so `#placement` is always the fallback (spec §14.6).
                    "placement" => match self.g.res.lookup(self.g.res.prelude, "Allocators") {
                        Some(sym) => self.assoc_const(sym, "Global", &ty),
                        None => self.unsupported("`#placement` with no `Allocators`"),
                    },
                    "line" | "column" => {
                        let (line, col) = self.line_column(ex.span);
                        Expr::raw(format!("{}u", if name == "line" { line } else { col }))
                    }
                    "file" => {
                        let f = self.file_name.clone();
                        self.str_value(&f)
                    }
                    "function" => {
                        let f = self.function_name();
                        self.str_value(&f)
                    }
                    "module" => {
                        let m = self.g.res.module_of_file(self.body.file).unwrap_or(self.g.ws.root);
                        let m = self.g.ws.module(m).name.clone();
                        self.str_value(&m)
                    }
                    // The text of the argument as written (spec §12.7).
                    "expr_text" => {
                        let text = match &ex.kind {
                            ExprKind::Intrinsic { args, .. } => args.first().and_then(|a| {
                                let span = self.body.expr(*a).span;
                                let f = self.g.map.try_get(self.body.file)?;
                                f.text()
                                    .get(span.start as usize..span.end as usize)
                                    .map(str::to_owned)
                            }),
                            _ => None,
                        };
                        self.str_value(&text.unwrap_or_default())
                    }
                    _ => self.unsupported(format!("`#{name}`")),
                }
            }
            ExprKind::DefaultArg(index) => {
                let index = *index;
                let Some(cd) = self.call_defaults.clone() else {
                    return self.unsupported("an argument left to its default outside a call");
                };
                let found = [cd.callee, cd.from_trait].into_iter().flatten().find_map(|(b, n)| {
                    let d = b.param_defaults.get(index).copied().flatten()?;
                    Some((b, d, n))
                });
                match found {
                    Some((b, d, n)) => self.default_arg(&b, d, &format!("{n}__default{index}")),
                    None => self.unsupported("an argument left to a default that is not there"),
                }
            }
            ExprKind::Spread { .. }
            | ExprKind::SpreadRest { .. }
            | ExprKind::Expand { .. }
            | ExprKind::Expanded(_) => self.unsupported("a pack"),
        }
    }

    fn location(&mut self, span: dz_span::Span) -> Expr {
        let (line, col) = self.line_column(span);
        let file = self.g.string_literal(&self.file_name.clone());
        let function = self.function_name();
        let function = self.g.string_literal(&function);
        Expr::Compound(
            "dz_SourceLocation".into(),
            vec![
                Expr::raw(file),
                Expr::raw(function),
                Expr::raw(format!("{line}")),
                Expr::raw(format!("{col}")),
            ],
        )
    }

    fn line_column(&self, span: dz_span::Span) -> (u32, u32) {
        self.g.map.try_get(self.body.file).map_or((0, 0), |f| {
            let l = f.location(span.start as usize);
            (l.line, l.column)
        })
    }

    /// Text known when the program is built, as a `str`.
    fn str_value(&mut self, text: &str) -> Expr {
        let n = self.g.string_literal(text);
        Expr::raw(format!("dz_str_of({n}, {})", text.len()))
    }

    /// The Dazzle function this body is, as `#function` and a `SourceLocation` name it:
    /// `main`, `Counter::bump`, `Counter::Counter`, `Counter::drop`.
    fn function_name(&self) -> String {
        let name = |sym: SymbolId| self.g.res.symbol(sym).name.clone();
        match &self.body.owner {
            BodyOwner::Fn(sym) => name(*sym),
            BodyOwner::Method { owner, name: m } => format!("{}::{m}", name(*owner)),
            BodyOwner::Ctor { owner, .. } => format!("{0}::{0}", name(*owner)),
            BodyOwner::Drop(owner) => format!("{}::drop", name(*owner)),
            BodyOwner::Copy(owner) => format!("{}::copy", name(*owner)),
            BodyOwner::ImplMethod { imp, name: m } => {
                let t = self.g.table.impls()[*imp as usize].trait_ref.trait_sym;
                format!("{}::{m}", name(t))
            }
            _ => String::new(),
        }
    }

    fn field(&mut self, base: ExprId, index: usize) -> Expr {
        let bty = self.ty(base).clone();
        let through = matches!(bty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. });
        // A field of a value nothing holds (`holder().name`) is read from a temporary that is
        // dropped whole as the statement ends, not copied out of it and the rest forgotten.
        let b = if through { self.expr(base) } else { self.place(base) };
        let name = match bty.peeled() {
            Ty::Named { sym, .. } => match self.g.table.struct_sig(*sym) {
                Some(s) => s.fields.get(index).map(|f| field_name(&f.name)),
                None => None,
            },
            Ty::Variant(sym, vi, _) => match self.g.table.get(*sym) {
                Some(ItemSig::Union { variants, .. }) => {
                    variants.get(*vi).and_then(|v| v.fields.get(index)).map(|f| field_name(&f.name))
                }
                _ => None,
            },
            Ty::Builtin(_) => Some(builtin_field(&bty, index).to_owned()),
            _ => None,
        };
        let Some(name) = name else {
            return self.unsupported(format!("a field of {:?}", bty.peeled()));
        };
        let member = if through { b.arrow(name) } else { b.field(name) };
        // A C header's struct holds an array as C does, bare; the C output's `[N]T` is a
        // struct of one, laid out the same, so the member is read as one (spec §15.2).
        if let Ty::Named { sym, args } = bty.peeled() {
            if self.g.foreign_c_name(*sym).is_some() {
                if let Some(s) = self.g.table.struct_sig(*sym) {
                    let ft = self.g.table.field_types(*sym, args, &s.fields).get(index).cloned();
                    if let Some(ft @ Ty::Array { .. }) = ft {
                        let c = self.g.c_ty(&ft);
                        return Expr::Cast(format!("{c}*"), Box::new(member.addr())).deref();
                    }
                }
            }
        }
        member
    }

    fn index(&mut self, base: ExprId, index: ExprId) -> Expr {
        let bty = self.ty(base).clone();
        let b = self.expr(base);
        let i = self.expr(index);
        match bty.peeled_refs() {
            Ty::Array { len, .. } => {
                let arr = if matches!(bty, Ty::Ref { .. }) { b.deref() } else { b };
                let checked = Expr::call("dz_index", vec![i, Expr::raw(format!("{len}"))]);
                Expr::Index(Box::new(arr.field("v")), Box::new(checked))
            }
            Ty::Slice { .. } | Ty::ConstSlice(_) => {
                let s = if b.is_simple() { b } else { self.temp_of(bty.peeled_refs(), b) };
                let checked = Expr::call("dz_index", vec![i, s.clone().field("len")]);
                Expr::Index(Box::new(s.field("ptr")), Box::new(checked))
            }
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => Expr::Index(Box::new(b), Box::new(i)),
            other => {
                let what = format!("indexing {other:?}");
                self.unsupported(what)
            }
        }
    }

    fn binary(&mut self, op: BinaryOp, lhs: ExprId, rhs: ExprId, ty: &Ty) -> Expr {
        if matches!(op, BinaryOp::And | BinaryOp::Or) {
            let a = self.expr(lhs);
            let before = self.out.last().map_or(0, Vec::len);
            let b = self.expr(rhs);
            if self.out.last().map_or(0, Vec::len) == before {
                return Expr::binary(if op == BinaryOp::And { "&&" } else { "||" }, a, b);
            }
            // The right side lifted work: it may run only when the left side says so.
            let lifted: Vec<Stmt> = self.out.last_mut().unwrap().drain(before..).collect();
            let t = self.temp_of(&Ty::Bool, a);
            let mut then = lifted;
            then.push(Stmt::Assign { place: t.clone(), op: "=", value: b });
            let cond =
                if op == BinaryOp::And { t.clone() } else { Expr::Unary("!", Box::new(t.clone())) };
            self.push(Stmt::If { cond, then, els: Vec::new() });
            return t;
        }
        let vals = self.args_in_order(&[lhs, rhs]);
        let (a, lt) = self.referred(vals[0].clone(), self.ty(lhs).clone());
        let (b, rt) = self.referred(vals[1].clone(), self.ty(rhs).clone());
        // `2 == wielded` is `wielded == 2`: the optional's comparison wants it on the left.
        let (a, b, lt, rt, lhs, rhs) = if matches!(op, BinaryOp::Eq | BinaryOp::Ne)
            && matches!(rt.peeled_refs(), Ty::Optional(_))
            && !matches!(lt.peeled_refs(), Ty::Optional(_))
        {
            (b, a, rt, lt, rhs, lhs)
        } else {
            (a, b, lt, rt, lhs, rhs)
        };
        let peeled = lt.peeled_refs().clone();
        match op {
            BinaryOp::Eq
            | BinaryOp::Ne
            | BinaryOp::Lt
            | BinaryOp::Gt
            | BinaryOp::Le
            | BinaryOp::Ge => {
                let sym = match op {
                    BinaryOp::Eq => "==",
                    BinaryOp::Ne => "!=",
                    BinaryOp::Lt => "<",
                    BinaryOp::Gt => ">",
                    BinaryOp::Le => "<=",
                    _ => ">=",
                };
                match &peeled {
                    Ty::Str | Ty::ConstStr => {
                        let cmp = Expr::call("dz_str_cmp", vec![a, b]);
                        Expr::binary(sym, cmp, Expr::raw("0"))
                    }
                    // Two trait objects are the same when their objects are.
                    Ty::Ptr { .. } | Ty::OwnPtr { .. }
                        if self.g.trait_object(&peeled).is_some() =>
                    {
                        Expr::binary(sym, a.field("data"), b.field("data"))
                    }
                    Ty::Int(_)
                    | Ty::Float(_)
                    | Ty::Bool
                    | Ty::Char
                    | Ty::Ptr { .. }
                    | Ty::OwnPtr { .. }
                    | Ty::RawCStr => Expr::binary(sym, a, b),
                    Ty::Named { sym: s, .. } if self.g.is_enum(*s) => Expr::binary(sym, a, b),
                    Ty::Optional(inner)
                        if matches!(self.body.expr(rhs).kind, ExprKind::NoneOpt)
                            || matches!(self.body.expr(lhs).kind, ExprKind::NoneOpt) =>
                    {
                        let _ = inner;
                        let o = if matches!(self.body.expr(rhs).kind, ExprKind::NoneOpt) {
                            a
                        } else {
                            b
                        };
                        let has = o.field("has");
                        if op == BinaryOp::Eq {
                            Expr::Unary("!", Box::new(has))
                        } else {
                            has
                        }
                    }
                    // Two optionals of a plain value are equal when both are empty or both
                    // hold equal values (spec §5.6).
                    Ty::Optional(inner)
                        if matches!(op, BinaryOp::Eq | BinaryOp::Ne) && self.plain_eq(inner) =>
                    {
                        let b = self.coerce(b, &rt, &peeled);
                        let a = if a.is_simple() { a } else { self.temp_of(&peeled, a) };
                        let b = if b.is_simple() { b } else { self.temp_of(&peeled, b) };
                        let same_has =
                            Expr::binary("==", a.clone().field("has"), b.clone().field("has"));
                        let empty_or_same = Expr::binary(
                            "||",
                            Expr::Unary("!", Box::new(a.clone().field("has"))),
                            Expr::binary("==", a.field("value"), b.field("value")),
                        );
                        let eq = Expr::binary("&&", same_has, empty_or_same);
                        if op == BinaryOp::Eq {
                            eq
                        } else {
                            Expr::Unary("!", Box::new(eq))
                        }
                    }
                    other => {
                        let what = format!("comparing {other:?}");
                        self.unsupported(what)
                    }
                }
            }
            _ => self.arith(op, ty, a, b),
        }
    }

    /// Arithmetic on `ty`, wrapping as Dazzle's integers do (spec §5.1).
    fn arith(&mut self, op: BinaryOp, ty: &Ty, a: Expr, b: Expr) -> Expr {
        let sym = match op {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Rem => "%",
            BinaryOp::Shl => "<<",
            BinaryOp::Shr => ">>",
            BinaryOp::BitAnd => "&",
            BinaryOp::BitXor => "^",
            BinaryOp::BitOr => "|",
            _ => "?",
        };
        match ty {
            Ty::Int(i) => {
                let c = int_name(*i);
                match op {
                    BinaryOp::Div | BinaryOp::Rem => {
                        let f = format!(
                            "dz_{}_{}",
                            if op == BinaryOp::Div { "div" } else { "rem" },
                            i.name()
                        );
                        Expr::call(f, vec![a, b])
                    }
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul if i.is_signed() => {
                        let u = unsigned_of(*i);
                        Expr::cast(c, Expr::binary(sym, Expr::cast(u, a), Expr::cast(u, b)))
                    }
                    BinaryOp::Shl | BinaryOp::Shr => {
                        // The shift count is taken modulo the width, as on the machine.
                        let bits = int_bits(*i);
                        let count = Expr::binary(
                            "&",
                            Expr::cast("unsigned", b),
                            Expr::raw(format!("{}", bits - 1)),
                        );
                        if op == BinaryOp::Shl {
                            let u = unsigned_of(*i);
                            Expr::cast(c, Expr::binary("<<", Expr::cast(u, a), count))
                        } else {
                            Expr::cast(c, Expr::binary(">>", a, count))
                        }
                    }
                    _ => Expr::cast(c, Expr::binary(sym, a, b)),
                }
            }
            _ => Expr::binary(sym, a, b),
        }
    }

    /// `xs[a..b]`: a view of part of an array, a slice, a string or, inside `unsafe`, what a
    /// pointer points at (spec §5.3), with its bounds checked.
    fn slice_range(
        &mut self,
        base: ExprId,
        start: Option<ExprId>,
        end: Option<ExprId>,
        ty: &Ty,
    ) -> Expr {
        let bty = self.ty(base).clone();
        let b = self.expr(base);
        let usize_ty = Ty::Int(IntTy::Usize);
        let (data, len) = match bty.peeled_refs() {
            Ty::Array { len, .. } => {
                let arr = if matches!(bty, Ty::Ref { .. }) { b.deref() } else { b };
                let arr = if arr.is_simple() {
                    arr
                } else {
                    self.pointer_temp(bty.peeled_refs(), arr).deref()
                };
                (arr.field("v"), Some(Expr::raw(format!("{len}"))))
            }
            Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr => {
                let s = if b.is_simple() { b } else { self.temp_of(bty.peeled_refs(), b) };
                (s.clone().field("ptr"), Some(s.field("len")))
            }
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => (b, None),
            other => {
                let what = format!("a slice of {other:?}");
                return self.unsupported(what);
            }
        };
        let s = match start {
            Some(s) => {
                let v = self.expr(s);
                if v.is_simple() {
                    v
                } else {
                    self.temp_of(&usize_ty, v)
                }
            }
            None => Expr::raw("0"),
        };
        let e = match (end, &len) {
            (Some(e), _) => {
                let v = self.expr(e);
                if v.is_simple() {
                    v
                } else {
                    self.temp_of(&usize_ty, v)
                }
            }
            (None, Some(l)) => l.clone(),
            (None, None) => return self.unsupported("a slice of a pointer with no end"),
        };
        if let Some(l) = len {
            self.push(Stmt::Expr(Expr::call("dz_check_range", vec![s.clone(), e.clone(), l])));
        }
        let c = self.g.c_ty(ty);
        let ptr_c = match ty {
            Ty::Str | Ty::ConstStr => "const uint8_t*".to_owned(),
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => format!("{}*", self.g.c_ty(elem)),
            _ => "void*".to_owned(),
        };
        let ptr = Expr::cast(ptr_c, Expr::binary("+", data, s.clone()));
        Expr::Compound(c, vec![ptr, Expr::binary("-", e, s)])
    }

    fn cast(&mut self, v: Expr, from: &Ty, to: &Ty) -> Expr {
        // A pointer to an implementation, made a trait object (spec §7.6).
        if let Some(trait_sym) = self.g.trait_object(to) {
            if self.g.trait_object(from).is_some() {
                return v;
            }
            let concrete = from.peeled().clone();
            let handle = self.g.c_ty(to);
            if matches!(v, Expr::Raw(ref s) if s == "NULL") {
                return Expr::Compound(handle, vec![Expr::raw("NULL"), Expr::raw("NULL")]);
            }
            let vt = self.g.vtable(trait_sym, &concrete);
            let data = match from {
                Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. } => v,
                _ => v.addr(),
            };
            return Expr::Compound(
                handle,
                vec![Expr::cast("void*", data), Expr::raw(format!("&{vt}"))],
            );
        }
        let views =
            |t: &Ty| matches!(t, Ty::Str | Ty::ConstStr | Ty::Slice { .. } | Ty::ConstSlice(_));
        if views(from) && views(to) && self.g.mangle(from) != self.g.mangle(to) {
            // `str` and `[]u8` have the same layout and are two C types.
            let v = if v.is_simple() { v } else { self.temp_of(from, v) };
            let c = self.g.c_ty(to);
            let ptr_c = match to {
                Ty::Str | Ty::ConstStr => "const uint8_t*".to_owned(),
                Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => format!("{}*", self.g.c_ty(elem)),
                _ => "void*".to_owned(),
            };
            return Expr::Compound(
                c,
                vec![Expr::cast(ptr_c, v.clone().field("ptr")), v.field("len")],
            );
        }
        match (from, to) {
            (Ty::Str | Ty::ConstStr, Ty::Str | Ty::ConstStr) => v,
            // `c as str` (spec §5.3): the C string, measured; a null one is empty.
            (Ty::CStr | Ty::ConstCStr | Ty::RawCStr, Ty::Str | Ty::ConstStr) => {
                Expr::call("dz_cstr_as_str", vec![v])
            }
            (a, b) if views(a) && views(b) => v,
            (_, Ty::Int(_) | Ty::Float(_) | Ty::Char | Ty::Bool)
            | (_, Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::RawCStr | Ty::CStr | Ty::ConstCStr) => {
                let c = self.g.c_ty(to);
                Expr::cast(c, v)
            }
            (Ty::Ref { .. }, Ty::Ref { .. }) => v,
            _ if from == to => v,
            _ => {
                let what = format!("a conversion from {from:?} to {to:?}");
                self.unsupported(what)
            }
        }
    }

    fn type_query(&mut self, t: &Ty, query: hir::TypeQuery) -> Expr {
        let flag = |b: bool| Expr::raw(if b { "true" } else { "false" });
        match query {
            hir::TypeQuery::Size => {
                let c = self.g.c_ty(t);
                Expr::raw(format!("sizeof({c})"))
            }
            hir::TypeQuery::Align => {
                let c = self.g.c_ty(t);
                Expr::raw(format!("_Alignof({c})"))
            }
            hir::TypeQuery::IsTriviallyCopyable => flag(self.g.table.trivially_copyable(t)),
            hir::TypeQuery::IsRelocatable => flag(self.g.table.relocatable(t)),
            hir::TypeQuery::IsCopyable => flag(self.g.table.copyable(t)),
            hir::TypeQuery::HasDrop => flag(self.g.table.needs_drop(t)),
            hir::TypeQuery::Count => match t {
                Ty::Tuple(ts) => Expr::raw(format!("{}", ts.len())),
                _ => Expr::raw("1"),
            },
            hir::TypeQuery::Name => self.unsupported("the type query `name`"),
        }
    }

    fn struct_lit(&mut self, sym: SymbolId, fields: &[Option<ExprId>], ty: &Ty) -> Expr {
        let c = self.g.c_ty(ty);
        let args = match ty {
            Ty::Named { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let Some(sig) = self.g.table.struct_sig(sym) else {
            return self.unsupported("a literal of a type that is not a struct");
        };
        let names: Vec<String> = sig.fields.iter().map(|f| field_name(&f.name)).collect();
        let field_tys = self.g.table.field_types(sym, &args, &sig.fields);
        let given: Vec<ExprId> = fields.iter().flatten().copied().collect();
        let mut vals = self.as_written(&given).into_iter();
        let mut parts = Vec::new();
        // A C header's struct leaves the fields a literal does not name to C, which makes
        // them zero (spec §15.2).
        let foreign = self.g.foreign_c_name(sym).is_some();
        for (i, f) in fields.iter().enumerate() {
            let v = match f {
                Some(e) => {
                    let v = vals.next().unwrap_or(Expr::raw("0"));
                    let et = self.ty(*e).clone();
                    self.coerce(v, &et, &field_tys[i])
                }
                None if foreign => continue,
                None => self.g.field_default(sym, &args, i),
            };
            parts.push(Expr::raw(format!(".{} = {}", names[i], v.text())));
        }
        if self.g.is_poly(sym) {
            let table = self.g.poly_table(sym, &args);
            parts.push(Expr::raw(format!(".dz_vt = &{table}")));
        }
        Expr::Compound(c, parts)
    }

    /// The values of a literal's fields, given in declaration order, evaluated in the order
    /// they are written (`Point{ y: say(1), x: say(2) }` says 1 first), and returned in
    /// declaration order.
    fn as_written(&mut self, given: &[ExprId]) -> Vec<Expr> {
        let mut order: Vec<usize> = (0..given.len()).collect();
        order.sort_by_key(|&i| self.body.expr(given[i]).span.start);
        let written: Vec<ExprId> = order.iter().map(|&i| given[i]).collect();
        let vals = self.args_in_order(&written);
        let vals = self.settle_typed(&written, vals);
        let mut out: Vec<Option<Expr>> = vec![None; given.len()];
        for (k, v) in order.into_iter().zip(vals) {
            out[k] = Some(v);
        }
        out.into_iter().map(|v| v.unwrap_or(Expr::raw("0"))).collect()
    }

    /// Values printed inside one C expression whose operands' order C leaves open (a
    /// compound literal): when more than one has effects, each is put in a local first, in
    /// order.
    fn settle_typed(&mut self, ids: &[ExprId], vals: Vec<Expr>) -> Vec<Expr> {
        let effects = vals.iter().filter(|v| !v.is_simple()).count();
        if effects < 2 {
            return vals;
        }
        ids.iter()
            .zip(vals)
            .map(|(&id, v)| {
                if v.is_simple() {
                    v
                } else {
                    let t = self.ty(id).clone();
                    self.temp_of(&t, v)
                }
            })
            .collect()
    }

    fn union_lit(
        &mut self,
        owner: SymbolId,
        index: usize,
        payload: &[Option<ExprId>],
        ty: &Ty,
    ) -> Expr {
        let c = self.g.c_ty(ty);
        let args = match ty {
            Ty::Named { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let Some(ItemSig::Union { variants, .. }) = self.g.table.get(owner) else {
            return self.unsupported("a variant of a type that is not a union");
        };
        let Some(v) = variants.get(index) else { return self.unsupported("a union variant") };
        // A bare variant's payload is the fields of the struct it carries, built whole.
        if let Some(carried) = v.carries {
            let value = self.struct_lit(carried, payload, &Ty::plain(carried));
            return Expr::Compound(
                c,
                vec![
                    Expr::raw(format!(".tag = {index}")),
                    Expr::raw(format!(".u.v{index} = {}", value.text())),
                ],
            );
        }
        let names: Vec<String> = v.fields.iter().map(|f| field_name(&f.name)).collect();
        let v = v.clone();
        let field_tys = self.g.table.payload_types(owner, &args, &v);
        let given: Vec<ExprId> = payload.iter().flatten().copied().collect();
        let mut vals = self.as_written(&given).into_iter();
        let mut parts = vec![Expr::raw(format!(".tag = {index}"))];
        for (i, f) in payload.iter().enumerate() {
            let v = match f {
                Some(e) => {
                    let v = vals.next().unwrap_or(Expr::raw("0"));
                    let et = self.ty(*e).clone();
                    match field_tys.get(i) {
                        Some(ft) => self.coerce(v, &et, ft),
                        None => v,
                    }
                }
                None => self.g.payload_default(owner, &args, index, i),
            };
            parts.push(Expr::raw(format!(".u.v{index}.{} = {}", names[i], v.text())));
        }
        Expr::Compound(c, parts)
    }

    fn builtin(&mut self, name: &str, args: &[ExprId], span: dz_span::Span) -> Expr {
        // `construct(dst, v)`, `destroy(x)` and `move_out(x)` work on storage: their first
        // argument is a place (spec §14.3).
        if matches!(name, "construct" | "destroy" | "move_out") {
            let Some(&first) = args.first() else {
                return self.unsupported("a builtin with no argument");
            };
            let ty = self.ty(first).clone();
            let place = self.place(first);
            let place = if place.is_simple() || matches!(place, Expr::Index(..)) {
                place
            } else {
                self.pointer_temp(&ty, place).deref()
            };
            match name {
                "construct" => {
                    let v = match args.get(1) {
                        Some(&v) => self.expr(v),
                        None => self.g.default_value(&ty),
                    };
                    self.push(Stmt::Assign { place, op: "=", value: v });
                    return Expr::raw("0");
                }
                "destroy" => {
                    if let Some(glue) = self.g.drop_glue(&ty) {
                        self.push(Stmt::Expr(Expr::call(glue, vec![place.addr()])));
                    }
                    return Expr::raw("0");
                }
                _ => {
                    // The value leaves the storage, which is left raw.
                    return self.temp_of(&ty, place);
                }
            }
        }
        let vals = self.args_in_order(args);
        match name {
            // A `SourceLocation` given after the message is where the panic says it
            // happened: `assert` passes its caller's (spec §9.8, §12.7).
            "panic" => {
                let mut vals = vals.into_iter();
                let msg = vals.next().unwrap_or(Expr::raw("dz_str_of(\"\", 0)"));
                let loc = match vals.next() {
                    Some(loc) => loc,
                    None => self.location(span),
                };
                Expr::call("dz_panic_str", vec![msg, loc])
            }
            "unreachable" => Expr::call("dz_unreachable", vec![]),
            "memcpy" | "memmove" => {
                // The two places are raw pointers: a `&str` or `&[]T` given for one is the
                // view's own address, not the view (spec §5.2).
                let tys: Vec<Ty> = args.iter().map(|a| self.ty(*a).clone()).collect();
                let vals = vals
                    .into_iter()
                    .zip(tys)
                    .map(|(v, t)| match &t {
                        Ty::Ref { inner, .. } if is_view(inner) => {
                            if is_lvalue(&v) {
                                v.addr()
                            } else {
                                self.temp_of(&t, v).addr()
                            }
                        }
                        _ => v,
                    })
                    .collect();
                Expr::call(name.to_owned(), vals)
            }
            "blackbox" => vals.into_iter().next().unwrap_or(Expr::raw("0")),
            // The size and alignment of what a pointer points at, as it was made (`Box`,
            // D-0104): a trait object's are in its table; anything else is its own type.
            "dyn_sizeof" | "dyn_alignof" => {
                let Some(&first) = args.first() else {
                    return self.unsupported("a builtin with no argument");
                };
                let pt = self.ty(first).clone();
                let v = vals.into_iter().next().unwrap_or(Expr::raw("0"));
                let size = name == "dyn_sizeof";
                if self.g.trait_object(&pt).is_some() {
                    return v.field("vt").arrow(if size { "dz_size" } else { "dz_align" });
                }
                let target = pointee(&pt).clone();
                // A polymorphic struct's is the size of the type it was made as, which its
                // table holds (spec §7.3, D-0104).
                if let Ty::Named { sym, .. } = &target {
                    if self.g.is_poly(*sym) {
                        let v = if v.is_simple() { v } else { self.temp_of(&pt, v) };
                        let head =
                            Expr::Cast("const dz_ptable_head*".into(), Box::new(v.arrow("dz_vt")));
                        return head.arrow(if size { "dz_size" } else { "dz_align" });
                    }
                }
                let c = self.g.c_ty(&target);
                Expr::raw(if size { format!("sizeof({c})") } else { format!("_Alignof({c})") })
            }
            // `error(code?, fmt, args…)`: the code is optional and comes first (spec §9.1).
            "error" => {
                let loc = self.location(span);
                let tys: Vec<Ty> = args.iter().map(|a| self.ty(*a).clone()).collect();
                let has_code = args.len() > 1
                    && tys
                        .first()
                        .is_some_and(|t| t.is_integral() || matches!(t, Ty::Named { .. }));
                let mut vals = vals.into_iter();
                let mut tys = tys.into_iter();
                let code = if has_code {
                    tys.next();
                    Expr::cast("uint32_t", vals.next().unwrap_or(Expr::raw("0")))
                } else {
                    Expr::raw("0u")
                };
                tys.next();
                let fmt = vals.next().unwrap_or(Expr::raw("dz_str_of(\"\", 0)"));
                let mut fa = Vec::new();
                for (v, t) in vals.zip(tys) {
                    let (v, t) = self.referred(v, t);
                    // A signed integer carries its own width's bits too, for `{:x}`.
                    if let Ty::Int(i) = &t {
                        if i.is_signed() {
                            let u = unsigned_of(*i);
                            fa.push(Expr::call("dz_fa_ib", vec![v, Expr::raw(u)]));
                            continue;
                        }
                    }
                    let f = match &t {
                        Ty::Int(i) if !i.is_signed() => "dz_fa_u",
                        Ty::Int(_) | Ty::IntLit => "dz_fa_i",
                        Ty::Ptr { .. } | Ty::OwnPtr { .. } => "dz_fa_p",
                        Ty::Float(dz_hir::ty::FloatTy::F32) => "dz_fa_f32",
                        Ty::Float(_) | Ty::FloatLit => "dz_fa_f64",
                        Ty::Str | Ty::ConstStr => "dz_fa_s",
                        Ty::Char => "dz_fa_c",
                        Ty::Bool => "dz_fa_b",
                        Ty::Named { sym, .. } if self.g.is_enum(*sym) => "dz_fa_i",
                        other => {
                            return self
                                .unsupported(format!("an `error(...)` argument of {other:?}"))
                        }
                    };
                    fa.push(Expr::call(f, vec![v]));
                }
                let n = fa.len();
                let list = if n == 0 {
                    Expr::raw("NULL")
                } else {
                    Expr::Compound(format!("dz_fmt_arg[{n}]"), fa)
                };
                Expr::call("dz_make_error", vec![code, loc, fmt, Expr::raw(format!("{n}")), list])
            }
            // `str::from_utf8(bytes)`: the bytes as text when they are UTF-8 (spec §5.3).
            "str_from_utf8" => {
                let Some(&first) = args.first() else {
                    return self.unsupported("`str_from_utf8` with no argument");
                };
                let st = self.ty(first).clone();
                let v = vals.into_iter().next().unwrap_or(Expr::raw("0"));
                let v = if v.is_simple() { v } else { self.temp_of(&st, v) };
                let opt = self.g.c_ty(&Ty::Optional(std::rc::Rc::new(Ty::Str)));
                let ptr = v.clone().field("ptr");
                let len = v.field("len");
                Expr::Compound(
                    opt,
                    vec![
                        Expr::call("dz_utf8_valid", vec![ptr.clone(), len.clone()]),
                        Expr::call("dz_str_bytes", vec![ptr, len]),
                    ],
                )
            }
            other => self.unsupported(format!("the builtin `{other}`")),
        }
    }

    // --- calls -------------------------------------------------------------------------------

    fn call(&mut self, _e: ExprId, callee: &hir::Callee, args: &[ExprId], ty: &Ty) -> Expr {
        use hir::Callee as C;
        let (fname, recv, callee_body): (Option<String>, Option<ExprId>, Option<Body>) =
            match callee {
                C::Fn { sym, type_args } => {
                    let f = self.g.fn_name(*sym, type_args);
                    let b = self.g.fn_body(*sym, type_args);
                    (f, None, b)
                }
                C::Ctor { owner, index } => {
                    let oargs = match ty {
                        Ty::Named { args, .. } => args.clone(),
                        _ => Vec::new(),
                    };
                    let member = BodyOwner::Ctor { owner: *owner, index: *index };
                    let f = self.g.member_name(*owner, &oargs, &member, &format!("new{index}"));
                    let b = self.g.member_body(*owner, &oargs, &member);
                    (f, None, b)
                }
                C::Method { recv, owner, name, method_args } => {
                    // Through a reference, a `virtual` method is the object's own, read from
                    // its table (spec §7.3). On a value the type is known, and the call is
                    // the type's own.
                    let virtual_call = self.g.table.struct_sig(*owner).is_some_and(|s| {
                        s.methods.get(name).is_some_and(|m| m.dispatch != dz_ast::Dispatch::Static)
                    });
                    if virtual_call {
                        if let Some(object) = self.object_pointer(*recv) {
                            return self.virtual_call(object, name, args, ty);
                        }
                    }
                    let recv_ty = self.ty(*recv).peeled().clone();
                    let is_trait = self.g.res.symbol(*owner).kind == SymbolKind::Trait;
                    if is_trait && self.dyn_handle_of(*recv).is_some() {
                        return self.dyn_call(*recv, *owner, name, args);
                    }
                    if is_trait {
                        if let Some(v) = self.primitive_trait_call(*recv, &recv_ty, name, args) {
                            return v;
                        }
                    }
                    if is_trait && matches!(recv_ty, Ty::Int(_) | Ty::Float(_)) {
                        // `std`'s number traits and the operators on a number (spec §14.4).
                        let r = self.expr(*recv);
                        let r =
                            if matches!(self.ty(*recv), Ty::Ref { .. }) { r.deref() } else { r };
                        let mut operands = vec![r];
                        operands.extend(self.args_in_order(args));
                        if let Some(op) = operator_method(name) {
                            if operands.len() == 2 {
                                let b = operands.pop().unwrap();
                                let a = operands.pop().unwrap();
                                let b = if matches!(
                                    args.first().map(|a| self.ty(*a)),
                                    Some(Ty::Ref { .. })
                                ) {
                                    b.deref()
                                } else {
                                    b
                                };
                                return match op {
                                    BinaryOp::Eq => Expr::binary("==", a, b),
                                    BinaryOp::Ne => Expr::binary("!=", a, b),
                                    BinaryOp::Lt => Expr::binary("<", a, b),
                                    BinaryOp::Le => Expr::binary("<=", a, b),
                                    BinaryOp::Gt => Expr::binary(">", a, b),
                                    BinaryOp::Ge => Expr::binary(">=", a, b),
                                    _ => self.arith(op, &recv_ty, a, b),
                                };
                            }
                        }
                        if let Some(c) = self.g.num_call(name, &recv_ty, operands) {
                            return c;
                        }
                    }
                    if is_trait {
                        let arg = args.first().map(|a| self.ty(*a).clone());
                        match self.g.table.resolve_impl(
                            *owner,
                            &recv_ty,
                            name,
                            arg.as_ref(),
                            Some(ty),
                        ) {
                            Some((imp, map)) => {
                                let f = self.g.impl_fn_name(imp, &map, name, method_args);
                                let b = f.as_ref().and_then(|f| self.g.requested_body(f));
                                (f, Some(*recv), b)
                            }
                            None => {
                                let what = format!(
                                    "a call of `{name}` on {}, whose implementation the prototype cannot find",
                                    self.g.mangle(&recv_ty)
                                );
                                return self.unsupported(what);
                            }
                        }
                    } else {
                        let oargs = match &recv_ty {
                            Ty::Named { sym, args } if sym == owner => args.clone(),
                            Ty::Named { sym, args } => self.g.table.args_as(*sym, args, *owner),
                            _ => Vec::new(),
                        };
                        let (f, b) = if method_args.is_empty() {
                            let member = BodyOwner::Method { owner: *owner, name: name.clone() };
                            let f = self.g.member_name(*owner, &oargs, &member, &sanitize(name));
                            let b = self.g.member_body(*owner, &oargs, &member);
                            (f, b)
                        } else {
                            let f = self.g.method_instance_name(*owner, &oargs, name, method_args);
                            let b = f.as_ref().and_then(|f| self.g.requested_body(f));
                            (f, b)
                        };
                        (f, Some(*recv), b)
                    }
                }
                C::Assoc { owner, type_args, name, method_args } => {
                    let (f, b) = if method_args.is_empty() {
                        let member = BodyOwner::Method { owner: *owner, name: name.clone() };
                        let f = self.g.member_name(*owner, type_args, &member, &sanitize(name));
                        let b = self.g.member_body(*owner, type_args, &member);
                        (f, b)
                    } else {
                        let f = self.g.method_instance_name(*owner, type_args, name, method_args);
                        let b = f.as_ref().and_then(|f| self.g.requested_body(f));
                        (f, b)
                    };
                    (f, None, b)
                }
                // `Kind::from_value(n)`: an enum's `Enum` has no implementation; it is made
                // per enum, as the C++ build's (D-0130).
                C::TraitFn { trait_sym, self_ty, name, .. }
                    if self.g.table.is_dazzle_enum(self_ty)
                        && self.g.table.prelude_names_of(*trait_sym) == Some("Enum") =>
                {
                    let Some(f) = self.g.enum_fn(self_ty, name) else {
                        return self.unsupported(format!("`Enum::{name}`"));
                    };
                    let vals = self.args_in_order(args);
                    return Expr::call(f, vals);
                }
                C::TraitFn { trait_sym, self_ty, name, method_args } => {
                    let arg = args.first().map(|a| self.ty(*a).clone());
                    match self.g.table.resolve_impl(
                        *trait_sym,
                        self_ty,
                        name,
                        arg.as_ref(),
                        Some(ty),
                    ) {
                        Some((imp, map)) => {
                            let f = self.g.impl_fn_name(imp, &map, name, method_args);
                            let b = f.as_ref().and_then(|f| self.g.requested_body(f));
                            (f, None, b)
                        }
                        None => {
                            return self
                                .unsupported(format!("`{name}` on a type with no implementation"))
                        }
                    }
                }
                // `Base::m(self)`: the base's own body, called as written whatever the object
                // is (spec §7.3, 18.32).
                C::BaseMethod { recv, owner, name } => {
                    let owner = self.g.table.method_owner(*owner, name).unwrap_or(*owner);
                    let oargs = match self.ty(*recv).peeled() {
                        Ty::Named { sym, args } => self.g.table.args_as(*sym, args, owner),
                        _ => Vec::new(),
                    };
                    let member = BodyOwner::Method { owner, name: name.clone() };
                    let f = self.g.member_name(owner, &oargs, &member, &sanitize(name));
                    let b = self.g.member_body(owner, &oargs, &member);
                    (f, Some(*recv), b)
                }
                C::Value(f) => {
                    let f = *f;
                    let fv = self.expr(f);
                    let vals = self.args_in_order(args);
                    return Expr::CallPtr(Box::new(fv), vals);
                }
            };
        let Some(fname) = fname else {
            let what = match callee {
                C::Fn { sym, .. } => {
                    let s = self.g.res.symbol(*sym);
                    format!("`{}` of module `{}`", s.name, self.g.ws.module(s.module).name)
                }
                C::Method { name, .. } | C::Assoc { name, .. } | C::TraitFn { name, .. } => {
                    format!("`{name}`")
                }
                _ => format!("{callee:?}").chars().take(120).collect(),
            };
            return self
                .unsupported(format!("a call of {what}, whose body the prototype cannot find"));
        };
        let mut vals = Vec::new();
        if let Some(r) = recv {
            // The receiver: by pointer when the method takes `&self` or `&mut self`.
            let by_ref = callee_body.as_ref().map(self_behind_pointer);
            let rv = match by_ref {
                // A method called through a pointer is given the pointer (spec §5.2).
                Some(true) if matches!(self.ty(r), Ty::Ptr { .. } | Ty::OwnPtr { .. }) => {
                    self.expr(r)
                }
                Some(true) => self.pointer_to(r),
                _ => {
                    let rt = self.ty(r).clone();
                    let v = self.expr(r);
                    if matches!(rt, Ty::Ref { .. })
                        && !matches!(rt.peeled_refs(), Ty::Slice { .. } | Ty::Str | Ty::ConstStr)
                    {
                        v.deref()
                    } else {
                        v
                    }
                }
            };
            vals.push(rv);
        }
        if !args.is_empty() && !vals.is_empty() {
            let r = vals.pop().unwrap();
            let r = if r.is_simple() {
                r
            } else {
                // The receiver is evaluated before the arguments.
                let rt = self.ty(recv.unwrap()).clone();
                let by_ref = callee_body.as_ref().is_some_and(self_behind_pointer);
                let rc = if by_ref {
                    format!("{}*", self.g.c_ty(rt.peeled()))
                } else {
                    self.g.c_ty(&rt)
                };
                let name = self.fresh("recv");
                self.push(Stmt::Decl { ty: rc, name: name.clone(), init: Some(r) });
                Expr::raw(name)
            };
            vals.push(r);
        }
        // A base's method called on a derived struct takes the base's pointer (spec §7.3).
        if let (Some(rid), Some(b)) = (recv, &callee_body) {
            if self_behind_pointer(b) && !vals.is_empty() {
                let want = b.params.first().map(|p| b.local(*p).ty.peeled_refs().clone());
                let have = self.ty(rid).peeled().clone();
                if let Some(want @ Ty::Named { .. }) = want {
                    if matches!(have, Ty::Named { .. })
                        && self.g.mangle(&want) != self.g.mangle(&have)
                        && self.g.trait_object(&want).is_none()
                    {
                        let r = vals.pop().unwrap();
                        let c = format!("{}*", self.g.c_ty(&want));
                        vals.push(Expr::Cast(c, Box::new(r)));
                    }
                }
            }
        }
        // A trait method's defaults are the trait's where the implementation writes none of
        // its own (spec §7.6).
        let trait_defaults = match callee {
            C::Method { owner, name, .. }
                if self.g.res.symbol(*owner).kind == SymbolKind::Trait =>
            {
                Some((*owner, name.clone()))
            }
            C::TraitFn { trait_sym, name, .. } => Some((*trait_sym, name.clone())),
            _ => None,
        }
        .and_then(|(owner, name)| {
            let b = self
                .g
                .hir
                .find(&BodyOwner::TraitDefaults { owner, name: name.clone() })
                .or_else(|| self.g.hir.find(&BodyOwner::Method { owner, name: name.clone() }))
                .cloned()?;
            let tname = self.g.mangle(&Ty::Named { sym: owner, args: Vec::new() });
            Some((b, format!("{tname}__{}", sanitize(&name))))
        });
        let outer = self.call_defaults.replace(CallDefaults {
            callee: callee_body.clone().map(|b| (b, fname.clone())),
            from_trait: trait_defaults.clone(),
        });
        let given = self.args_in_order(args);
        self.call_defaults = outer;
        // Each argument as its parameter's type wants it.
        let param_tys: Vec<Ty> = match &callee_body {
            Some(b) => {
                let ctor_self = matches!(b.owner, BodyOwner::Ctor { .. })
                    && b.params.first().is_some_and(|p| b.local(*p).name == "self");
                let skip = usize::from(recv.is_some()) + usize::from(ctor_self);
                b.params.iter().skip(skip).map(|p| b.local(*p).ty.clone()).collect()
            }
            None => Vec::new(),
        };
        for (i, v) in given.into_iter().enumerate() {
            let v = match (param_tys.get(i), args.get(i)) {
                (Some(pt), Some(a)) => {
                    let at = self.ty(*a).clone();
                    self.coerce(v, &at, pt)
                }
                _ => v,
            };
            vals.push(v);
        }
        // Arguments left out take the callee's defaults, written here (spec §7.2).
        if let Some(b) = &callee_body {
            let first = if recv.is_some() { 1 } else { 0 };
            let skip_self_ctor = matches!(b.owner, BodyOwner::Ctor { .. })
                && b.params.first().is_some_and(|p| b.local(*p).name == "self");
            let first = first + usize::from(skip_self_ctor);
            let wanted = b.params.len().saturating_sub(first);
            for i in args.len()..wanted {
                match b.param_defaults.get(i).copied().flatten() {
                    Some(d) => {
                        let v = self.default_arg(b, d, &format!("{fname}__default{i}"));
                        vals.push(v);
                    }
                    None => match &trait_defaults {
                        Some((tb, tname))
                            if tb.param_defaults.get(i).copied().flatten().is_some() =>
                        {
                            let d = tb.param_defaults[i].unwrap();
                            let v = self.default_arg(tb, d, &format!("{tname}__default{i}"));
                            vals.push(v);
                        }
                        _ => vals.push(self.unsupported("a call missing an argument")),
                    },
                }
            }
        }
        // A variadic C function of `printf`'s kind takes its text after a `"%s"` format, so
        // a `%` in the text is printed rather than read (spec §15.2, T-0008).
        if let C::Fn { sym, .. } = callee {
            // An imported parameter's own C spelling, where Dazzle's pointer is another C
            // type: `char *` for a `^mut i8` (spec §15.2).
            if let Some(ItemSig::Fn(sig)) = self.g.table.get(*sym) {
                for (v, p) in vals.iter_mut().zip(&sig.params) {
                    if let Some(c) = &p.c_cast {
                        if !c.contains("::") {
                            *v = Expr::Cast(c.clone(), Box::new(v.clone()));
                        }
                    }
                }
            }
            if self.g.table.printf_fns.contains(sym) && !vals.is_empty() {
                vals.insert(vals.len() - 1, Expr::raw("\"%s\""));
            }
        }
        let call = Expr::call(fname, vals);
        // `xs[i]` on a container is its `index`, which lends `&T`; the checker types the
        // call as the `T` it reads (spec §7.7).
        let lends = callee_body.as_ref().is_some_and(|b| matches!(&b.ret, Ty::Ref { inner, .. } if !matches!(**inner, Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr)));
        if lends
            && !matches!(ty, Ty::Ref { .. })
            && self.g.trait_object(&callee_body.as_ref().unwrap().ret).is_none()
        {
            return call.deref();
        }
        call
    }

    /// The pointer a polymorphic receiver is read through, when it is one: the receiver
    /// itself when it is a reference or a pointer, or the pointer it dereferences. `None`
    /// for a value, whose type is the one it was made as.
    fn object_pointer(&self, recv: ExprId) -> Option<ExprId> {
        let pointer = |t: &Ty| {
            matches!(t, Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. }
                if matches!(&**inner, Ty::Named { .. }))
        };
        if pointer(self.ty(recv)) {
            return Some(recv);
        }
        match self.body.expr(recv).kind {
            ExprKind::Deref(inner) if pointer(self.ty(inner)) => Some(inner),
            // A method's `self` is typed as the value, and is a pointer in C.
            ExprKind::Local(l)
                if self.body.local(l).name == "self"
                    && self.body.local(l).kind == dz_hir::LocalKind::Param
                    && self_behind_pointer(self.body)
                    && matches!(self.ty(recv), Ty::Named { .. }) =>
            {
                Some(recv)
            }
            _ => None,
        }
    }

    /// `p.m(args)` for a `virtual` `m` through pointer `p`: the slot of `p`'s table, read
    /// by the table type of the struct `p` points at (spec §7.3).
    fn virtual_call(&mut self, object: ExprId, name: &str, args: &[ExprId], ty: &Ty) -> Expr {
        let pty = self.ty(object).clone();
        let Ty::Named { sym, args: targs } = pty.peeled_refs().clone() else {
            return self.unsupported("a `virtual` call on a type that is not a struct");
        };
        let Some(decl) =
            self.g.poly_slots(sym).into_iter().find(|(_, k)| k == name).map(|(d, _)| d)
        else {
            return self.unsupported(format!("the slot of `virtual` method `{name}`"));
        };
        let Some((ret, params)) = self.g.poly_slot_types(sym, &targs, decl, name) else {
            return self.unsupported(format!("the signature of `virtual` method `{name}`"));
        };
        if args.len() < params.len() {
            return self.unsupported("a `virtual` call leaving an argument to its default");
        }
        let table = self.g.poly_table_type(sym, &targs);
        let p = if matches!(pty, Ty::Named { .. }) {
            self.pointer_to(object)
        } else {
            self.expr(object)
        };
        let p = if p.is_simple() { p } else { self.temp_of(&pty, p) };
        let mut vals = vec![p.clone()];
        let given = self.args_in_order(args);
        for ((v, &a), want) in given.into_iter().zip(args).zip(&params) {
            let at = self.ty(a).clone();
            vals.push(self.coerce(v, &at, want));
        }
        let slot =
            Expr::Cast(format!("const {table}*"), Box::new(p.arrow("dz_vt"))).arrow(sanitize(name));
        let call = Expr::CallPtr(Box::new(slot), vals);
        // A method that lends `&T` read as the `T` it lends, as `call` does.
        let lends = matches!(&ret, Ty::Ref { inner, .. } if !matches!(**inner, Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr));
        if lends && !matches!(ty, Ty::Ref { .. }) && self.g.trait_object(&ret).is_none() {
            return call.deref();
        }
        call
    }

    /// The trait object a receiver is read through: the receiver itself when it is a
    /// handle, or the handle it dereferences.
    fn dyn_handle_of(&self, recv: ExprId) -> Option<ExprId> {
        if self.g.trait_object(self.ty(recv)).is_some() {
            return Some(recv);
        }
        if let ExprKind::Deref(inner) = self.body.expr(recv).kind {
            if self.g.trait_object(self.ty(inner)).is_some() {
                return Some(inner);
            }
        }
        None
    }

    /// `h.m(args)` through trait object `h`: its table's slot, given the object.
    fn dyn_call(&mut self, recv: ExprId, trait_sym: SymbolId, name: &str, args: &[ExprId]) -> Expr {
        let handle = self.dyn_handle_of(recv).expect("a trait object receiver");
        let hty = self.ty(handle).clone();
        let h = self.expr(handle);
        let h = if h.is_simple() { h } else { self.temp_of(&hty, h) };
        let mut vals = vec![h.clone().field("data")];
        vals.extend(self.args_in_order(args));
        // Arguments left out take the trait's defaults (spec §7.6).
        let defaults = self
            .g
            .hir
            .find(&BodyOwner::TraitDefaults { owner: trait_sym, name: name.to_owned() })
            .cloned();
        let wanted = self
            .g
            .trait_slots(trait_sym)
            .into_iter()
            .find(|(m, _)| m == name)
            .map_or(args.len(), |(_, s)| s.params.len());
        if let Some(b) = defaults {
            for i in args.len()..wanted {
                match b.param_defaults.get(i).copied().flatten() {
                    Some(d) => {
                        let tname = self.g.mangle(&Ty::Named { sym: trait_sym, args: Vec::new() });
                        let at = format!("{tname}__{}__default{i}", sanitize(name));
                        let v = self.default_arg(&b, d, &at);
                        vals.push(v);
                    }
                    None => {
                        let what = format!("a call of `{name}` through a trait object missing argument {i} (defaults has {} params, wants {wanted})", b.params.len());
                        vals.push(self.unsupported(what));
                    }
                }
            }
        }
        let slot = h.field("vt").arrow(sanitize(name));
        Expr::CallPtr(Box::new(slot), vals)
    }

    /// A parameter's default, written at the call (spec §7.2): a literal or `#location` in
    /// place, anything else through a function of its own, named `fn_name`, which computes
    /// it from the callee's body as the callee's instance writes it.
    fn default_arg(&mut self, callee: &Body, d: ExprId, fn_name: &str) -> Expr {
        let ex = callee.expr(d);
        match &ex.kind {
            // An intrinsic names where the call is, not where the default is written
            // (spec §12.7).
            ExprKind::Intrinsic { name, args } if args.is_empty() => {
                let span = self.call_span.unwrap_or(self.body.span);
                match name.as_str() {
                    "location" => self.location(span),
                    "line" | "column" => {
                        let (line, col) = self.line_column(span);
                        Expr::raw(format!("{}u", if name == "line" { line } else { col }))
                    }
                    "file" => {
                        let f = self.file_name.clone();
                        self.str_value(&f)
                    }
                    "function" => {
                        let f = self.function_name();
                        self.str_value(&f)
                    }
                    "module" => {
                        let m = self.g.res.module_of_file(self.body.file).unwrap_or(self.g.ws.root);
                        let m = self.g.ws.module(m).name.clone();
                        self.str_value(&m)
                    }
                    "placement" => match self.g.res.lookup(self.g.res.prelude, "Allocators") {
                        Some(sym) => self.assoc_const(sym, "Global", &ex.ty),
                        None => self.unsupported("`#placement` with no `Allocators`"),
                    },
                    other => self.unsupported(format!("`#{other}` as a default")),
                }
            }
            ExprKind::Int(v) => int_literal(*v, &ex.ty),
            ExprKind::Float(v) => float_literal(*v, &ex.ty),
            ExprKind::Bool(b) => Expr::raw(if *b { "true" } else { "false" }),
            ExprKind::Str(s) => {
                let n = self.g.string_literal(s);
                Expr::raw(format!("dz_str_of({n}, {})", s.len()))
            }
            ExprKind::NoneOpt => {
                let c = self.g.c_ty(&ex.ty);
                Expr::Compound(c, vec![Expr::raw("false")])
            }
            ExprKind::Null => Expr::raw("NULL"),
            _ => {
                if !self.g.value_fns.contains(fn_name) {
                    self.g.value_fns.insert(fn_name.to_owned());
                    let body = default_body(callee, d);
                    self.g.request(fn_name.to_owned(), &body);
                }
                Expr::call(fn_name.to_owned(), vec![])
            }
        }
    }

    // `out_loop_labels` carries a loop's labels out of the closure that lowered its body.
}

/// A body whose value is expression `d` of `callee`: a copy with no parameters, whose root
/// is a block of `d` alone, for a default argument computed by a function of its own.
fn default_body(callee: &Body, d: ExprId) -> Body {
    let mut b = callee.clone();
    b.params.clear();
    b.param_defaults.clear();
    b.fallible = false;
    let span = b.expr(d).span;
    let stmt = hir::StmtId(b.stmts.len() as u32);
    b.stmts.push(hir::Stmt { span, kind: StmtKind::Expr(d) });
    let block = BlockId(b.blocks.len() as u32);
    b.blocks.push(hir::Block { span, stmts: vec![stmt] });
    b.root = block;
    b.ret = b.expr(d).ty.clone();
    b
}

/// Is `e` something C can take the address of?
/// The type of a value body's value (a constant's, a static's, a default's): its root
/// block's last expression.
pub fn body_value_ty(body: &Body) -> Ty {
    let block = body.block(body.root);
    match block.stmts.last().map(|s| &body.stmt(*s).kind) {
        Some(StmtKind::Expr(e)) => body.expr(*e).ty.clone(),
        _ => Ty::Void,
    }
}

/// Does `body` take its receiver by pointer? Every method does: `self` is always `&self` or
/// `&mut self` (spec §7.3), though the checker types it as the value itself, the object the
/// method runs on, which C++ calls `this`. A constructor's `self` is its own local.
pub fn self_behind_pointer(body: &Body) -> bool {
    match body.params.first().map(|p| body.local(*p)) {
        Some(l) if matches!(l.ty, Ty::Ref { .. }) => true,
        Some(l) => {
            l.name == "self"
                && l.kind == dz_hir::LocalKind::Param
                && !matches!(body.owner, BodyOwner::Ctor { .. })
        }
        None => false,
    }
}

/// Is a reference to `t` the view itself in C (`&str`, `&[]T`), not a pointer?
fn is_view(t: &Ty) -> bool {
    matches!(t, Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr)
}

/// The operator an operator trait's method is, called on a number (spec §7.7).
fn operator_method(name: &str) -> Option<BinaryOp> {
    Some(match name {
        "add" => BinaryOp::Add,
        "sub" => BinaryOp::Sub,
        "mul" => BinaryOp::Mul,
        "div" => BinaryOp::Div,
        "rem" => BinaryOp::Rem,
        "eq" => BinaryOp::Eq,
        "ne" => BinaryOp::Ne,
        _ => return None,
    })
}

/// A literal or an address, whose value nothing evaluated after it can change.
fn is_constant(e: &Expr) -> bool {
    match e {
        Expr::Raw(s) => {
            s.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '"' || c == '\'')
                || matches!(s.as_str(), "true" | "false" | "NULL")
                || ["UINT64_C(", "INT64_C(", "dz_str_of("].iter().any(|p| s.starts_with(p))
        }
        Expr::Addr(_) => true,
        Expr::Cast(_, b) | Expr::Unary(_, b) => is_constant(b),
        Expr::Compound(_, parts) => parts.iter().all(is_constant),
        _ => false,
    }
}

/// What a reference or pointer type points to; any other type itself.
fn pointee(t: &Ty) -> &Ty {
    match t {
        Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => inner,
        _ => t,
    }
}

fn is_lvalue(e: &Expr) -> bool {
    match e {
        Expr::Raw(s) => {
            s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !s.starts_with(|c: char| c.is_ascii_digit())
                && s != "true"
                && s != "false"
                && s != "NULL"
        }
        Expr::Field(b, _) => is_lvalue(b),
        Expr::Arrow(..) | Expr::Index(..) | Expr::Deref(_) => true,
        _ => false,
    }
}

fn int_bits(i: IntTy) -> u32 {
    match i {
        IntTy::I8 | IntTy::U8 => 8,
        IntTy::I16 | IntTy::U16 => 16,
        IntTy::I32 | IntTy::U32 => 32,
        _ => 64,
    }
}

fn int_literal(v: i128, ty: &Ty) -> Expr {
    match ty {
        Ty::Int(i) => {
            let c = int_name(*i);
            if v < 0 {
                if v == i64::MIN as i128 {
                    return Expr::raw("INT64_MIN");
                }
                Expr::raw(format!("(({c})({v}LL))"))
            } else if int_bits(*i) == 64 && !i.is_signed() {
                Expr::raw(format!("UINT64_C({v})"))
            } else if int_bits(*i) == 64 {
                Expr::raw(format!("INT64_C({v})"))
            } else if !i.is_signed() {
                Expr::raw(format!("{v}u"))
            } else {
                Expr::raw(format!("{v}"))
            }
        }
        Ty::Float(_) => float_literal(v as f64, ty),
        _ => Expr::raw(format!("{v}")),
    }
}

fn float_literal(v: f64, ty: &Ty) -> Expr {
    let text = if v.is_infinite() {
        if v > 0.0 {
            "INFINITY".to_owned()
        } else {
            "(-INFINITY)".to_owned()
        }
    } else if v.is_nan() {
        "NAN".to_owned()
    } else {
        let mut s = format!("{v:?}");
        if !s.contains(['.', 'e', 'E']) {
            s.push_str(".0");
        }
        if matches!(ty, Ty::Float(FloatTy::F32)) {
            s.push('f');
        }
        if v < 0.0 {
            s = format!("({s})");
        }
        s
    };
    Expr::raw(text)
}

/// The fields of the language's own structs (spec §9.2, §12.7), by position.
fn builtin_field(t: &Ty, index: usize) -> &'static str {
    match format!("{:?}", t.peeled()).as_str() {
        "Builtin(Error)" => ["code", "message", "location"].get(index).copied().unwrap_or("code"),
        _ => ["file", "function", "line", "column"].get(index).copied().unwrap_or("line"),
    }
}
