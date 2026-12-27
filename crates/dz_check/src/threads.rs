//! What may cross to another thread (spec §22.2): `Send` and `Share`, worked out from a
//! type's fields as copyability is, with `std`'s hand-written exceptions.

use dz_hir::ty::Ty;
use dz_hir::{BlockId, Body, ExprId, ExprKind, Hir, StmtId, StmtKind};
use dz_resolve::{Resolution, SymbolId};

use crate::sigs::asked;
use crate::walk::{Step, Walk};
use crate::{ItemSig, TypeTable};

/// Which `Rc` and `Weak` counts code running at the same time may touch (spec §22.4,
/// T-0278): those of the values a `parallel` block's calls or a `parallel for`'s passes
/// reach. Those count with atomics, and every other with plain integers, so an `Rc<Texture>`
/// only ever used on one thread pays nothing for a `parallel for` over a program's physics.
///
/// A whole-program fact, as instantiation is (§8.4): every body that appears counts, whether
/// or not it is ever called. It is worked out from the bodies as written, before
/// monomorphization, so that `dz build` can tell whether it changed before deciding what to
/// build again: a generic body whose parallel code reaches a type parameter makes every
/// count atomic, as the walk cannot say what each instance holds.
///
/// `spawn` adds nothing: what it is given holds no `Rc` (§22.4), so its thread only counts
/// `Rc`s it made itself, which no other thread reaches.
#[derive(Clone, Debug, Default)]
pub struct SharedCounts {
    /// Every count: parallel code reached something the walk cannot follow.
    all: bool,
    /// The `Rc` types whose values parallel code reaches, a `Weak<T>` written `Rc<T>`.
    handles: Vec<Ty>,
}

impl SharedCounts {
    /// What every `parallel` block and `parallel for` in `hir` reaches: the type of every
    /// expression under it, and of each pass's bindings. That counts what a pass makes and
    /// drops itself too, which no other thread sees: more atomics than needed, never fewer.
    /// A function a pass calls reaches only what it is given, what it makes, and statics,
    /// and a static a function on another thread may touch holds no `Rc` (§22.5).
    pub fn of(table: &TypeTable, hir: &Hir) -> SharedCounts {
        let mut walk = CountWalk { table, reach: Reach::default(), seen: Vec::new() };
        for (_, top) in hir.bodies() {
            for body in top.with_closures() {
                for (i, s) in body.stmts.iter().enumerate() {
                    match &s.kind {
                        StmtKind::Parallel { .. } | StmtKind::For { parallel: true, .. } => {
                            walk.stmt(body, StmtId(i as u32));
                        }
                        _ => {}
                    }
                }
            }
        }
        // A `view fn` reached may be a closure, whose captures its type does not say: every
        // closure's captures count then, since any of them may be the one called.
        if walk.reach.views {
            for (_, top) in hir.bodies() {
                for body in top.with_closures() {
                    for e in &body.exprs {
                        if let ExprKind::Closure { env, .. } = &e.kind {
                            for x in env {
                                walk.ty(body.ty(*x));
                            }
                        }
                    }
                }
            }
        }
        SharedCounts { all: walk.reach.unknown, handles: walk.reach.handles }
    }

    /// Whether an `Rc<value>`'s counts are atomic: parallel code reaches an `Rc` whose value
    /// may be the same one, of `value` or of a struct it inherits or that inherits it, since
    /// an `Rc<Button>` and an `Rc<UiElement>` share one count (spec §14.5, 18.64).
    pub fn counted_across_threads(&self, table: &TypeTable, value: &Ty) -> bool {
        if self.all {
            return true;
        }
        let Some(&rc) = table.handles.first() else { return true };
        let mine = Ty::Named { sym: rc, args: vec![value.clone()] };
        self.handles.iter().any(|h| table.handles_meet(&mine, h))
    }

    /// The whole answer, for telling whether it changed since a build: the types by name,
    /// in order, since symbol ids move as declarations are added.
    pub fn fingerprint(&self, res: &Resolution) -> Vec<u8> {
        if self.all {
            return b"all".to_vec();
        }
        let mut names: Vec<String> =
            self.handles.iter().map(|t| crate::type_name(res, t)).collect();
        names.sort();
        names.join("\n").into_bytes()
    }
}

#[derive(Default)]
struct Reach {
    handles: Vec<Ty>,
    /// A `view fn` was reached.
    views: bool,
    /// A type parameter was reached, in a generic body or a generic struct inheriting one.
    unknown: bool,
}

struct CountWalk<'t> {
    table: &'t TypeTable,
    reach: Reach,
    /// The named types already followed, by any expression: each once for the whole program.
    seen: Vec<Ty>,
}

impl CountWalk<'_> {
    fn stmt(&mut self, body: &Body, s: StmtId) {
        match &body.stmt(s).kind {
            StmtKind::Let { init, .. } => {
                if let Some(e) = init {
                    self.expr(body, *e);
                }
            }
            StmtKind::LetTuple { init, .. } | StmtKind::Expr(init) => self.expr(body, *init),
            StmtKind::Assign { target, value, .. } => {
                self.expr(body, *target);
                self.expr(body, *value);
            }
            StmtKind::While { cond, body: b, .. } => {
                self.expr(body, *cond);
                self.block(body, *b);
            }
            StmtKind::For { bindings, subject, body: b, .. } => {
                for l in bindings.iter().flatten() {
                    self.ty(&body.local(*l).ty);
                }
                self.expr(body, *subject);
                self.block(body, *b);
            }
            StmtKind::Defer(inner) => self.stmt(body, *inner),
            StmtKind::Parallel { calls, .. } => {
                for c in calls {
                    self.expr(body, *c);
                }
            }
            StmtKind::Item(_) | StmtKind::Error => {}
        }
    }

    fn block(&mut self, body: &Body, b: BlockId) {
        for s in &body.block(b).stmts {
            self.stmt(body, *s);
        }
    }

    fn expr(&mut self, body: &Body, e: ExprId) {
        use dz_hir::{Callee, OrClause};
        self.ty(body.ty(e));
        let mut blocks: Vec<BlockId> = Vec::new();
        let parts: Vec<ExprId> = match &body.expr(e).kind {
            ExprKind::Field { base, .. }
            | ExprKind::TupleIndex { base, .. }
            | ExprKind::Deref(base)
            | ExprKind::Len(base)
            | ExprKind::DataPtr(base)
            | ExprKind::Move(base)
            | ExprKind::Spread { base, .. }
            | ExprKind::SpreadRest { of: base, .. }
            | ExprKind::Ref { place: base, .. }
            | ExprKind::Unary { operand: base, .. }
            | ExprKind::Cast { operand: base, .. } => vec![*base],
            ExprKind::Index { base, index } => vec![*base, *index],
            ExprKind::SliceRange { base, start, end } => {
                [Some(base), start.as_ref(), end.as_ref()].into_iter().flatten().copied().collect()
            }
            ExprKind::Binary { lhs, rhs, .. } => vec![*lhs, *rhs],
            ExprKind::Range { start, end, .. } => {
                [start, end].into_iter().flatten().copied().collect()
            }
            ExprKind::StructLit { fields, .. } | ExprKind::UnionVariant { payload: fields, .. } => {
                fields.iter().flatten().copied().collect()
            }
            ExprKind::Tuple(parts)
            | ExprKind::ArrayLit(parts)
            | ExprKind::Expanded(parts)
            | ExprKind::Closure { env: parts, .. }
            | ExprKind::Builtin { args: parts, .. }
            | ExprKind::Intrinsic { args: parts, .. } => parts.clone(),
            ExprKind::Formatted { args, body: b, .. } => {
                blocks.push(*b);
                args.clone()
            }
            ExprKind::Expand { over, pattern, .. } => {
                over.iter().copied().chain([*pattern]).collect()
            }
            ExprKind::Call { callee, args } => {
                let mut out = match callee {
                    Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => vec![*recv],
                    Callee::Value(v) => vec![*v],
                    _ => Vec::new(),
                };
                out.extend(args.iter().copied());
                out
            }
            ExprKind::Block(b) => {
                blocks.push(*b);
                Vec::new()
            }
            ExprKind::If { cond: x, then, else_branch }
            | ExprKind::IfLet { operand: x, then, else_branch, .. } => {
                blocks.push(*then);
                blocks.extend(else_branch.iter().copied());
                vec![*x]
            }
            ExprKind::Switch { subject, arms, default } => {
                blocks.extend(arms.iter().map(|a| a.body));
                blocks.extend(default.iter().copied());
                let mut out = vec![*subject];
                out.extend(arms.iter().flat_map(|a| a.values.iter().copied()));
                out
            }
            ExprKind::Guarded { init, value, .. } => vec![*init, *value],
            ExprKind::Or { operand, clause } => match clause {
                OrClause::Value(v) => vec![*operand, *v],
                OrClause::Block { body: b, .. } => {
                    blocks.push(*b);
                    vec![*operand]
                }
                OrClause::Ignore | OrClause::Unreachable => vec![*operand],
            },
            ExprKind::Return(v) => v.iter().copied().collect(),
            ExprKind::Error
            | ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_)
            | ExprKind::Null
            | ExprKind::NoneOpt
            | ExprKind::Local(_)
            | ExprKind::Const(_)
            | ExprKind::Static(_)
            | ExprKind::AssocConst { .. }
            | ExprKind::FnItem { .. }
            | ExprKind::MethodItem { .. }
            | ExprKind::EnumVariant { .. }
            | ExprKind::TypeQuery { .. }
            | ExprKind::Reflect { .. }
            | ExprKind::Fields { .. }
            | ExprKind::FieldIndex(_)
            | ExprKind::FieldName(_)
            | ExprKind::DefaultArg(_)
            | ExprKind::Defaults
            | ExprKind::Break(_)
            | ExprKind::Continue(_) => Vec::new(),
        };
        for p in parts {
            self.expr(body, p);
        }
        for b in blocks {
            self.block(body, b);
        }
    }

    /// The `Rc`s a value of `ty` reaches: through its fields, its type arguments (a
    /// container's elements are behind a raw pointer), an `Rc`'s own value, which a pass
    /// may clone the handles of, and the structs that inherit a polymorphic one, which a
    /// pointer to it may really hold.
    fn ty(&mut self, ty: &Ty) {
        match ty {
            Ty::OwnPtr { inner, .. }
            | Ty::Ptr { inner, .. }
            | Ty::Ref { inner, .. }
            | Ty::Optional(inner)
            | Ty::Fallible(inner)
            | Ty::Slice { elem: inner, .. }
            | Ty::ConstSlice(inner)
            | Ty::Array { elem: inner, .. } => self.ty(inner),
            Ty::Tuple(parts) => parts.iter().for_each(|t| self.ty(t)),
            Ty::Fn { view, .. } => self.reach.views |= *view,
            Ty::Param(_) | Ty::Assoc(_) => self.reach.unknown = true,
            Ty::Named { sym, args } => {
                if self.seen.contains(ty) {
                    return;
                }
                self.seen.push(ty.clone());
                let table = self.table;
                if table.is_handle(*sym) {
                    let rc = Ty::Named { sym: table.handles[0], args: args.clone() };
                    if !self.reach.handles.contains(&rc) {
                        self.reach.handles.push(rc);
                    }
                }
                for a in args {
                    self.ty(a);
                }
                if table.is_handle(*sym) {
                    return;
                }
                match table.get(*sym) {
                    Some(ItemSig::Struct(_)) => {
                        for owner in table.with_bases(*sym) {
                            let Some(s) = table.struct_sig(owner) else { continue };
                            let own_args = table.args_as(*sym, args, owner);
                            for t in table.field_types(owner, &own_args, &s.fields) {
                                self.ty(&t);
                            }
                        }
                        for (d, d_args) in table.derived_from(*sym) {
                            self.ty(&Ty::Named { sym: d, args: d_args });
                        }
                    }
                    Some(ItemSig::Union { variants, .. }) => {
                        for v in variants {
                            for t in table.payload_types(*sym, args, v) {
                                self.ty(&t);
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

thread_local! {
    /// The types a `Send` (index 0) or `Share` (index 1) question is already working out,
    /// while it asks an implementation's bounds (see `crosses_from_here`).
    static CROSS_STACK: std::cell::RefCell<[Walk; 2]> = std::cell::RefCell::default();
    /// Set while asking what crosses into a `parallel` block or a `parallel for`, where an
    /// `Rc` or a `Weak` crosses as its value does (see `parallel_crossing_blocker`). It is a
    /// flag rather than a parameter so that it reaches the bounds of `std`'s own `impl Send`,
    /// which are asked through `implements`: a `List<Rc<Texture>>` crosses as `Texture` does.
    static HANDLES_CROSS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The two questions §22.2 asks of a type.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Crossing {
    /// May move to another thread, or be lent to it as `&mut`.
    Send,
    /// May be read through `&` by several threads at once.
    Share,
}

/// A [`Blocker`] as a help says it: "its field `m_header` is a raw pointer".
pub fn describe_blocker(res: &Resolution, table: &TypeTable, b: &Blocker) -> String {
    let name_of = |t: &Ty| crate::type_name(res, t);
    {
        let what = match &b.ty {
            Ty::Ptr { .. } | Ty::RawCStr => {
                "a raw pointer, which may point at anyone's memory".to_owned()
            }
            Ty::Ref { mutable: true, .. } | Ty::Slice { mutable: true, .. } => {
                "a `&mut`".to_owned()
            }
            Ty::Ref { .. } | Ty::Slice { .. } => "a view".to_owned(),
            Ty::Fn { main_thread, .. } if main_thread.0 => "a `#[main_thread] fn`".to_owned(),
            Ty::Fn { .. } => "a closure, whose type does not say what it captured".to_owned(),
            Ty::Param(_) | Ty::Assoc(_) => {
                format!("`{}`, whose bounds do not say so", name_of(&b.ty))
            }
            Ty::Named { sym, .. } if table.is_handle(*sym) => {
                let name = name_of(&b.ty);
                let a = if name.starts_with('R') { "an" } else { "a" };
                format!("{a} `{name}`, whose count is not atomic, so two threads would race on it")
            }
            Ty::Named { .. } if table.dies_on_main_thread(&b.ty) => {
                format!("a `{}`, whose drop runs on the main thread only", name_of(&b.ty))
            }
            t => format!("a `{}`, which stays with one thread", name_of(t)),
        };
        let its = if b.in_value { "its value's" } else { "its" };
        let said = match (b.path.is_empty(), b.in_value) {
            (true, false) => format!("it is {what}"),
            (true, true) => format!("its value is {what}"),
            (false, _) => format!("{its} field `{}` holds {what}", b.path.join(".")),
        };
        let said = if b.cloned {
            format!("{said}, which is not `Share`: a handle given may be cloned, and both read it")
        } else {
            said
        };
        match &b.derived {
            Some(d) => {
                format!(
                    "{said}, in `{}`, a struct inheriting it that may be what is held",
                    name_of(d)
                )
            }
            None => said,
        }
    }
}

impl crate::Ctx<'_> {
    /// What to do where `b` is a library's type its recipe's `send` names, held where it may be
    /// a copy.
    pub(crate) fn own_it_help(&self, b: &Blocker, which: Crossing) -> Option<String> {
        if which == Crossing::Share {
            return None;
        }
        let name = self.name_of(&Ty::plain(self.table.sent_unowned(&b.ty)?));
        Some(format!(
            "; `send` lets a `{name}` go only with a struct that owns it, in a field `own ^mut \
             {name}`, since one held by value may be a copy, whose pointers are the first one's \
             too (spec §15.1)"
        ))
    }

    pub(crate) fn describe_blocker(&self, b: &Blocker) -> String {
        describe_blocker(self.res, &self.table, b)
    }
}

/// What keeps a type from crossing: the field path to it, empty for the type itself, and its
/// type.
pub struct Blocker {
    pub path: Vec<String>,
    pub ty: Ty,
    /// The path starts in the value of an `Rc` or a `Weak`, which crosses into parallel
    /// code as its value does (spec §22.4).
    pub in_value: bool,
    /// It is `Send` and not `Share`, and in the value of a handle, which the other thread may
    /// clone.
    pub cloned: bool,
    /// The path goes on in a struct that inherits one on the way: the one a `Box` of the
    /// base may really hold (spec §22.2).
    pub derived: Option<Ty>,
}

impl TypeTable {
    /// The prelude's `Send` trait, if the prelude declares it.
    pub fn send_trait(&self) -> Option<SymbolId> {
        self.send_trait
    }

    /// The prelude's `Share` trait, if the prelude declares it.
    pub fn share_trait(&self) -> Option<SymbolId> {
        self.share_trait
    }

    /// Whether `sym` is `std`'s `Rc` or `Weak`.
    pub fn is_handle(&self, sym: SymbolId) -> bool {
        self.handles.contains(&sym)
    }

    /// [`Self::crossing_blocker`], for what crosses into a `parallel` block or a `parallel
    /// for`, where an `Rc<T>` or a `Weak<T>` crosses as its `T` does (spec §22.4): its counts
    /// are atomic in such a program, and the check between calls takes every `Rc<T>` that may
    /// come from one `Rc<T>(…)` as one place (§14.5). `spawn`, whose thread nothing waits
    /// for, asks `Send` itself, which neither is.
    pub fn parallel_crossing_blocker(&self, ty: &Ty, which: Crossing) -> Option<Blocker> {
        let saved = HANDLES_CROSS.with(|f| f.replace(true));
        let blocker = self.crossing_blocker(ty, which);
        HANDLES_CROSS.with(|f| f.set(saved));
        blocker
    }

    /// The `Rc` types whose values a value of `ty` reaches, through its fields, references,
    /// and type arguments, each once and written `Rc<T>` for a `Weak<T>` too, since both reach
    /// the one value (spec §14.5, §22.4). Through a type argument because a container's
    /// elements are behind a raw pointer: a `List<Rc<Texture>>` reaches `Rc<Texture>`.
    pub fn handles_reached(&self, ty: &Ty) -> Vec<Ty> {
        let mut found = Vec::new();
        self.collect_handles(ty, &mut found, &mut Walk::default());
        found
    }

    fn collect_handles(&self, ty: &Ty, found: &mut Vec<Ty>, stack: &mut Walk) {
        match ty {
            Ty::OwnPtr { inner, .. }
            | Ty::Ptr { inner, .. }
            | Ty::Ref { inner, .. }
            | Ty::Optional(inner)
            | Ty::Fallible(inner)
            | Ty::Slice { elem: inner, .. }
            | Ty::ConstSlice(inner)
            | Ty::Array { elem: inner, .. } => self.collect_handles(inner, found, stack),
            Ty::Tuple(parts) => parts.iter().for_each(|t| self.collect_handles(t, found, stack)),
            Ty::Named { sym, args } if self.is_handle(*sym) => {
                let rc = Ty::Named { sym: self.handles[0], args: args.clone() };
                if !found.contains(&rc) {
                    found.push(rc);
                }
            }
            Ty::Named { sym, args } => {
                if stack.enter(ty) != Step::Inside {
                    return;
                }
                for a in args {
                    self.collect_handles(a, found, stack);
                }
                match self.get(*sym) {
                    Some(ItemSig::Struct(_)) => {
                        for owner in self.with_bases(*sym) {
                            let Some(s) = self.struct_sig(owner) else { continue };
                            let own_args = self.args_as(*sym, args, owner);
                            for t in self.field_types(owner, &own_args, &s.fields) {
                                self.collect_handles(&t, found, stack);
                            }
                        }
                    }
                    Some(ItemSig::Union { variants, .. }) => {
                        for v in variants {
                            for t in self.payload_types(*sym, args, v) {
                                self.collect_handles(&t, found, stack);
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Whether the values of two `Rc` types from [`Self::handles_reached`] may be one: the
    /// same type; a struct and one it inherits, since an `Rc<Button>` converts to an
    /// `Rc<UiElement>` sharing its value (spec §14.5, 18.64); or, in a generic body, a type
    /// with a parameter in it, which may be either. An `Rc<List<String>>` and an
    /// `Rc<List<i32>>` are apart.
    pub fn handles_meet(&self, a: &Ty, b: &Ty) -> bool {
        if a == b || a.has_params() || b.has_params() {
            return true;
        }
        let value = |t: &Ty| match t {
            Ty::Named { args, .. } => args.first().and_then(|v| v.named()),
            _ => None,
        };
        match (value(a), value(b)) {
            (Some(x), Some(y)) if x != y => {
                self.with_bases(x).contains(&y) || self.with_bases(y).contains(&x)
            }
            _ => false,
        }
    }

    /// Whether each thread has its own `sym`, a `#[thread_local]` static (spec §7.7).
    pub fn is_thread_local(&self, sym: SymbolId) -> bool {
        self.thread_locals.contains(&sym)
    }

    /// Every `#[thread_local]` static, `std`'s included, in no order.
    pub fn thread_locals(&self) -> impl Iterator<Item = SymbolId> + '_ {
        self.thread_locals.iter().copied()
    }

    /// Whether a value of `ty` runs a `#[main_thread]` drop when it dies: its own type's, or
    /// one of something it holds by value (spec §22.5). Such a value is never `Send` or
    /// `Share`, and a function that makes one or takes one by value is the main thread's,
    /// so it only ever dies there. Through a reference or a raw pointer, nothing dies.
    pub fn dies_on_main_thread(&self, ty: &Ty) -> bool {
        self.dies_on_main_thread_guarded(ty, &mut Walk::default())
    }

    fn dies_on_main_thread_guarded(&self, ty: &Ty, stack: &mut Walk) -> bool {
        match ty {
            Ty::OwnPtr { inner, .. }
            | Ty::Optional(inner)
            | Ty::Fallible(inner)
            | Ty::Array { elem: inner, .. } => self.dies_on_main_thread_guarded(inner, stack),
            Ty::Tuple(parts) => parts.iter().any(|t| self.dies_on_main_thread_guarded(t, stack)),
            Ty::Named { sym, args } => {
                if self.own_drop_on_main_thread(*sym) {
                    return true;
                }
                if self.derived_from(*sym).iter().any(|(d, _)| self.own_drop_on_main_thread(*d)) {
                    return true;
                }
                // One without end has no value to die, and is told of as such (`DZ0536`).
                if stack.enter(ty) != Step::Inside {
                    return false;
                }
                let answer = match self.get(*sym) {
                    Some(ItemSig::Struct(_)) => self.with_bases(*sym).into_iter().any(|owner| {
                        let Some(s) = self.struct_sig(owner) else { return false };
                        let own_args = self.args_as(*sym, args, owner);
                        self.field_types(owner, &own_args, &s.fields)
                            .iter()
                            .any(|t| self.dies_on_main_thread_guarded(t, stack))
                    }),
                    Some(ItemSig::Union { variants, .. }) => variants.iter().any(|v| {
                        self.payload_types(*sym, args, v)
                            .iter()
                            .any(|t| self.dies_on_main_thread_guarded(t, stack))
                    }),
                    _ => false,
                };
                stack.leave(ty, !answer);
                answer
            }
            _ => false,
        }
    }

    /// The structs a value of `sym` may really be behind a pointer: those that inherit it,
    /// for a struct with a `virtual` method, whose own fields say nothing of theirs (spec
    /// §7.3, §22.2). A generic one is taken at its own parameters, so it counts as what
    /// their bounds allow.
    pub fn derived_from(&self, sym: SymbolId) -> Vec<(SymbolId, Vec<Ty>)> {
        if !self.struct_sig(sym).is_some_and(|s| s.polymorphic) {
            return Vec::new();
        }
        self.sigs
            .derived(sym)
            .iter()
            .map(|&d| (d, self.type_params(d).iter().map(crate::ParamDef::as_arg).collect()))
            .collect()
    }

    /// Whether `sym`'s own `drop`, or a base's, is written `#[main_thread]`.
    pub fn own_drop_on_main_thread(&self, sym: SymbolId) -> bool {
        self.with_bases(sym).into_iter().any(|s| {
            self.drop_impl(s)
                .and_then(|i| self.impls[i].methods.get("drop"))
                .is_some_and(|m| m.main_thread)
        })
    }

    /// Whether the constructor a default of `sym` runs is written `#[main_thread]`.
    pub fn default_ctor_on_main_thread(&self, sym: SymbolId) -> bool {
        let ctors = self.struct_sig(sym).map(|s| s.ctors.as_slice()).unwrap_or_default();
        ctors.iter().find(|c| c.required() == 0).is_some_and(|c| c.main_thread)
    }

    /// Whether a generic given `ty` may need the main thread to build one at its default, or a
    /// part of one: what its instances are asked for sure (spec §22.5, T-1160).
    pub(crate) fn may_be_built_on_main_thread(&self, ty: &Ty, depth: usize) -> bool {
        let on_main = |t: &Ty| self.may_be_built_on_main_thread(t, depth + 1);
        // A type nested deeper than this one is asked of its instances all the same.
        if depth > 16 || ty.has_params() || self.dies_on_main_thread(ty) {
            return true;
        }
        match ty {
            Ty::Optional(t) | Ty::Fallible(t) | Ty::Array { elem: t, .. } => on_main(t),
            Ty::Ref { inner: t, .. } | Ty::Slice { elem: t, .. } => on_main(t),
            Ty::Tuple(parts) => parts.iter().any(on_main),
            Ty::Named { sym, args } => {
                self.default_ctor_on_main_thread(*sym)
                    || args.iter().any(on_main)
                    || self.struct_sig(*sym).is_some_and(|s| {
                        self.field_types(*sym, args, &s.fields).iter().any(on_main)
                    })
            }
            _ => false,
        }
    }

    /// Which of §22.2's questions `trait_sym` asks, if it is `Send` or `Share`.
    pub fn crossing_of(&self, trait_sym: SymbolId) -> Option<Crossing> {
        if Some(trait_sym) == self.send_trait {
            Some(Crossing::Send)
        } else if Some(trait_sym) == self.share_trait {
            Some(Crossing::Share)
        } else {
            None
        }
    }

    /// Whether a value of `ty` may move to another thread (spec §22.2).
    pub fn sendable(&self, ty: &Ty) -> bool {
        self.crosses_from_here(ty, Crossing::Send)
    }

    /// Whether a value of `ty` may be read through `&` on several threads at once (§22.2).
    pub fn shareable(&self, ty: &Ty) -> bool {
        self.crosses_from_here(ty, Crossing::Share)
    }

    /// Asked again from inside `named_crosses`, through the bound of `std`'s own
    /// `impl<T: Send> Send for List<T>`, the question carries on with that walk's stack, so a
    /// type that holds a list of itself, `union Json { Array(List<Json>) }`, is answered once
    /// instead of forever: see `CROSS_STACK`, and `COPY_STACK`, which does the same for `Clone`.
    fn crosses_from_here(&self, ty: &Ty, which: Crossing) -> bool {
        let mut stack = CROSS_STACK.with(|s| s.borrow()[which as usize].clone());
        let inside = !stack.is_empty();
        let answer = self.crosses(ty, which, &mut stack);
        if inside {
            CROSS_STACK.with(|s| s.borrow_mut()[which as usize] = stack);
        }
        answer
    }

    /// Whether a type synchronises by itself, as `Mutex` and the atomics do, which `std`
    /// says with its private `Synchronises`. A static of such a type may be touched on any
    /// thread (spec §22.5); a static of a plain `u64` is `Share` too, but it is written by
    /// assignment, never through `&`, and a `List` is `Share` but its `push` is no lock.
    pub fn synchronises(&self, ty: &Ty) -> bool {
        let (Some(marker), Ty::Named { sym, .. }) = (self.synchronises_trait, ty) else {
            return false;
        };
        self.hand_impl(*sym, marker)
            .is_some_and(|i| self.impl_applies(&self.impls[i], ty).is_some())
    }

    /// `std`'s own `impl Send` or `impl Share` for `sym`, which replaces the rule from fields.
    /// One written anywhere else is refused (DZ0596) and changes nothing.
    fn hand_impl(&self, sym: SymbolId, trait_sym: SymbolId) -> Option<usize> {
        let head = Some(crate::impls::ImplHead::Named(sym));
        self.impls_by_head.get(&head)?.iter().copied().find(|&i| {
            let imp = &self.impls[i];
            imp.trait_ref.trait_sym == trait_sym && Some(imp.module) == self.std_module
        })
    }

    /// Whether `ty` holds a view closure (§7.8): its type does not say whether the closure
    /// writes what it captures, so code that runs at once is taken to (spec §22.7, T-0470).
    /// A container holds one when its type arguments do.
    pub fn holds_view_fn(&self, ty: &Ty) -> bool {
        match ty {
            Ty::OwnPtr { inner, .. }
            | Ty::Ref { inner, .. }
            | Ty::Optional(inner)
            | Ty::Fallible(inner) => self.holds_view_fn(inner),
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) | Ty::Array { elem, .. } => {
                self.holds_view_fn(elem)
            }
            ty => self.once_of::<{ asked::HOLDS_VIEW_FN }>(ty, || {
                self.holds_view_fn_in(ty, &mut Walk::default())
            }),
        }
    }

    fn holds_view_fn_in(&self, ty: &Ty, stack: &mut Walk) -> bool {
        match ty {
            Ty::Fn { view, .. } => *view,
            Ty::OwnPtr { inner, .. }
            | Ty::Ref { inner, .. }
            | Ty::Optional(inner)
            | Ty::Fallible(inner) => self.holds_view_fn_in(inner, stack),
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) | Ty::Array { elem, .. } => {
                self.holds_view_fn_in(elem, stack)
            }
            Ty::Tuple(parts) => parts.iter().any(|t| self.holds_view_fn_in(t, stack)),
            Ty::Named { sym, args } => {
                if args.iter().any(|t| self.holds_view_fn_in(t, stack)) {
                    return true;
                }
                match stack.enter(ty) {
                    Step::Inside => {}
                    Step::Met => return false,
                    Step::Endless => return true,
                }
                let held = match self.get(*sym) {
                    Some(ItemSig::Union { variants, .. }) => variants.iter().any(|v| {
                        let parts = self.payload_types(*sym, args, v);
                        parts.iter().any(|t| self.holds_view_fn_in(t, stack))
                    }),
                    _ => {
                        self.with_bases(*sym).into_iter().any(|owner| {
                            let Some(s) = self.struct_sig(owner) else { return false };
                            let own_args = self.args_as(*sym, args, owner);
                            self.field_types(owner, &own_args, &s.fields)
                                .iter()
                                .any(|t| self.holds_view_fn_in(t, stack))
                        }) || self.derived_from(*sym).into_iter().any(|(d, args)| {
                            self.holds_view_fn_in(&Ty::Named { sym: d, args }, stack)
                        })
                    }
                };
                stack.leave(ty, !held);
                held
            }
            _ => false,
        }
    }

    fn crosses(&self, ty: &Ty, which: Crossing, stack: &mut Walk) -> bool {
        match ty {
            // What a raw pointer points at may be anyone's, so the compiler cannot say who
            // else reaches it. `own` says the struct owns it, so it is what it points at.
            Ty::Ptr { .. } | Ty::RawCStr => false,
            Ty::OwnPtr { inner, .. } => self.crosses(inner, which, stack),
            // Rust's mapping: a `&T` reaches `T` read-only on the thread it is lent to, so it
            // is what `T` is shared; a `&mut T` is the only way to `T` while it lives, so it
            // moves as `T` does and is never shared, since two threads would both write.
            Ty::Ref { mutable, inner } => self.reference_crosses(*mutable, inner, which, stack),
            Ty::Slice { mutable, elem } => self.reference_crosses(*mutable, elem, which, stack),
            Ty::ConstSlice(elem) | Ty::Array { elem, .. } => self.crosses(elem, which, stack),
            Ty::Optional(inner) | Ty::Fallible(inner) | Ty::Range(inner) => {
                self.crosses(inner, which, stack)
            }
            Ty::Tuple(parts) => parts.iter().all(|t| self.crosses(t, which, stack)),
            // A function on the main thread only is never run anywhere else (§22.5). What a
            // closure captured its type does not say, so it is nothing a bound may promise; one
            // given to parallel code is asked of the closure itself (§22.7, `dz_flow::given`).
            Ty::Fn { main_thread, view, .. } => {
                !main_thread.0 && (!view || HANDLES_CROSS.with(std::cell::Cell::get))
            }
            Ty::Param(_) | Ty::Assoc(_) => {
                let Some(want) = (match which {
                    Crossing::Send => self.send_trait,
                    Crossing::Share => self.share_trait,
                }) else {
                    return false;
                };
                self.trait_closure(&self.abstract_bounds(ty), ty)
                    .iter()
                    .any(|r| r.trait_sym == want)
            }
            Ty::Named { sym, args } => self.named_crosses(*sym, args, ty, which, stack),
            // `Self` in a trait's default body stands for every implementer (§7.6).
            Ty::SelfTy => false,
            _ => true,
        }
    }

    /// Why `ty` is not `Send` or not `Share`: the innermost field that is not, with the
    /// path to it, or the type itself where nothing inside is to blame.
    pub fn crossing_blocker(&self, ty: &Ty, which: Crossing) -> Option<Blocker> {
        if self.crosses(ty, which, &mut Walk::default()) {
            return None;
        }
        let mut path = Vec::new();
        let mut at = ty.clone();
        let mut in_value = false;
        let mut cloned = false;
        let mut derived = None;
        let mut which = which;
        // Down through the first field that does not cross, while one is to blame.
        'down: for _ in 0..16 {
            let Ty::Named { sym, args } = &at else { break };
            // A handle crossing into parallel code is held back by its value.
            if self.is_handle(*sym) && HANDLES_CROSS.with(std::cell::Cell::get) {
                let Some(value) = args.first() else { break };
                in_value |= path.is_empty();
                // It may move, and is not `Share`, as a value two handles reach must be.
                if which == Crossing::Send && self.crosses(value, which, &mut Walk::default()) {
                    which = Crossing::Share;
                    cloned = true;
                }
                at = value.clone();
                continue 'down;
            }
            // Anywhere else a handle is to blame itself, not the private field of `std`'s that
            // makes it so: an `Rc` is never `Send` (spec §22.2, T-0592).
            if self.is_handle(*sym) {
                break;
            }
            if self.own_drop_on_main_thread(*sym) {
                break;
            }
            // Its recipe's `send` names it, and it is not owned: a pointer in it is not to blame.
            if self.foreign_send.contains(sym) {
                break;
            }
            // What a container holds is what stops it, where one of its types does.
            if self.hand_impl_for(*sym, which).is_some() {
                let held = args.iter().find(|a| !self.crosses(a, which, &mut Walk::default()));
                let Some(held) = held.cloned() else { break };
                in_value |= path.is_empty();
                at = held;
                continue 'down;
            }
            let Some(ItemSig::Struct(_)) = self.get(*sym) else { break };
            for owner in self.with_bases(*sym) {
                let Some(s) = self.struct_sig(owner) else { continue };
                let own_args = self.args_as(*sym, args, owner);
                let types = self.field_types(owner, &own_args, &s.fields);
                for (f, t) in s.fields.iter().zip(types) {
                    if !self.field_crosses(owner, &t, which, &mut Walk::default()) {
                        // A field `std` keeps to itself, a `Box`'s `m_ptr`, is no name the
                        // program knows: what it holds is said, at the place the program does.
                        let unseen = self.std_structs.contains(&owner)
                            && !matches!(f.vis, dz_ast::Vis::Public);
                        if !unseen {
                            path.push(f.name.clone());
                        }
                        at = match t {
                            Ty::OwnPtr { inner, .. } => (*inner).clone(),
                            other => other,
                        };
                        continue 'down;
                    }
                }
            }
            // Its own fields cross: a struct that inherits it does not.
            let hidden = self
                .derived_from(*sym)
                .into_iter()
                .map(|(d, args)| Ty::Named { sym: d, args })
                .find(|t| !self.crosses(t, which, &mut Walk::default()));
            if let Some(t) = hidden {
                derived = Some(t.clone());
                at = t;
                continue 'down;
            }
            break;
        }
        Some(Blocker { path, ty: at, in_value, cloned, derived })
    }

    fn hand_impl_for(&self, sym: SymbolId, which: Crossing) -> Option<usize> {
        let t = match which {
            Crossing::Send => self.send_trait,
            Crossing::Share => self.share_trait,
        }?;
        self.hand_impl(sym, t)
    }

    /// `ask`, which may come back to `which` through `crosses_from_here` and then carries on
    /// from `stack`.
    fn aside(&self, which: Crossing, stack: &mut Walk, ask: impl FnOnce() -> bool) -> bool {
        let swap =
            |to| CROSS_STACK.with(|s| std::mem::replace(&mut s.borrow_mut()[which as usize], to));
        let saved = swap(std::mem::take(stack));
        let answer = ask();
        *stack = swap(saved);
        answer
    }

    fn reference_crosses(
        &self,
        mutable: bool,
        inner: &Ty,
        which: Crossing,
        stack: &mut Walk,
    ) -> bool {
        match (which, mutable) {
            (Crossing::Send, true) => self.crosses(inner, Crossing::Send, stack),
            (Crossing::Share, false) => self.crosses(inner, Crossing::Share, stack),
            // Another question, with a walk of its own: a type met on the way here was asked
            // whether it is `Send`, and says nothing yet of being shared.
            (Crossing::Send, false) => self.aside(which, stack, || self.shareable(inner)),
            (Crossing::Share, true) => false,
        }
    }

    /// Whether a field of `owner`, of type `ty`, crosses. A struct that owns a library's type its
    /// recipe's `send` names, `own ^mut c::Stream`, takes it to another thread on that word: no
    /// other value holds that pointer. A `T` held any other way may be a copy, whose pointers are
    /// the first one's too, so it crosses as its fields do; so may the one in a `Box`, which `std`
    /// fills from a value (spec §15.1, D-0236, T-1194). That it may be read there while it is
    /// read here is another thing, which `send` says nothing of.
    fn field_crosses(&self, owner: SymbolId, ty: &Ty, which: Crossing, stack: &mut Walk) -> bool {
        which == Crossing::Send && !self.std_structs.contains(&owner) && self.owns_sent(ty)
            || self.crosses(ty, which, stack)
    }

    fn owns_sent(&self, ty: &Ty) -> bool {
        match ty {
            Ty::OwnPtr { inner, .. } => inner.named().is_some_and(|s| {
                self.foreign_send.contains(&s) && !self.own_drop_on_main_thread(s)
            }),
            Ty::Optional(inner) | Ty::Array { elem: inner, .. } => self.owns_sent(inner),
            _ => false,
        }
    }

    /// The library's type its recipe's `send` names that `ty` is, or holds one of, unowned.
    pub(crate) fn sent_unowned(&self, ty: &Ty) -> Option<SymbolId> {
        match ty {
            Ty::Named { sym, .. } if self.foreign_send.contains(sym) => Some(*sym),
            Ty::Named { args, .. } | Ty::Tuple(args) => {
                args.iter().find_map(|t| self.sent_unowned(t))
            }
            Ty::OwnPtr { inner, .. }
            | Ty::Ref { inner, .. }
            | Ty::Optional(inner)
            | Ty::Fallible(inner)
            | Ty::Slice { elem: inner, .. }
            | Ty::ConstSlice(inner)
            | Ty::Array { elem: inner, .. } => self.sent_unowned(inner),
            _ => None,
        }
    }

    fn named_crosses(
        &self,
        sym: SymbolId,
        args: &[Ty],
        ty: &Ty,
        which: Crossing,
        stack: &mut Walk,
    ) -> bool {
        // Into parallel code, a handle crosses as its value (see `parallel_crossing_blocker`).
        if self.is_handle(sym) && HANDLES_CROSS.with(std::cell::Cell::get) {
            // The thread it is given to may clone it and keep the clone, so the value moves there
            // and is read by both at once (T-1163).
            return args.first().is_none_or(|value| {
                self.crosses(value, which, stack)
                    && (which == Crossing::Share
                        || self.aside(which, stack, || self.shareable(value)))
            });
        }
        let trait_sym = match which {
            Crossing::Send => self.send_trait,
            Crossing::Share => self.share_trait,
        };
        // A value whose drop is the main thread's must die there (spec §22.5).
        if self.own_drop_on_main_thread(sym) {
            return false;
        }
        // A struct cannot contain itself by value; through `own` it can (a list's node),
        // and the answer for the cycle is the one being worked out.
        match stack.enter(ty) {
            Step::Inside => {}
            Step::Met => return true,
            Step::Endless => return false,
        }
        if let Some(i) = trait_sym.and_then(|t| self.hand_impl(sym, t)) {
            let applies =
                self.aside(which, stack, || self.impl_applies(&self.impls[i], ty).is_some());
            stack.leave(ty, applies);
            return applies;
        }
        let answer = match self.get(sym) {
            Some(ItemSig::Struct(s)) if s.opaque || s.cpp_owned => false,
            Some(ItemSig::Struct(_)) => {
                self.with_bases(sym).into_iter().all(|owner| {
                    let Some(s) = self.struct_sig(owner) else { return true };
                    let own_args = self.args_as(sym, args, owner);
                    self.field_types(owner, &own_args, &s.fields)
                        .iter()
                        .all(|t| self.field_crosses(owner, t, which, stack))
                }) && self
                    .derived_from(sym)
                    .into_iter()
                    .all(|(d, args)| self.crosses(&Ty::Named { sym: d, args }, which, stack))
            }
            Some(ItemSig::Union { variants, .. }) => variants.iter().all(|v| {
                self.payload_types(sym, args, v).iter().all(|t| self.crosses(t, which, stack))
            }),
            // A trait as a value stands for any implementer, like a type parameter: it crosses
            // where the trait requires that of them all, and all of them do.
            Some(ItemSig::Trait(_)) => {
                let own = self.self_trait_bounds(ty).unwrap_or_default();
                self.trait_closure(&own, ty).iter().any(|r| Some(r.trait_sym) == trait_sym)
                    && (self.impls.iter())
                        .filter(|i| i.trait_ref.trait_sym == sym)
                        .all(|i| self.crosses(&i.self_ty, which, stack))
            }
            _ => true,
        };
        stack.leave(ty, answer);
        answer
    }
}
